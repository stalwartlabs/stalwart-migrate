/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use model::{IssueKind, RegistryId};
use registry::{
    schema::{
        enums::{Locale, Permission, StorageQuota},
        prelude::ObjectType,
        structs::{
            Account, Credential, EncryptionAtRest, GroupAccount, MailingList, PasswordCredential,
            Permissions, PermissionsList, Roles, UserAccount,
        },
    },
    types::{EnumImpl, list::List, map::Map},
};
use types::id::Id;
use utils::map::vec_map::VecMap;

use super::{Converter, id, quotas, unknown_date};
use crate::{
    directory::Entry,
    naming::{Address, NameOrigin},
    permissions::V015Permission,
    principal::{ObjectType as V015Object, PrincipalData, PrincipalType},
};

const APP_PASSWORD_PREFIX: &str = "$app$";

struct Profile {
    name: Address,
    domain_id: Id,
    locale: Locale,
    quotas: VecMap<StorageQuota, u64>,
    member_tenant_id: Option<Id>,
}

const fn storage_quota(object: V015Object) -> Option<StorageQuota> {
    Some(match object {
        V015Object::Email => StorageQuota::MaxEmails,
        V015Object::Mailbox => StorageQuota::MaxMailboxes,
        V015Object::Identity => StorageQuota::MaxEmailIdentities,
        V015Object::EmailSubmission => StorageQuota::MaxEmailSubmissions,
        V015Object::SieveScript => StorageQuota::MaxSieveScripts,
        V015Object::PushSubscription => StorageQuota::MaxPushSubscriptions,
        V015Object::Calendar => StorageQuota::MaxCalendars,
        V015Object::CalendarEvent => StorageQuota::MaxCalendarEvents,
        V015Object::CalendarEventNotification => StorageQuota::MaxCalendarEventNotifications,
        V015Object::AddressBook => StorageQuota::MaxAddressBooks,
        V015Object::ContactCard => StorageQuota::MaxContactCards,
        V015Object::FileNode => StorageQuota::MaxFiles,
        V015Object::Thread | V015Object::Principal | V015Object::None => return None,
    })
}

impl Converter<'_> {
    fn name(&mut self, entry: &Entry) -> Option<(Address, Id)> {
        let principal = &entry.principal;
        let Some(name) = self.naming.name(principal.id).cloned() else {
            self.warn(
                entry,
                IssueKind::Failed,
                format!(
                    "no v1 address could be derived from the name {:?}; it was not migrated",
                    principal.name
                ),
            );
            return None;
        };
        let domain_id = self.domain_id(&name.address)?;
        let address = &name.address;
        if principal.name != address.to_string() {
            let reason = match name.origin {
                NameOrigin::Login | NameOrigin::MatchingEmail => "",
                NameOrigin::DefaultDomain => " (default domain)",
                NameOrigin::PrimaryEmail => " (its own name is not available in v1)",
                NameOrigin::Generated => {
                    " (its own name is not available in v1, and it has no usable address)"
                }
            };
            let message = if principal.typ.is_account() {
                format!(
                    "{:?} became {address}{reason}; its CalDAV, CardDAV and WebDAV URLs change accordingly",
                    principal.name
                )
            } else {
                format!("{:?} became {address}{reason}", principal.name)
            };
            self.warn(entry, IssueKind::Changed, message);
        }
        Some((name.address, domain_id))
    }

    fn profile(&mut self, entry: &Entry) -> Option<Profile> {
        let (name, domain_id) = self.name(entry)?;
        let member_tenant_id = self.tenant_of(entry);
        let mut locale = Locale::default();
        let mut limits = Vec::new();
        for item in &entry.principal.data {
            match item {
                PrincipalData::DiskQuota(quota) if *quota > 0 => {
                    limits.push((StorageQuota::MaxDiskQuota, *quota));
                }
                PrincipalData::ObjectQuota { quota, typ } => match storage_quota(*typ) {
                    Some(limit) => limits.push((limit, u64::from(*quota))),
                    None => self.warn(
                        entry,
                        IssueKind::Dropped,
                        "v1 has no equivalent of one of its object limits, which was dropped",
                    ),
                },
                PrincipalData::Locale(name) => match Locale::parse(&name.replace('_', "-")) {
                    Some(parsed) => locale = parsed,
                    None => self.warn(
                        entry,
                        IssueKind::Dropped,
                        format!("v1 does not know the locale {name:?}; the default is used"),
                    ),
                },
                PrincipalData::Picture(_) => self.warn(
                    entry,
                    IssueKind::Dropped,
                    "the picture was not migrated: v1 accounts have none",
                ),
                PrincipalData::Url(_) => self.warn(
                    entry,
                    IssueKind::Dropped,
                    "a URL was not migrated: v1 accounts have none",
                ),
                _ => {}
            }
        }
        for email in entry
            .principal
            .emails()
            .filter(|email| email.starts_with('@'))
        {
            let kept = email
                .strip_prefix('@')
                .and_then(|domain| self.naming.domain(domain))
                .is_some_and(|domain| domain.catch_all == Some(entry.principal.id));
            if !kept {
                self.warn(
                    entry,
                    IssueKind::Dropped,
                    format!("the catch-all address {email} was not migrated"),
                );
            }
        }
        Some(Profile {
            name,
            domain_id,
            locale,
            quotas: quotas(limits),
            member_tenant_id,
        })
    }

    pub(super) fn user(&mut self, entry: &Entry) -> model::Result<()> {
        let Some(profile) = self.profile(entry) else {
            return Ok(());
        };
        let access = self.access(entry);
        let mut password = None;
        let mut otp_auth = None;
        let mut app_passwords = 0usize;
        for item in &entry.principal.data {
            match item {
                PrincipalData::AppPassword(_) => app_passwords += 1,
                PrincipalData::Password(secret) if secret.starts_with(APP_PASSWORD_PREFIX) => {
                    app_passwords += 1;
                }
                PrincipalData::Password(secret) if password.is_none() && !secret.is_empty() => {
                    password = Some(secret.clone());
                }
                PrincipalData::OtpAuth(secret) => otp_auth = Some(secret.clone()),
                _ => {}
            }
        }
        if app_passwords > 0 {
            self.warn(
                entry,
                IssueKind::Dropped,
                format!(
                    "{app_passwords} application password(s) were not migrated: v1 cannot use v0.15 application passwords; the user has to create new ones"
                ),
            );
        }
        let mut credentials = List::default();
        match password {
            Some(secret) => credentials.push(Credential::Password(PasswordCredential {
                credential_id: Id::from(0u32),
                secret,
                otp_auth,
                expires_at: None,
                allowed_ips: Map::default(),
            })),
            None => self.warn(
                entry,
                IssueKind::Changed,
                "it has no password in the v0.15 store (an external directory may hold it), so it cannot sign in to v1 until it gets one",
            ),
        }
        let mut groups = Vec::new();
        for membership in &entry.member_of {
            if matches!(membership.typ, PrincipalType::Role | PrincipalType::List) {
                continue;
            }
            if self
                .inputs
                .directory
                .get(membership.id)
                .is_some_and(|group| {
                    group.principal.typ.is_account()
                        && group.principal.typ != PrincipalType::Individual
                })
                && self.naming.name(membership.id).is_some()
            {
                groups.push(id(membership.id));
            } else {
                self.warn(
                    entry,
                    IssueKind::Dropped,
                    format!(
                        "its membership of {} was not migrated: it is not a group",
                        membership.id
                    ),
                );
            }
        }
        let effective = self.effective(entry);
        if effective.holds(V015Permission::Authenticate)
            && !effective.holds(V015Permission::AuthenticateOauth)
        {
            self.warn(
                entry,
                IssueKind::Changed,
                format!(
                    "{} was not allowed authenticate-oauth in v0.15; v1 cannot deny OAuth separately from signing in, so it can now sign in through OAuth too (deny it the authenticate permission in v1 to prevent any sign-in)",
                    entry.principal.name
                ),
            );
        }
        let aliases = self.aliases(entry, &profile.name);
        let encryption_at_rest = self.encryption(entry)?;
        let roles = access.user_roles(profile.member_tenant_id);
        self.records.insert(
            ObjectType::Account,
            RegistryId::Id(u64::from(entry.principal.id)),
            Account::User(UserAccount {
                name: profile.name.local.into(),
                domain_id: profile.domain_id,
                credentials,
                created_at: unknown_date(),
                member_group_ids: Map::new(groups),
                member_tenant_id: profile.member_tenant_id,
                roles,
                permissions: access.permissions,
                quotas: profile.quotas,
                aliases,
                external_id: None,
                description: entry.principal.description().map(str::to_string),
                locale: profile.locale,
                time_zone: None,
                encryption_at_rest,
            }),
        )
    }

    fn encryption(&mut self, entry: &Entry) -> model::Result<EncryptionAtRest> {
        let account_id = entry.principal.id;
        let Some(params) = self.inputs.encryption.get(&account_id) else {
            return Ok(EncryptionAtRest::Disabled);
        };
        match params
            .as_ref()
            .and_then(|params| params.convert(account_id))
        {
            Some((key, encryption)) => {
                self.records.insert(
                    ObjectType::PublicKey,
                    RegistryId::Id(u64::from(account_id)),
                    key,
                )?;
                Ok(encryption)
            }
            None => {
                self.warn(
                    entry,
                    IssueKind::Failed,
                    "its encryption at rest key could not be converted: v1 stores its new messages unencrypted until the user uploads the key again",
                );
                Ok(EncryptionAtRest::Disabled)
            }
        }
    }

    pub(super) fn group(&mut self, entry: &Entry) -> model::Result<()> {
        let Some(profile) = self.profile(entry) else {
            return Ok(());
        };
        if entry.principal.typ != PrincipalType::Group {
            self.warn(
                entry,
                IssueKind::Changed,
                format!(
                    "v1 has no {} accounts; it became a group",
                    entry.principal.typ.as_str()
                ),
            );
        }
        if entry
            .member_of
            .iter()
            .any(|membership| !matches!(membership.typ, PrincipalType::List))
            || entry
                .principal
                .data
                .iter()
                .any(|item| matches!(item, PrincipalData::Permission { .. }))
        {
            self.warn(
                entry,
                IssueKind::Dropped,
                "its own group memberships, roles and permissions were not migrated: they had no effect on its members",
            );
        }
        let permissions = if self.effective(entry).holds(V015Permission::EmailReceive) {
            Permissions::Inherit
        } else {
            self.warn(
                entry,
                IssueKind::Changed,
                format!(
                    "{} did not hold email-receive, so v0.15 refused mail sent to it; emailReceive is denied in v1 to keep it that way",
                    entry.principal.name
                ),
            );
            Permissions::Merge(PermissionsList {
                enabled_permissions: Map::default(),
                disabled_permissions: Map::new(vec![Permission::EmailReceive]),
            })
        };
        let aliases = self.aliases(entry, &profile.name);
        self.records.insert(
            ObjectType::Account,
            RegistryId::Id(u64::from(entry.principal.id)),
            Account::Group(GroupAccount {
                name: profile.name.local.into(),
                domain_id: profile.domain_id,
                description: entry.principal.description().map(str::to_string),
                created_at: unknown_date(),
                member_tenant_id: profile.member_tenant_id,
                roles: Roles::Default,
                quotas: profile.quotas,
                permissions,
                aliases,
                locale: profile.locale,
                time_zone: None,
                external_id: None,
            }),
        )
    }

    pub(super) fn mailing_list(&mut self, entry: &Entry) -> model::Result<()> {
        let Some((name, domain_id)) = self.name(entry) else {
            return Ok(());
        };
        let member_tenant_id = self.tenant_of(entry);
        let aliases = self.aliases(entry, &name);
        let directory = self.inputs.directory;
        let mut recipients = Vec::new();
        for member in directory.members(entry.principal.id) {
            match member
                .principal
                .emails()
                .find(|email| !email.starts_with('@'))
                .and_then(Address::parse)
            {
                Some(address) => recipients.push(address.to_string()),
                None => self.warn(
                    entry,
                    IssueKind::Dropped,
                    format!(
                        "its member {} has no e-mail address and received nothing from the list; it was dropped from it",
                        member.principal.name
                    ),
                ),
            }
        }
        for item in &entry.principal.data {
            if let PrincipalData::ExternalMember(member) = item {
                match Address::parse(member) {
                    Some(address) => recipients.push(address.to_string()),
                    None => self.warn(
                        entry,
                        IssueKind::Dropped,
                        format!("the external member {member} is not a valid address in v1"),
                    ),
                }
            }
        }
        recipients.sort_unstable();
        recipients.dedup();
        self.records.insert(
            ObjectType::MailingList,
            RegistryId::Id(u64::from(entry.principal.id)),
            MailingList {
                name: name.local.into(),
                domain_id,
                description: entry.principal.description().map(str::to_string),
                aliases,
                member_tenant_id,
                recipients: Map::new(recipients),
            },
        )
    }
}
