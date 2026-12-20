/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::collections::BTreeMap;

use rustc_hash::{FxHashMap, FxHashSet};
use types::blob_hash::BlobHash;
use utils::{sanitize_domain, sanitize_email_local};

use crate::{
    directory::{Directory, Entry},
    principal::PrincipalType,
};

const SYNTHETIC_IDS: u32 = 1 << 29;
const SYNTHETIC_RANGE: u32 = 1 << 28;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Address {
    pub(crate) local: Box<str>,
    pub(crate) domain: Box<str>,
}

impl Address {
    pub(crate) fn parse(email: &str) -> Option<Self> {
        let (local, domain) = email.rsplit_once('@')?;
        Self::new(local, domain)
    }

    fn new(local: &str, domain: &str) -> Option<Self> {
        Some(Address {
            local: sanitize_email_local(local)?.into_boxed_str(),
            domain: sanitize_domain(domain)?.into_boxed_str(),
        })
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}@{}", self.local, self.domain)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DomainOrigin {
    Principal,
    Address,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DomainEntry {
    pub(crate) id: u32,
    pub(crate) origin: DomainOrigin,
    pub(crate) tenant: Option<u32>,
    pub(crate) description: Option<Box<str>>,
    pub(crate) catch_all: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameOrigin {
    Login,
    MatchingEmail,
    DefaultDomain,
    PrimaryEmail,
    Generated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Name {
    pub(crate) address: Address,
    pub(crate) origin: NameOrigin,
}

#[derive(Debug, Default)]
pub(crate) struct Naming {
    pub(crate) domains: BTreeMap<Box<str>, DomainEntry>,
    pub(crate) invalid_domains: Vec<u32>,
    names: FxHashMap<u32, Name>,
}

const fn is_addressable(typ: PrincipalType) -> bool {
    typ.is_account() || matches!(typ, PrincipalType::List)
}

pub(crate) fn bare_names(directory: &Directory) -> impl Iterator<Item = &Entry> {
    directory.entries().iter().filter(|entry| {
        let name = entry.principal.name.as_str();
        is_addressable(entry.principal.typ)
            && !name.contains('@')
            && matching_email(entry).is_none()
    })
}

fn matching_email(entry: &Entry) -> Option<Address> {
    let name = sanitize_email_local(&entry.principal.name)?;
    entry
        .principal
        .emails()
        .filter_map(Address::parse)
        .find(|address| *address.local == *name)
}

pub(crate) fn common_domain(directory: &Directory) -> Option<Box<str>> {
    let mut uses: BTreeMap<Box<str>, usize> = directory
        .entries()
        .iter()
        .filter(|entry| entry.principal.typ == PrincipalType::Domain)
        .filter_map(|entry| sanitize_domain(&entry.principal.name))
        .map(|domain| (domain.into_boxed_str(), 0))
        .collect();
    for address in directory
        .entries()
        .iter()
        .filter(|entry| is_addressable(entry.principal.typ))
        .flat_map(|entry| entry.principal.emails())
        .filter_map(Address::parse)
    {
        *uses.entry(address.domain).or_default() += 1;
    }
    uses.into_iter()
        .rev()
        .max_by_key(|(_, count)| *count)
        .map(|(domain, _)| domain)
}

impl Naming {
    pub(crate) fn resolve(directory: &Directory, default_domain: Option<&str>) -> Self {
        let mut naming = Naming::default();
        for entry in directory.entries() {
            if entry.principal.typ != PrincipalType::Domain {
                continue;
            }
            let Some(name) = sanitize_domain(&entry.principal.name) else {
                naming.invalid_domains.push(entry.principal.id);
                continue;
            };
            naming
                .domains
                .entry(name.into_boxed_str())
                .or_insert(DomainEntry {
                    id: entry.principal.id,
                    origin: DomainOrigin::Principal,
                    tenant: entry.principal.tenant(),
                    description: entry.principal.description().map(Box::from),
                    catch_all: None,
                });
        }
        let mut taken: FxHashMap<Address, u32> = FxHashMap::default();
        for entry in directory.entries() {
            if !is_addressable(entry.principal.typ) {
                continue;
            }
            for address in entry.principal.emails().filter_map(Address::parse) {
                taken.entry(address).or_insert(entry.principal.id);
            }
        }
        for entry in directory.entries() {
            if is_addressable(entry.principal.typ)
                && let Some(login) = Address::parse(&entry.principal.name)
            {
                taken.entry(login).or_insert(entry.principal.id);
            }
        }
        for entry in directory.entries() {
            if !is_addressable(entry.principal.typ) {
                continue;
            }
            let name = naming.choose(entry, default_domain, &taken);
            if let Some(name) = name {
                taken.insert(name.address.clone(), entry.principal.id);
                naming.names.insert(entry.principal.id, name);
            }
        }
        naming.add_missing_domains(directory, default_domain);
        for entry in directory.entries() {
            if !entry.principal.typ.is_account() && entry.principal.typ != PrincipalType::List {
                continue;
            }
            for domain in entry
                .principal
                .emails()
                .filter_map(|email| email.strip_prefix('@'))
                .filter_map(sanitize_domain)
            {
                if let Some(domain) = naming.domains.get_mut(domain.as_str()) {
                    domain.catch_all.get_or_insert(entry.principal.id);
                }
            }
        }
        naming
    }

    pub(crate) fn name(&self, id: u32) -> Option<&Name> {
        self.names.get(&id)
    }

    pub(crate) fn domain(&self, name: &str) -> Option<&DomainEntry> {
        self.domains.get(name)
    }

    fn choose(
        &self,
        entry: &Entry,
        default_domain: Option<&str>,
        taken: &FxHashMap<Address, u32>,
    ) -> Option<Name> {
        let principal = &entry.principal;
        let free = |address: &Address| {
            taken
                .get(address)
                .is_none_or(|owner| *owner == principal.id)
        };
        let tenant = principal.tenant();
        let same_tenant = |address: &Address| {
            tenant.is_none()
                || self
                    .domains
                    .get(&address.domain)
                    .is_some_and(|domain| domain.tenant == tenant)
        };
        let login = if principal.name.contains('@') {
            Address::parse(&principal.name).map(|address| (address, NameOrigin::Login))
        } else {
            matching_email(entry).map(|address| (address, NameOrigin::MatchingEmail))
        };
        let by_default = default_domain
            .filter(|_| !principal.name.contains('@'))
            .and_then(|domain| Address::new(&principal.name, domain))
            .map(|address| (address, NameOrigin::DefaultDomain));
        let emails = principal
            .emails()
            .filter_map(Address::parse)
            .map(|address| (address, NameOrigin::PrimaryEmail));
        let candidates: Vec<(Address, NameOrigin)> = login
            .into_iter()
            .chain(by_default)
            .chain(emails)
            .filter(|(address, _)| free(address))
            .collect();
        let chosen = candidates
            .iter()
            .find(|(address, _)| same_tenant(address))
            .or_else(|| candidates.first())
            .cloned();
        if let Some((address, origin)) = chosen {
            return Some(Name { address, origin });
        }
        let domain = principal
            .name
            .rsplit_once('@')
            .and_then(|(_, domain)| sanitize_domain(domain))
            .or_else(|| default_domain.map(str::to_string))
            .or_else(|| self.fallback_domain(tenant))?;
        let local: String = principal
            .name
            .split('@')
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect();
        let local = if local.is_empty() {
            principal.typ.as_str().replace(' ', "-").to_lowercase()
        } else {
            local
        };
        let mut candidate = format!("{local}-{}", principal.id);
        loop {
            let address = Address::new(&candidate, &domain)?;
            if free(&address) {
                return Some(Name {
                    address,
                    origin: NameOrigin::Generated,
                });
            }
            candidate.push('-');
            candidate.push('1');
        }
    }

    fn fallback_domain(&self, tenant: Option<u32>) -> Option<String> {
        self.domains
            .iter()
            .find(|(_, domain)| domain.tenant == tenant)
            .or_else(|| self.domains.iter().next())
            .map(|(name, _)| name.to_string())
    }

    fn add_missing_domains(&mut self, directory: &Directory, default_domain: Option<&str>) {
        let mut missing: BTreeMap<Box<str>, DomainOrigin> = BTreeMap::new();
        let mut owners: FxHashMap<Box<str>, Option<u32>> = FxHashMap::default();
        for entry in directory.entries() {
            if !is_addressable(entry.principal.typ) {
                continue;
            }
            let name = self
                .names
                .get(&entry.principal.id)
                .map(|name| &name.address);
            let emails = entry.principal.emails().filter_map(Address::parse);
            let catch_all = entry
                .principal
                .emails()
                .filter_map(|email| email.strip_prefix('@'))
                .filter_map(sanitize_domain)
                .map(String::into_boxed_str);
            for domain in name
                .into_iter()
                .map(|address| address.domain.clone())
                .chain(emails.map(|address| address.domain))
                .chain(catch_all)
            {
                if !self.domains.contains_key(&domain) {
                    let tenant = entry.principal.tenant();
                    owners
                        .entry(domain.clone())
                        .and_modify(|owner| {
                            if *owner != tenant {
                                *owner = None;
                            }
                        })
                        .or_insert(tenant);
                    missing.entry(domain).or_insert(DomainOrigin::Address);
                }
            }
        }
        if let Some(domain) = default_domain
            && !self.domains.contains_key(domain)
        {
            missing.insert(domain.into(), DomainOrigin::Default);
            owners.insert(domain.into(), None);
        }
        let mut used: FxHashSet<u32> = directory
            .entries()
            .iter()
            .map(|entry| entry.principal.id)
            .collect();
        for (name, origin) in missing {
            let id = synthetic_id(name.as_bytes(), &mut used);
            let tenant = owners.get(&name).copied().flatten();
            self.domains.insert(
                name,
                DomainEntry {
                    id,
                    origin,
                    tenant,
                    description: None,
                    catch_all: None,
                },
            );
        }
    }
}

pub(crate) fn synthetic_id(seed: &[u8], used: &mut FxHashSet<u32>) -> u32 {
    let hash = BlobHash::generate(seed);
    let seed = hash
        .as_slice()
        .first_chunk::<4>()
        .map_or(0, |bytes| u32::from_be_bytes(*bytes));
    let mut offset = seed % SYNTHETIC_RANGE;
    while !used.insert(SYNTHETIC_IDS + offset) {
        offset = (offset + 1) % SYNTHETIC_RANGE;
    }
    SYNTHETIC_IDS + offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        directory::testkit::{directory, email, principal},
        principal::PrincipalData,
    };

    fn address(naming: &Naming, id: u32) -> (String, NameOrigin) {
        let name = naming.name(id).expect("name");
        (name.address.to_string(), name.origin)
    }

    // Each account name becomes an address by the first rule that gives a free one
    #[test]
    fn accounts_get_unique_addresses() {
        let directory = directory(
            vec![
                principal(0, PrincipalType::Domain, "Example.org", vec![]),
                principal(1, PrincipalType::Individual, "Alice@example.org", vec![]),
                principal(
                    2,
                    PrincipalType::Individual,
                    "bob",
                    vec![
                        email("b@example.org"),
                        PrincipalData::EmailAlias("bob@example.org".into()),
                    ],
                ),
                principal(3, PrincipalType::Individual, "carol", vec![]),
                principal(
                    4,
                    PrincipalType::Individual,
                    "bad,name",
                    vec![email("dave@example.org")],
                ),
                principal(5, PrincipalType::Individual, "alice", vec![]),
                principal(6, PrincipalType::List, "carol", vec![]),
            ],
            &[],
        );
        let naming = Naming::resolve(&directory, Some("example.org"));
        for (id, expected, origin) in [
            (1, "alice@example.org", NameOrigin::Login),
            (2, "bob@example.org", NameOrigin::MatchingEmail),
            (3, "carol@example.org", NameOrigin::DefaultDomain),
            (4, "dave@example.org", NameOrigin::PrimaryEmail),
        ] {
            assert_eq!(address(&naming, id), (expected.into(), origin));
        }
        for (id, expected) in [(5, "alice-5@example.org"), (6, "carol-6@example.org")] {
            assert_eq!(
                address(&naming, id),
                (expected.into(), NameOrigin::Generated)
            );
        }
        let bare: Vec<&str> = bare_names(&directory)
            .map(|entry| entry.principal.name.as_str())
            .collect();
        assert_eq!(bare, ["carol", "bad,name", "alice", "carol"]);
        assert_eq!(common_domain(&directory).as_deref(), Some("example.org"));
    }

    // An address that another account already receives mail at is never taken as a name
    #[test]
    fn names_do_not_take_the_address_of_another_account() {
        let directory = directory(
            vec![
                principal(0, PrincipalType::Domain, "example.org", vec![]),
                principal(1, PrincipalType::Individual, "info", vec![]),
                principal(
                    2,
                    PrincipalType::Individual,
                    "zoe@example.org",
                    vec![
                        email("zoe@example.org"),
                        PrincipalData::EmailAlias("info@example.org".into()),
                    ],
                ),
            ],
            &[],
        );
        let naming = Naming::resolve(&directory, Some("example.org"));
        assert_eq!(
            address(&naming, 1),
            ("info-1@example.org".into(), NameOrigin::Generated)
        );
        assert_eq!(
            address(&naming, 2),
            ("zoe@example.org".into(), NameOrigin::Login)
        );
    }

    // A login that is a full address keeps its name, whatever the order of the accounts
    #[test]
    fn bare_names_do_not_take_the_login_of_another_account() {
        for (bare, full) in [(1, 2), (2, 1)] {
            let directory = directory(
                vec![
                    principal(0, PrincipalType::Domain, "example.org", vec![]),
                    principal(bare, PrincipalType::Individual, "info", vec![]),
                    principal(full, PrincipalType::Individual, "info@example.org", vec![]),
                ],
                &[],
            );
            let naming = Naming::resolve(&directory, Some("example.org"));
            assert_eq!(
                address(&naming, full),
                ("info@example.org".into(), NameOrigin::Login)
            );
            assert_eq!(
                address(&naming, bare),
                (format!("info-{bare}@example.org"), NameOrigin::Generated)
            );
        }
    }

    // Without a default domain a tenant's account is named under a domain of the same tenant
    #[test]
    fn generated_names_stay_in_their_tenant() {
        let directory = directory(
            vec![
                principal(0, PrincipalType::Domain, "a.example.org", vec![]),
                principal(1, PrincipalType::Tenant, "acme", vec![]),
                principal(
                    2,
                    PrincipalType::Domain,
                    "z.example.org",
                    vec![PrincipalData::Tenant(1)],
                ),
                principal(
                    3,
                    PrincipalType::Individual,
                    "eve",
                    vec![PrincipalData::Tenant(1)],
                ),
            ],
            &[],
        );
        let naming = Naming::resolve(&directory, None);
        assert_eq!(
            address(&naming, 3),
            ("eve-3@z.example.org".into(), NameOrigin::Generated)
        );
    }

    // Domains that only addresses mention are created with the same id in every run
    #[test]
    fn missing_domains_are_created_with_stable_ids() {
        let account = |id, domain: &str| {
            principal(
                id,
                PrincipalType::Individual,
                &format!("u{id}@{domain}"),
                vec![email(&format!("@{domain}"))],
            )
        };
        let first = Naming::resolve(&directory(vec![account(1, "one.example.org")], &[]), None);
        let second = Naming::resolve(
            &directory(
                vec![account(1, "one.example.org"), account(2, "two.example.org")],
                &[],
            ),
            Some("main.example.org"),
        );
        let one = first.domain("one.example.org").expect("domain");
        assert_eq!(Some(one), second.domain("one.example.org"));
        assert_eq!(one.origin, DomainOrigin::Address);
        assert_eq!(one.catch_all, Some(1));
        let main = second.domain("main.example.org").expect("domain");
        assert_eq!(main.origin, DomainOrigin::Default);
        assert_ne!(main.id, one.id);
    }
}
