/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

mod account;
mod tenancy;
#[cfg(test)]
mod tests;

pub use tenancy::V015_ROLE_IDS;

use std::{collections::BTreeMap, ops::Bound};

use model::{Issue, IssueKind, RegistryId, RegistryKey, RegistryRecord, Severity, Subject};
use registry::{
    schema::{
        prelude::{Object, ObjectInner, ObjectType},
        structs::{
            BlobStore, CertificateManagement, DkimManagement, DnsManagement, Domain, EmailAlias,
            SubAddressing,
        },
    },
    types::{EnumImpl, datetime::UTCDateTime, list::List, map::Map},
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use serde_json::{Value, json};
use types::id::Id;
use utils::{map::vec_map::VecMap, sanitize_domain};

use crate::{
    directory::{Directory, Entry},
    encryption::EncryptionParams,
    export::Export,
    naming::{Address, DomainOrigin, Naming, common_domain, synthetic_id},
    permissions::ConvertedGrants,
    principal::PrincipalType,
};

pub(crate) struct Inputs<'x> {
    pub(crate) directory: &'x Directory,
    pub(crate) encryption: &'x FxHashMap<u32, Option<EncryptionParams>>,
    pub(crate) blob_store: &'x BlobStore,
    pub(crate) export: &'x Export,
    pub(crate) default_domain: Option<&'x str>,
}

#[derive(Debug, Default)]
pub(crate) struct Records {
    objects: BTreeMap<&'static str, BTreeMap<RegistryId, Box<str>>>,
    pub(crate) issues: Vec<Issue>,
}

struct Converter<'x> {
    inputs: Inputs<'x>,
    naming: Naming,
    records: Records,
}

fn encoding(object: &str, err: &serde_json::Error) -> model::Error {
    model::Error::fatal(format!("cannot encode {object}: {err}"))
}

fn id(id: u32) -> Id {
    Id::from(id)
}

fn unknown_date() -> UTCDateTime {
    UTCDateTime::from_timestamp(0)
}

impl Records {
    pub(crate) fn types(&self) -> Vec<Box<str>> {
        self.objects.keys().map(|name| Box::from(*name)).collect()
    }

    pub(crate) fn page(
        &self,
        object: &str,
        after: Option<u64>,
        limit: usize,
    ) -> model::Result<Vec<RegistryRecord>> {
        let start = after.map_or(Bound::Unbounded, |after| {
            Bound::Excluded(RegistryId::Id(after))
        });
        self.objects
            .get(object)
            .into_iter()
            .flat_map(|records| records.range((start, Bound::Unbounded)))
            .take(limit.max(1))
            .map(|(id, json)| {
                Ok(RegistryRecord {
                    key: RegistryKey {
                        object: object.into(),
                        id: *id,
                    },
                    json: serde_json::from_str(json).map_err(|err| encoding(object, &err))?,
                })
            })
            .collect()
    }

    pub(crate) fn object_types(&self) -> impl Iterator<Item = &'static str> {
        self.objects.keys().copied()
    }

    pub(crate) fn insert(
        &mut self,
        object_type: ObjectType,
        id: RegistryId,
        inner: impl Into<ObjectInner>,
    ) -> model::Result<()> {
        self.insert_json(
            object_type,
            id,
            &Object::new(inner.into()).into_value_with_secrets(),
        )
    }

    fn insert_json(
        &mut self,
        object_type: ObjectType,
        id: RegistryId,
        value: &impl Serialize,
    ) -> model::Result<()> {
        let json =
            serde_json::to_string(value).map_err(|err| encoding(object_type.as_str(), &err))?;
        self.objects
            .entry(object_type.as_str())
            .or_default()
            .insert(id, json.into_boxed_str());
        Ok(())
    }

    pub(crate) fn report(
        &mut self,
        object_type: ObjectType,
        id: u32,
        severity: Severity,
        kind: IssueKind,
        message: impl Into<Box<str>>,
    ) {
        self.issues.push(Issue::new(
            severity,
            kind,
            Subject::Registry(RegistryKey::new(object_type.as_str(), u64::from(id))),
            message,
        ));
    }
}

const fn object_type(typ: PrincipalType) -> ObjectType {
    match typ {
        PrincipalType::List => ObjectType::MailingList,
        PrincipalType::Domain => ObjectType::Domain,
        PrincipalType::Tenant => ObjectType::Tenant,
        PrincipalType::Role => ObjectType::Role,
        PrincipalType::OauthClient => ObjectType::OAuthClient,
        PrincipalType::Individual
        | PrincipalType::Group
        | PrincipalType::Resource
        | PrincipalType::Location
        | PrincipalType::Other
        | PrincipalType::ApiKey => ObjectType::Account,
    }
}

pub(crate) fn convert(inputs: Inputs<'_>) -> model::Result<Records> {
    let default_domain = inputs.default_domain.and_then(sanitize_domain);
    let inputs = Inputs {
        default_domain: default_domain.as_deref(),
        ..inputs
    };
    let naming = Naming::resolve(inputs.directory, inputs.default_domain);
    let mut converter = Converter {
        inputs,
        naming,
        records: Records::default(),
    };
    converter.default_roles()?;
    converter.domains()?;
    let directory = converter.inputs.directory;
    for entry in directory.entries() {
        match entry.principal.typ {
            PrincipalType::Individual => converter.user(entry)?,
            PrincipalType::Group
            | PrincipalType::Resource
            | PrincipalType::Location
            | PrincipalType::Other => converter.group(entry)?,
            PrincipalType::List => converter.mailing_list(entry)?,
            PrincipalType::Tenant => converter.tenant(entry)?,
            PrincipalType::Role => converter.role(entry)?,
            PrincipalType::OauthClient => converter.oauth_client(entry)?,
            PrincipalType::ApiKey => converter.warn(
                entry,
                IssueKind::Dropped,
                format!(
                    "the API key {} was not migrated: v1 cannot use v0.15 API keys; create a new one",
                    entry.principal.name
                ),
            ),
            PrincipalType::Domain => {}
        }
    }
    for undecodable in &directory.undecodable {
        converter.records.report(
            ObjectType::Account,
            *undecodable,
            Severity::Error,
            IssueKind::Skipped,
            "undecodable v0.15 principal; it was not migrated",
        );
    }
    converter.dkim_keys()?;
    converter.settings()?;
    Ok(converter.records)
}

impl Converter<'_> {
    fn warn(&mut self, entry: &Entry, kind: IssueKind, message: impl Into<Box<str>>) {
        self.records.report(
            object_type(entry.principal.typ),
            entry.principal.id,
            Severity::Warning,
            kind,
            message,
        );
    }

    fn tenant_of(&mut self, entry: &Entry) -> Option<Id> {
        let tenant = entry.principal.tenant()?;
        if self
            .inputs
            .directory
            .get(tenant)
            .is_some_and(|tenant| tenant.principal.typ == PrincipalType::Tenant)
        {
            Some(id(tenant))
        } else {
            self.warn(
                entry,
                IssueKind::Dropped,
                format!("its tenant {tenant} no longer exists; the membership was not migrated"),
            );
            None
        }
    }

    fn domain_id(&self, address: &Address) -> Option<Id> {
        self.naming
            .domain(&address.domain)
            .map(|domain| id(domain.id))
    }

    fn aliases(&mut self, entry: &Entry, name: &Address) -> List<EmailAlias> {
        let mut aliases = List::default();
        let mut seen: FxHashSet<Address> = FxHashSet::default();
        seen.insert(name.clone());
        for email in entry.principal.emails() {
            if email.starts_with('@') {
                continue;
            }
            let address = Address::parse(email);
            match address.as_ref().and_then(|address| self.domain_id(address)) {
                Some(domain_id) => {
                    if let Some(address) = address
                        && seen.insert(address.clone())
                    {
                        aliases.push(EmailAlias {
                            enabled: true,
                            name: address.local.into(),
                            domain_id,
                            description: None,
                        });
                    }
                }
                None => self.warn(
                    entry,
                    IssueKind::Dropped,
                    format!("the e-mail address {email} is not valid in v1 and was not migrated"),
                ),
            }
        }
        aliases
    }

    fn report_grants(&mut self, entry: &Entry, grants: &ConvertedGrants) {
        if !grants.lost_grants.is_empty() {
            self.warn(
                entry,
                IssueKind::Dropped,
                format!(
                    "v1 has no equivalent of these permissions, which are no longer granted: {}",
                    grants.lost_grants.join(", ")
                ),
            );
        }
        if !grants.lost_denials.is_empty() {
            self.warn(
                entry,
                IssueKind::Dropped,
                format!(
                    "v1 cannot deny these permissions separately, so the denial was dropped and whoever it applied to may gain what they allow: {}",
                    grants.lost_denials.join(", ")
                ),
            );
        }
        if !grants.unknown.is_empty() {
            self.warn(
                entry,
                IssueKind::Dropped,
                format!(
                    "unknown v0.15 permission ids were dropped: {:?}",
                    grants.unknown
                ),
            );
        }
    }

    fn domains(&mut self) -> model::Result<()> {
        for principal in std::mem::take(&mut self.naming.invalid_domains) {
            let name = self
                .inputs
                .directory
                .get(principal)
                .map(|entry| entry.principal.name.as_str())
                .unwrap_or_default();
            self.records.report(
                ObjectType::Domain,
                principal,
                Severity::Warning,
                IssueKind::Dropped,
                format!("{name:?} is not a valid domain name in v1; the domain was not migrated"),
            );
        }
        let directory = self.inputs.directory;
        for (name, domain) in &self.naming.domains {
            if domain.origin != DomainOrigin::Principal {
                self.records.report(
                    ObjectType::Domain,
                    domain.id,
                    Severity::Warning,
                    IssueKind::Changed,
                    match domain.origin {
                        DomainOrigin::Default => format!(
                            "{name} is not a v0.15 domain; it was created as the default domain"
                        ),
                        _ => format!(
                            "{name} is not a v0.15 domain but an account uses it; v1 needs a domain for every address, so it was created and v1 treats it as local"
                        ),
                    },
                );
            }
            let member_tenant_id = domain.tenant.filter(|tenant| {
                directory
                    .get(*tenant)
                    .is_some_and(|tenant| tenant.principal.typ == PrincipalType::Tenant)
            });
            self.records.insert(
                ObjectType::Domain,
                RegistryId::Id(u64::from(domain.id)),
                Domain {
                    name: name.to_string(),
                    aliases: Map::default(),
                    is_enabled: true,
                    created_at: unknown_date(),
                    description: domain.description.as_deref().map(str::to_string),
                    logo: None,
                    certificate_management: CertificateManagement::Manual,
                    dkim_management: DkimManagement::Manual,
                    dns_management: DnsManagement::Manual,
                    member_tenant_id: member_tenant_id.map(id),
                    directory_id: None,
                    catch_all_address: domain
                        .catch_all
                        .and_then(|owner| self.naming.name(owner))
                        .map(|name| name.address.to_string()),
                    sub_addressing: SubAddressing::Enabled,
                    allow_relaying: false,
                    report_address_uri: None,
                    allow_scim_provisioning: false,
                },
            )?;
        }
        Ok(())
    }

    fn dkim_keys(&mut self) -> model::Result<()> {
        let mut used = FxHashSet::default();
        for key in &self.inputs.export.dkim {
            let seed = format!("{}/{}", key.domain, key.selector);
            let signature_id = synthetic_id(seed.as_bytes(), &mut used);
            let Some(domain) = self.naming.domain(&key.domain) else {
                self.records.report(
                    ObjectType::DkimSignature,
                    signature_id,
                    Severity::Warning,
                    IssueKind::Dropped,
                    format!(
                        "the DKIM key {} of {} was not migrated: the v0.15 store has no such domain",
                        key.selector, key.domain
                    ),
                );
                continue;
            };
            let mut json = key.json.clone();
            json.insert("domainId".into(), Value::from(id(domain.id).to_string()));
            if let Some(tenant) = domain.tenant {
                json.insert("memberTenantId".into(), Value::from(id(tenant).to_string()));
            }
            json.insert("createdAt".into(), Value::from(unknown_date().to_string()));
            json.insert("stage".into(), Value::from("active"));
            let inner = ObjectInner::deserialize(ObjectType::DkimSignature, &Value::Object(json))
                .map_err(|err| {
                model::Error::fatal(format!(
                    "the DKIM key {} of {} in the settings export is not valid: {err}",
                    key.selector, key.domain
                ))
            })?;
            self.records.insert(
                ObjectType::DkimSignature,
                RegistryId::Id(u64::from(signature_id)),
                inner,
            )?;
        }
        Ok(())
    }

    fn settings(&mut self) -> model::Result<()> {
        self.records.insert(
            ObjectType::BlobStore,
            RegistryId::Singleton,
            self.inputs.blob_store.clone(),
        )?;
        self.system_settings()
    }

    fn system_settings(&mut self) -> model::Result<()> {
        let given = self.inputs.default_domain;
        let proposed = match given {
            Some(_) => None,
            None => common_domain(self.inputs.directory),
        };
        let domain = given
            .or(proposed.as_deref())
            .and_then(|name| self.naming.domain(name).map(|domain| (name, domain.id)));
        let (severity, message) = match (&self.inputs.export.hostname, domain) {
            (Some(hostname), Some((name, domain_id))) => {
                self.records.insert_json(
                    ObjectType::SystemSettings,
                    RegistryId::Singleton,
                    &json!({
                        "defaultHostname": &**hostname,
                        "defaultDomainId": id(domain_id).to_string(),
                    }),
                )?;
                if given.is_some() {
                    return Ok(());
                }
                (
                    Severity::Info,
                    format!(
                        "v1 requires a default domain, so {name}, which most addresses use, was set as the default domain"
                    ),
                )
            }
            (Some(hostname), None) => (
                Severity::Warning,
                format!(
                    "the default host name {hostname} was not migrated, because v1 requires a default domain with it and v0.15 has no domain; set both in v1"
                ),
            ),
            (None, Some((name, _))) if given.is_some() => (
                Severity::Warning,
                format!(
                    "{name} was not set as the default domain, because v1 requires a default host name with it and no --v015-export supplied one; set both in v1, where users otherwise sign in only with their full address"
                ),
            ),
            (None, _) => return Ok(()),
        };
        self.records.issues.push(Issue::new(
            severity,
            IssueKind::Changed,
            Subject::Registry(RegistryKey::singleton(ObjectType::SystemSettings.as_str())),
            message,
        ));
        Ok(())
    }
}

fn quotas<Q: EnumImpl>(quotas: impl IntoIterator<Item = (Q, u64)>) -> VecMap<Q, u64> {
    let mut sorted: Vec<(Q, u64)> = quotas.into_iter().collect();
    sorted.sort_by_key(|(quota, _)| quota.to_id());
    sorted.dedup_by_key(|(quota, _)| quota.to_id());
    let mut quotas = VecMap::with_capacity(sorted.len());
    quotas.extend(sorted);
    quotas
}
