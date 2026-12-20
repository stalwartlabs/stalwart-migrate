/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use rustc_hash::FxHashMap;
use source_v016::trc_error;
use store::{
    Deserialize, IterateParams, SUBSPACE_DIRECTORY, Store, U32_LEN, ValueKey,
    write::{AlignedBytes, AnyClass, Archive, ValueClass, key::DeserializeBigEndian},
};
use utils::codec::leb128::Leb128Reader;

use crate::principal::{Principal, PrincipalType};

const PRINCIPAL_KEY: u8 = 2;
const MEMBER_OF_KEY: u8 = 5;
const MEMBER_OF_KEY_LEN: usize = 1 + 2 * U32_LEN;
const PRINCIPAL_COUNTER_COLLECTION: u8 = 7;
const MAX_KEY_LEN: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Membership {
    pub(crate) id: u32,
    pub(crate) typ: PrincipalType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) principal: Principal,
    pub(crate) member_of: Vec<Membership>,
}

#[derive(Debug, Default)]
pub(crate) struct Directory {
    entries: Vec<Entry>,
    positions: FxHashMap<u32, usize>,
    members: FxHashMap<u32, Vec<u32>>,
    pub(crate) undecodable: Vec<u32>,
    pub(crate) last_id: u32,
}

fn directory_key(prefix: u8, rest: &[u8]) -> ValueKey<ValueClass> {
    let mut key = Vec::with_capacity(1 + rest.len());
    key.push(prefix);
    key.extend_from_slice(rest);
    ValueKey::from(ValueClass::Any(AnyClass {
        subspace: SUBSPACE_DIRECTORY,
        key,
    }))
}

fn range(prefix: u8) -> IterateParams<ValueKey<ValueClass>> {
    IterateParams::new(
        directory_key(prefix, &[]),
        directory_key(prefix, &[u8::MAX; MAX_KEY_LEN]),
    )
    .ascending()
}

impl Directory {
    pub(crate) async fn load(store: &Store) -> model::Result<Self> {
        let mut principals: Vec<Principal> = Vec::new();
        let mut undecodable = Vec::new();
        store
            .iterate(range(PRINCIPAL_KEY), |key, value| {
                let Some((id, _)) = key.get(1..).unwrap_or_default().read_leb128::<u32>() else {
                    return Ok(true);
                };
                match <Archive<AlignedBytes> as Deserialize>::deserialize(value)
                    .and_then(|archive| archive.deserialize::<Principal>())
                {
                    Ok(mut principal) => {
                        principal.id = id;
                        principals.push(principal);
                    }
                    Err(_) => undecodable.push(id),
                }
                Ok(true)
            })
            .await
            .map_err(trc_error)?;
        let mut memberships: FxHashMap<u32, Vec<Membership>> = FxHashMap::default();
        store
            .iterate(range(MEMBER_OF_KEY), |key, value| {
                if key.len() == MEMBER_OF_KEY_LEN {
                    let principal = key.deserialize_be_u32(1)?;
                    let id = key.deserialize_be_u32(1 + U32_LEN)?;
                    let typ = value
                        .first()
                        .copied()
                        .map_or(Some(PrincipalType::Group), PrincipalType::from_u8);
                    if let Some(typ) = typ {
                        memberships
                            .entry(principal)
                            .or_default()
                            .push(Membership { id, typ });
                    }
                }
                Ok(true)
            })
            .await
            .map_err(trc_error)?;
        let last_id = store
            .get_counter(ValueKey {
                account_id: u32::MAX,
                collection: PRINCIPAL_COUNTER_COLLECTION,
                document_id: 0,
                class: ValueClass::DocumentId,
            })
            .await
            .map_err(trc_error)?;
        Ok(Self::new(
            principals,
            memberships,
            undecodable,
            u32::try_from(last_id).unwrap_or_default(),
        ))
    }

    pub(crate) fn new(
        mut principals: Vec<Principal>,
        mut memberships: FxHashMap<u32, Vec<Membership>>,
        mut undecodable: Vec<u32>,
        last_id: u32,
    ) -> Self {
        principals.sort_unstable_by_key(|principal| principal.id);
        undecodable.sort_unstable();
        let mut members: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        let mut entries = Vec::with_capacity(principals.len());
        let mut positions =
            FxHashMap::with_capacity_and_hasher(principals.len(), Default::default());
        for principal in principals {
            let mut member_of = memberships.remove(&principal.id).unwrap_or_default();
            member_of.sort_unstable();
            for membership in &member_of {
                members.entry(membership.id).or_default().push(principal.id);
            }
            positions.insert(principal.id, entries.len());
            entries.push(Entry {
                principal,
                member_of,
            });
        }
        let last_id = entries
            .last()
            .map_or(last_id, |entry| last_id.max(entry.principal.id));
        Directory {
            entries,
            positions,
            members,
            undecodable,
            last_id,
        }
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn get(&self, id: u32) -> Option<&Entry> {
        self.positions
            .get(&id)
            .and_then(|position| self.entries.get(*position))
    }

    pub(crate) fn members(&self, id: u32) -> impl Iterator<Item = &Entry> {
        self.members
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(|id| self.get(*id))
    }
}

#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    use crate::principal::PrincipalData;

    pub(crate) fn principal(
        id: u32,
        typ: PrincipalType,
        name: &str,
        data: Vec<PrincipalData>,
    ) -> Principal {
        Principal {
            id,
            typ,
            name: name.into(),
            data,
        }
    }

    pub(crate) fn email(address: &str) -> PrincipalData {
        PrincipalData::PrimaryEmail(address.into())
    }

    pub(crate) fn directory(
        principals: Vec<Principal>,
        memberships: &[(u32, u32, PrincipalType)],
    ) -> Directory {
        let mut member_of: FxHashMap<u32, Vec<Membership>> = FxHashMap::default();
        for (principal, id, typ) in memberships {
            member_of
                .entry(*principal)
                .or_default()
                .push(Membership { id: *id, typ: *typ });
        }
        Directory::new(principals, member_of, Vec::new(), 0)
    }
}
