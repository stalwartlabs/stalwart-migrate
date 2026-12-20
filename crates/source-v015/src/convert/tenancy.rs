/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::ops::RangeInclusive;

use common::auth::permissions::DefaultPermissions;
use model::{IssueKind, RegistryId};
use registry::{
    schema::{
        enums::{Permission, TenantStorageQuota},
        prelude::ObjectType,
        structs::{
            CustomRoles, OAuthClient, Permissions, PermissionsList, Role, Roles, Tenant, UserRoles,
        },
    },
    types::{EnumImpl, map::Map},
};
use rustc_hash::FxHashSet;
use serde_json::{Map as JsonMap, Value};
use types::id::Id;

use super::{Converter, id, quotas, unknown_date};
use crate::{
    directory::{Directory, Entry},
    permissions::{BuiltInRole, Grants, V015Permission, equivalents, sources},
    principal::{PrincipalData, PrincipalType},
};

const ROLE_ADMIN: u32 = u32::MAX;
const ROLE_TENANT_ADMIN: u32 = u32::MAX - 1;
const ROLE_USER: u32 = u32::MAX - 2;

const USER_ROLE: u32 = 0x3fff_fff0;
const GROUP_ROLE: u32 = USER_ROLE + 1;
const TENANT_ROLE: u32 = USER_ROLE + 2;
const ADMIN_ROLE: u32 = USER_ROLE + 3;

/// The ids of the v1 roles that stand for the built-in roles of v0.15. v0.16 and v1 number roles
/// from 1, so only a store migrated from v0.15 has them.
pub const V015_ROLE_IDS: RangeInclusive<u32> = USER_ROLE..=ADMIN_ROLE;

pub(super) enum RoleSet {
    Missing,
    User,
    Admin,
    TenantAdmin,
    Custom(Map<Id>),
}

pub(super) struct Access {
    pub(super) roles: RoleSet,
    pub(super) permissions: Permissions,
}

impl Access {
    pub(super) fn user_roles(&self, tenant: Option<Id>) -> UserRoles {
        let custom = |roles: &[u32]| {
            UserRoles::Custom(CustomRoles {
                role_ids: Map::new(roles.iter().copied().map(id).collect()),
            })
        };
        match (&self.roles, tenant) {
            (RoleSet::Missing | RoleSet::User, _) => UserRoles::User,
            (RoleSet::Admin, None) | (RoleSet::TenantAdmin, Some(_)) => UserRoles::Admin,
            (RoleSet::Admin, Some(_)) => custom(&[ADMIN_ROLE, USER_ROLE]),
            (RoleSet::TenantAdmin, None) => custom(&[TENANT_ROLE, USER_ROLE]),
            (RoleSet::Custom(role_ids), _) => UserRoles::Custom(CustomRoles {
                role_ids: role_ids.clone(),
            }),
        }
    }

    fn tenant_roles(&self) -> Roles {
        let custom = |roles: &[u32]| {
            Roles::Custom(CustomRoles {
                role_ids: Map::new(roles.iter().copied().map(id).collect()),
            })
        };
        match &self.roles {
            RoleSet::Missing | RoleSet::TenantAdmin => Roles::Default,
            RoleSet::User => custom(&[USER_ROLE]),
            RoleSet::Admin => custom(&[ADMIN_ROLE, USER_ROLE]),
            RoleSet::Custom(role_ids) => Roles::Custom(CustomRoles {
                role_ids: role_ids.clone(),
            }),
        }
    }
}

fn own_grants(entry: &Entry) -> Grants {
    let mut grants = Grants::default();
    for item in &entry.principal.data {
        if let PrincipalData::Permission {
            permission_id,
            grant,
        } = item
        {
            grants.insert(*permission_id, *grant);
        }
    }
    grants
}

fn sorted(mut permissions: Vec<Permission>) -> Vec<Permission> {
    permissions.sort_unstable_by_key(|permission| *permission as u16);
    permissions.dedup();
    permissions
}

fn built_in_permissions(roles: &[BuiltInRole]) -> Vec<Permission> {
    let DefaultPermissions {
        user,
        tenant,
        superuser,
        ..
    } = DefaultPermissions::default();
    let mut permissions = Vec::new();
    if !roles.is_empty() {
        permissions.extend(user);
    }
    if roles.contains(&BuiltInRole::TenantAdmin) {
        permissions.extend(tenant);
    }
    if roles.contains(&BuiltInRole::Admin) {
        permissions.extend(superuser);
    }
    permissions
}

#[derive(Default)]
struct Held {
    roles: Vec<BuiltInRole>,
    custom_roles: Vec<u32>,
    grants: Vec<Grants>,
}

impl Held {
    fn of(directory: &Directory, entry: &Entry) -> Self {
        let mut held = Held::default();
        let mut seen: FxHashSet<u32> = FxHashSet::default();
        let mut queue = vec![entry];
        while let Some(entry) = queue.pop() {
            held.grants.push(own_grants(entry));
            for membership in &entry.member_of {
                if membership.typ != PrincipalType::Role || !seen.insert(membership.id) {
                    continue;
                }
                match membership.id {
                    ROLE_ADMIN => held.roles.push(BuiltInRole::Admin),
                    ROLE_TENANT_ADMIN => held.roles.push(BuiltInRole::TenantAdmin),
                    ROLE_USER => held.roles.push(BuiltInRole::User),
                    role => {
                        if let Some(entry) = directory.get(role) {
                            held.custom_roles.push(role);
                            queue.push(entry);
                        }
                    }
                }
            }
        }
        held
    }

    fn granted(&self, permission: V015Permission) -> bool {
        self.roles.iter().any(|role| role.holds(permission))
            || self.grants.iter().any(|grants| grants.grants(permission))
    }

    fn kept_roles(&self) -> (RoleSet, Vec<Permission>) {
        let (role_ids, given): (&[u32], &[BuiltInRole]) = match self.roles.as_slice() {
            [] => return (RoleSet::Missing, Vec::new()),
            roles if roles.contains(&BuiltInRole::Admin) => {
                (&[USER_ROLE, TENANT_ROLE], &[BuiltInRole::User])
            }
            roles if roles.contains(&BuiltInRole::TenantAdmin) => {
                (&[USER_ROLE, TENANT_ROLE], &[BuiltInRole::TenantAdmin])
            }
            _ => (&[USER_ROLE], &[BuiltInRole::User]),
        };
        (
            RoleSet::Custom(Map::new(role_ids.iter().copied().map(id).collect())),
            built_in_permissions(given),
        )
    }

    fn holds(&self, permission: V015Permission) -> bool {
        self.granted(permission) && !self.grants.iter().any(|grants| grants.denies(permission))
    }
}

pub(super) struct Effective {
    own: Held,
    ceiling: Option<Held>,
}

impl Effective {
    pub(super) fn holds(&self, permission: V015Permission) -> bool {
        self.own.holds(permission)
            && self
                .ceiling
                .as_ref()
                .is_none_or(|tenant| tenant.granted(permission))
    }

    fn holds_equivalent(&self, permission: Permission) -> bool {
        sources(permission).any(|requires| requires.iter().all(|name| self.holds(*name)))
    }

    fn withheld(&self) -> Vec<Permission> {
        if self.ceiling.is_none() {
            return Vec::new();
        }
        let mut granted: Vec<Permission> = self
            .own
            .grants
            .iter()
            .filter(|grants| !grants.is_empty())
            .flat_map(|grants| {
                grants
                    .clone()
                    .convert()
                    .list
                    .enabled_permissions
                    .into_inner()
            })
            .collect();
        granted = sorted(granted);
        granted.retain(|permission| !self.holds_equivalent(*permission));
        granted
    }
}

impl Converter<'_> {
    pub(super) fn effective(&self, entry: &Entry) -> Effective {
        let directory = self.inputs.directory;
        Effective {
            own: Held::of(directory, entry),
            ceiling: entry
                .principal
                .tenant()
                .and_then(|tenant| directory.get(tenant))
                .map(|tenant| Held::of(directory, tenant)),
        }
    }

    pub(super) fn default_roles(&mut self) -> model::Result<()> {
        let DefaultPermissions {
            user,
            group,
            tenant,
            superuser,
        } = DefaultPermissions::default();
        let mut defaults = JsonMap::new();
        for (role_id, description, permissions, list, member_roles) in [
            (
                USER_ROLE,
                "User",
                user,
                "defaultUserRoleIds",
                &[USER_ROLE][..],
            ),
            (
                GROUP_ROLE,
                "Group",
                group,
                "defaultGroupRoleIds",
                &[GROUP_ROLE],
            ),
            (
                TENANT_ROLE,
                "Tenant Administrator",
                tenant,
                "defaultTenantRoleIds",
                &[TENANT_ROLE, USER_ROLE],
            ),
            (
                ADMIN_ROLE,
                "System Administrator",
                superuser,
                "defaultAdminRoleIds",
                &[ADMIN_ROLE, USER_ROLE],
            ),
        ] {
            self.insert_role(
                role_id,
                description,
                None,
                Map::default(),
                permissions,
                Vec::new(),
            )?;
            let ids: JsonMap<String, Value> = member_roles
                .iter()
                .map(|role| (id(*role).to_string(), Value::Bool(true)))
                .collect();
            defaults.insert(list.into(), Value::Object(ids));
        }
        self.records.insert_json(
            ObjectType::Authentication,
            RegistryId::Singleton,
            &Value::Object(defaults),
        )
    }

    fn insert_role(
        &mut self,
        role_id: u32,
        description: &str,
        member_tenant_id: Option<Id>,
        role_ids: Map<Id>,
        enabled: Vec<Permission>,
        disabled: Vec<Permission>,
    ) -> model::Result<()> {
        self.records.insert(
            ObjectType::Role,
            RegistryId::Id(u64::from(role_id)),
            Role {
                description: description.into(),
                member_tenant_id,
                role_ids,
                enabled_permissions: Map::new(enabled),
                disabled_permissions: Map::new(disabled),
            },
        )
    }

    fn role_ids(&mut self, entry: &Entry) -> Vec<u32> {
        let mut role_ids = Vec::new();
        for membership in &entry.member_of {
            if membership.typ != PrincipalType::Role {
                continue;
            }
            match membership.id {
                ROLE_ADMIN => role_ids.extend([ADMIN_ROLE, USER_ROLE]),
                ROLE_TENANT_ADMIN => role_ids.extend([TENANT_ROLE, USER_ROLE]),
                ROLE_USER => role_ids.push(USER_ROLE),
                role_id
                    if self
                        .inputs
                        .directory
                        .get(role_id)
                        .is_some_and(|role| role.principal.typ == PrincipalType::Role) =>
                {
                    role_ids.push(role_id);
                }
                role_id => self.warn(
                    entry,
                    IssueKind::Dropped,
                    format!("its role {role_id} no longer exists; the role was not migrated"),
                ),
            }
        }
        role_ids.sort_unstable();
        role_ids.dedup();
        role_ids
    }

    fn role_set(&mut self, entry: &Entry) -> RoleSet {
        let role_ids = self.role_ids(entry);
        let has = |role: u32| {
            entry
                .member_of
                .iter()
                .any(|member| member.typ == PrincipalType::Role && member.id == role)
        };
        match role_ids.as_slice() {
            [] => RoleSet::Missing,
            [USER_ROLE] => RoleSet::User,
            [USER_ROLE, ADMIN_ROLE] if has(ROLE_ADMIN) => RoleSet::Admin,
            [USER_ROLE, TENANT_ROLE] if has(ROLE_TENANT_ADMIN) => RoleSet::TenantAdmin,
            _ => RoleSet::Custom(Map::new(role_ids.iter().copied().map(id).collect())),
        }
    }

    pub(super) fn access(&mut self, entry: &Entry) -> Access {
        let roles = self.role_set(entry);
        let grants = own_grants(entry);
        let has_grants = !grants.is_empty();
        let effective = self.effective(entry);
        let mut list = if has_grants {
            let converted = grants.convert();
            self.report_grants(entry, &converted);
            let mut list = converted.list;
            let unused = converted
                .undenied
                .into_iter()
                .filter(|permission| !effective.holds_equivalent(*permission));
            list.disabled_permissions = Map::new(
                list.disabled_permissions
                    .into_inner()
                    .into_iter()
                    .chain(unused)
                    .collect(),
            );
            list
        } else {
            PermissionsList::default()
        };
        let mut withheld = effective.withheld();
        withheld.retain(|permission| !list.disabled_permissions.contains(permission));
        let has_list = has_grants || !withheld.is_empty();
        if !withheld.is_empty() {
            let mut names: Vec<&str> = withheld.iter().map(|name| name.as_str()).collect();
            names.sort_unstable();
            self.warn(
                entry,
                IssueKind::Changed,
                format!(
                    "it was granted these permissions, but its tenant or another role withheld them in v0.15, so they are denied in v1: {}",
                    names.join(", ")
                ),
            );
            for permission in withheld {
                list.disabled_permissions.push(permission);
            }
        }
        let permissions = match roles {
            RoleSet::Missing => Permissions::Replace(list),
            _ if has_list => Permissions::Merge(list),
            _ => Permissions::Inherit,
        };
        Access { roles, permissions }
    }

    fn tenant_access(&mut self, entry: &Entry) -> Access {
        let mut roles = self.role_set(entry);
        let directory = self.inputs.directory;
        let held = Held::of(directory, entry);
        let granted = |permission| held.granted(permission);
        let ceiling = equivalents(granted);
        let own = own_grants(entry);
        let ignored = own.denials_of(granted, &ceiling);
        if !ignored.is_empty() {
            self.warn(
                entry,
                IssueKind::Changed,
                format!(
                    "v0.15 ignored permissions that are denied to a tenant, but v1 would enforce them, so these denials were dropped to keep what its accounts could do: {}",
                    ignored.join(", ")
                ),
            );
        }
        let has_grants = !own.is_empty();
        let mut converted = own.convert();
        converted.lost_denials.clear();
        self.report_grants(entry, &converted);
        let mut enabled = converted.list.enabled_permissions.into_inner();
        let mut denied = converted.list.disabled_permissions.into_inner();
        denied.extend(converted.undenied);

        let mut strict_roles = Vec::new();
        for role in held
            .custom_roles
            .iter()
            .filter_map(|role| directory.get(*role))
        {
            let role_denials = own_grants(role)
                .convert()
                .list
                .disabled_permissions
                .into_inner();
            if role_denials
                .iter()
                .any(|permission| ceiling.contains(permission))
            {
                strict_roles.push((role, own_grants(role).denials_of(granted, &ceiling)));
            }
            denied.extend(role_denials);
        }
        let follows_roles = strict_roles.is_empty();
        for (role, denials) in strict_roles {
            self.warn(
                entry,
                IssueKind::Changed,
                format!(
                    "v0.15 ignored what the role {} denies when a tenant holds it, but v1 would enforce it, so the permissions of the tenant's custom roles were written into the tenant, which no longer follows later changes of these roles; denials without effect: {}",
                    role.principal.name,
                    denials.join(", ")
                ),
            );
        }
        if !follows_roles {
            let (kept, given) = held.kept_roles();
            let given: FxHashSet<Permission> = given.into_iter().collect();
            let written = equivalents(|permission| {
                held.grants.iter().any(|grants| grants.grants(permission))
            });
            enabled.extend(
                ceiling
                    .iter()
                    .copied()
                    .chain(built_in_permissions(&held.roles))
                    .filter(|permission| {
                        written.contains(permission) || !given.contains(permission)
                    }),
            );
            roles = kept;
        }
        denied.retain(|permission| !ceiling.contains(permission));
        let list = PermissionsList {
            enabled_permissions: Map::new(sorted(enabled)),
            disabled_permissions: Map::new(sorted(denied)),
        };
        let permissions = match roles {
            RoleSet::Missing => Permissions::Replace(list),
            _ if has_grants || !follows_roles => Permissions::Merge(list),
            _ => Permissions::Inherit,
        };
        Access { roles, permissions }
    }

    pub(super) fn role(&mut self, entry: &Entry) -> model::Result<()> {
        let role_ids = self.role_ids(entry);
        let converted = own_grants(entry).convert();
        self.report_grants(entry, &converted);
        let member_tenant_id = self.tenant_of(entry);
        let description = match entry.principal.description() {
            Some(description) if description != entry.principal.name => {
                format!("{} ({description})", entry.principal.name)
            }
            _ => entry.principal.name.clone(),
        };
        self.insert_role(
            entry.principal.id,
            &description,
            member_tenant_id,
            Map::new(role_ids.into_iter().map(id).collect()),
            converted.list.enabled_permissions.into_inner(),
            converted.list.disabled_permissions.into_inner(),
        )
    }

    pub(super) fn tenant(&mut self, entry: &Entry) -> model::Result<()> {
        let access = self.tenant_access(entry);
        let mut limits = Vec::new();
        for item in &entry.principal.data {
            match item {
                PrincipalData::DiskQuota(quota) if *quota > 0 => {
                    limits.push((TenantStorageQuota::MaxDiskQuota, *quota));
                }
                PrincipalData::DirectoryQuota { quota, typ } => {
                    let limit = match typ {
                        PrincipalType::Individual => TenantStorageQuota::MaxAccounts,
                        PrincipalType::Group => TenantStorageQuota::MaxGroups,
                        PrincipalType::Domain => TenantStorageQuota::MaxDomains,
                        PrincipalType::List => TenantStorageQuota::MaxMailingLists,
                        PrincipalType::Role => TenantStorageQuota::MaxRoles,
                        PrincipalType::OauthClient => TenantStorageQuota::MaxOauthClients,
                        other => {
                            self.warn(
                                entry,
                                IssueKind::Dropped,
                                format!(
                                    "v1 has no tenant limit for {} principals; the limit of {quota} was dropped",
                                    other.as_str()
                                ),
                            );
                            continue;
                        }
                    };
                    limits.push((limit, u64::from(*quota)));
                }
                PrincipalData::Picture(_) => self.warn(
                    entry,
                    IssueKind::Dropped,
                    "the logo was not migrated; set it again in v1",
                ),
                _ => {}
            }
        }
        self.records.insert(
            ObjectType::Tenant,
            RegistryId::Id(u64::from(entry.principal.id)),
            Tenant {
                name: entry.principal.name.clone(),
                created_at: unknown_date(),
                logo: None,
                roles: access.tenant_roles(),
                permissions: access.permissions,
                quotas: quotas(limits),
            },
        )
    }

    pub(super) fn oauth_client(&mut self, entry: &Entry) -> model::Result<()> {
        let member_tenant_id = self.tenant_of(entry);
        let mut redirect_uris = Vec::new();
        let mut secret = None;
        let mut logo = None;
        for item in &entry.principal.data {
            match item {
                PrincipalData::Url(url) => redirect_uris.push(url.clone()),
                PrincipalData::Password(password) => secret = Some(password.clone()),
                PrincipalData::Picture(picture) => logo = Some(picture.clone()),
                _ => {}
            }
        }
        self.records.insert(
            ObjectType::OAuthClient,
            RegistryId::Id(u64::from(entry.principal.id)),
            OAuthClient {
                client_id: entry.principal.name.clone(),
                description: entry.principal.description().map(str::to_string),
                contacts: Map::new(entry.principal.emails().map(str::to_string).collect()),
                secret,
                created_at: unknown_date(),
                expires_at: None,
                member_tenant_id,
                redirect_uris: Map::new(redirect_uris),
                logo,
            },
        )
    }
}
