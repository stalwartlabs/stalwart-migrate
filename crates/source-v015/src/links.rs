/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::time::Duration;

use bytes::Bytes;
use model::{
    BlobHash, Explanation, Issue, IssueKind, RegistryId, RegistryKey, Severity, Source, StoredBlob,
    Subject, damaged_blob_message,
};
use registry::{
    schema::{
        prelude::ObjectType,
        structs::{
            ArchivedCalendarEvent, ArchivedContactCard, ArchivedEmail, ArchivedFileNode,
            ArchivedItem, ArchivedSieveScript, SpamTrainingSample,
        },
    },
    types::{EnumImpl, datetime::UTCDateTime},
};
use source_v016::{V016Source, trc_error};
use store::{
    Deserialize, IterateParams, SUBSPACE_DELETED_ITEMS, Store, U32_LEN, U64_LEN, ValueKey, rkyv,
    write::{AlignedBytes, AnyClass, Archive, ValueClass, key::DeserializeBigEndian},
};
use tokio::time::sleep;
use types::{
    blob::{BlobClass, BlobId},
    blob_hash::BlobHash as V016Hash,
    id::Id,
};

use crate::convert::Records;

const DAMAGED_SCRIPT_READS: u32 = 4;
const DAMAGED_SCRIPT_DELAY: Duration = Duration::from_millis(250);
const UNDELETE_KEY: u8 = 1;
const SAMPLE_KEY: u8 = 2;
const HASH_LEN: usize = 32;
const LINK_KEY_LEN: usize = 1 + U32_LEN + U64_LEN + HASH_LEN;
const NO_ACCOUNT: u32 = u32::MAX;
const ITEM_ID_MASK: u64 = (1 << 48) - 1;
const UNKNOWN: &str = "(not recorded)";

#[derive(Debug, Clone, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
#[rkyv(crate = rkyv)]
pub(crate) struct DeletedItem {
    pub(crate) typ: DeletedItemType,
    pub(crate) size: u32,
    pub(crate) deleted_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
#[rkyv(crate = rkyv)]
pub(crate) enum DeletedItemType {
    Email {
        from: Box<str>,
        subject: Box<str>,
        received_at: u64,
    },
    FileNode {
        name: Box<str>,
    },
    CalendarEvent {
        title: Box<str>,
        start_time: u64,
    },
    ContactCard {
        name: Box<str>,
    },
    SieveScript {
        name: Box<str>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Sample {
    id: u64,
    hash: [u8; HASH_LEN],
    account_id: u32,
    until: u64,
    is_spam: bool,
    hold: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Deleted {
    id: u64,
    hash: [u8; HASH_LEN],
    account_id: u32,
    until: u64,
    item: DeletedItem,
    script: String,
    content: Content,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Content {
    Intact,
    Damaged,
}

#[derive(Debug, Default)]
pub(crate) struct BlobLinks {
    samples: Vec<Sample>,
    deleted: Vec<Deleted>,
    undecodable: Vec<u64>,
}

fn range(prefix: u8) -> IterateParams<ValueKey<ValueClass>> {
    let key = |fill: &[u8]| {
        let mut key = Vec::with_capacity(1 + fill.len());
        key.push(prefix);
        key.extend_from_slice(fill);
        ValueKey::from(ValueClass::Any(AnyClass {
            subspace: SUBSPACE_DELETED_ITEMS,
            key,
        }))
    };
    IterateParams::new(key(&[]), key(&[u8::MAX; LINK_KEY_LEN])).ascending()
}

pub(crate) fn item_id(key: &[u8]) -> u64 {
    V016Hash::generate(key)
        .as_slice()
        .first_chunk::<U64_LEN>()
        .map_or(0, |bytes| u64::from_be_bytes(*bytes))
        & ITEM_ID_MASK
}

fn hash_at(key: &[u8], start: usize) -> Option<[u8; HASH_LEN]> {
    key.get(start..)?.first_chunk::<HASH_LEN>().copied()
}

fn blob_id(hash: [u8; HASH_LEN]) -> BlobId {
    BlobId::new(V016Hash(hash), BlobClass::default())
}

fn date(timestamp: u64) -> UTCDateTime {
    UTCDateTime::from_timestamp(i64::try_from(timestamp).unwrap_or_default())
}

async fn read_script(
    source: &V016Source,
    hash: &BlobHash,
) -> model::Result<Option<(Bytes, Content)>> {
    let mut reads = 1;
    loop {
        match source.read_stored_blob(hash).await? {
            Some(StoredBlob::Readable(data) | StoredBlob::Misread(data)) => {
                return Ok(Some((data, Content::Intact)));
            }
            None => return Ok(None),
            Some(StoredBlob::Damaged(data)) if reads == DAMAGED_SCRIPT_READS => {
                return Ok(Some((data, Content::Damaged)));
            }
            Some(StoredBlob::Damaged(_)) => {
                sleep(DAMAGED_SCRIPT_DELAY.saturating_mul(reads)).await;
                reads += 1;
            }
        }
    }
}

impl BlobLinks {
    pub(crate) async fn load(source: &V016Source, store: &Store) -> model::Result<Self> {
        let mut links = BlobLinks::default();
        store
            .iterate(range(SAMPLE_KEY), |key, value| {
                if key.len() == LINK_KEY_LEN
                    && let Some(hash) = hash_at(key, 1 + U64_LEN + U32_LEN)
                    && let [is_spam, hold, ..] = value
                {
                    links.samples.push(Sample {
                        id: item_id(key),
                        hash,
                        until: key.deserialize_be_u64(1)?,
                        account_id: key.deserialize_be_u32(1 + U64_LEN)?,
                        is_spam: *is_spam != 0,
                        hold: *hold != 0,
                    });
                }
                Ok(true)
            })
            .await
            .map_err(trc_error)?;
        store
            .iterate(range(UNDELETE_KEY), |key, value| {
                if key.len() == LINK_KEY_LEN
                    && let Some(hash) = hash_at(key, 1 + U32_LEN)
                {
                    let id = item_id(key);
                    match <Archive<AlignedBytes> as Deserialize>::deserialize(value)
                        .and_then(|archive| archive.deserialize::<DeletedItem>())
                    {
                        Ok(item) => links.deleted.push(Deleted {
                            id,
                            hash,
                            account_id: key.deserialize_be_u32(1)?,
                            until: key.deserialize_be_u64(1 + U32_LEN + HASH_LEN)?,
                            item,
                            script: String::new(),
                            content: Content::Intact,
                        }),
                        Err(_) => links.undecodable.push(id),
                    }
                }
                Ok(true)
            })
            .await
            .map_err(trc_error)?;
        for deleted in &mut links.deleted {
            if matches!(deleted.item.typ, DeletedItemType::SieveScript { .. })
                && let Some((data, content)) = read_script(source, &BlobHash(deleted.hash)).await?
            {
                let size = usize::try_from(deleted.item.size).unwrap_or(usize::MAX);
                let script = data.get(..size).unwrap_or(&data);
                deleted.script = String::from_utf8_lossy(script).into_owned();
                deleted.content = content;
            }
        }
        Ok(links)
    }

    pub(crate) fn convert(&self, records: &mut Records) -> model::Result<()> {
        for sample in &self.samples {
            records.insert(
                ObjectType::SpamTrainingSample,
                RegistryId::Id(sample.id),
                SpamTrainingSample {
                    from: UNKNOWN.into(),
                    subject: UNKNOWN.into(),
                    blob_id: blob_id(sample.hash),
                    is_spam: sample.is_spam,
                    account_id: (sample.account_id != NO_ACCOUNT)
                        .then(|| Id::from(sample.account_id)),
                    expires_at: date(sample.until),
                    delete_after_use: !sample.hold,
                },
            )?;
        }
        for deleted in &self.deleted {
            records.insert(
                ObjectType::ArchivedItem,
                RegistryId::Id(deleted.id),
                deleted.convert(),
            )?;
            if deleted.content == Content::Damaged {
                records.issues.push(
                    Issue::new(
                        Severity::Warning,
                        IssueKind::Changed,
                        Subject::Registry(RegistryKey::new(
                            ObjectType::ArchivedItem.as_str(),
                            deleted.id,
                        )),
                        damaged_blob_message(&BlobHash(deleted.hash)),
                    )
                    .explaining(Explanation::DamagedBlob(BlobHash(deleted.hash))),
                );
            }
        }
        for id in &self.undecodable {
            records.issues.push(Issue::new(
                Severity::Error,
                IssueKind::Skipped,
                Subject::Registry(RegistryKey::new(ObjectType::ArchivedItem.as_str(), *id)),
                "undecodable v0.15 deleted item; it was not migrated",
            ));
        }
        Ok(())
    }
}

impl Deleted {
    fn convert(&self) -> ArchivedItem {
        let account_id = Id::from(self.account_id);
        let archived_at = date(self.item.deleted_at);
        let archived_until = date(self.until);
        let blob_id = blob_id(self.hash);
        match &self.item.typ {
            DeletedItemType::Email {
                from,
                subject,
                received_at,
            } => ArchivedItem::Email(ArchivedEmail {
                from: from.to_string(),
                subject: subject.to_string(),
                received_at: date(*received_at),
                size: u64::from(self.item.size),
                account_id,
                archived_at,
                archived_until,
                blob_id,
            }),
            DeletedItemType::FileNode { name } => ArchivedItem::FileNode(ArchivedFileNode {
                name: name.to_string(),
                created_at: archived_at,
                account_id,
                archived_at,
                archived_until,
                blob_id,
            }),
            DeletedItemType::CalendarEvent { title, start_time } => {
                ArchivedItem::CalendarEvent(ArchivedCalendarEvent {
                    title: title.to_string(),
                    start_time: (*start_time > 0).then(|| date(*start_time)),
                    created_at: archived_at,
                    account_id,
                    archived_at,
                    archived_until,
                    blob_id,
                })
            }
            DeletedItemType::ContactCard { name } => {
                ArchivedItem::ContactCard(ArchivedContactCard {
                    name: (!name.is_empty()).then(|| name.to_string()),
                    created_at: archived_at,
                    account_id,
                    archived_at,
                    archived_until,
                    blob_id,
                })
            }
            DeletedItemType::SieveScript { name } => {
                ArchivedItem::SieveScript(ArchivedSieveScript {
                    name: name.to_string(),
                    created_at: archived_at,
                    content: self.script.clone(),
                    account_id,
                    archived_at,
                    archived_until,
                    blob_id,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Deleted scripts keep their text, which v0.16 stores in the record, and dates keep their v0.15 values
    #[test]
    fn converts_deleted_items_and_samples() {
        let links = BlobLinks {
            samples: vec![Sample {
                id: 5,
                hash: [1; HASH_LEN],
                account_id: NO_ACCOUNT,
                until: 1_800_000_000,
                is_spam: true,
                hold: true,
            }],
            deleted: vec![Deleted {
                id: 6,
                hash: [2; HASH_LEN],
                account_id: 3,
                until: 1_800_000_000,
                item: DeletedItem {
                    typ: DeletedItemType::SieveScript { name: "old".into() },
                    size: 5,
                    deleted_at: 1_700_000_000,
                },
                script: "keep;".into(),
                content: Content::Intact,
            }],
            undecodable: vec![7],
        };
        let mut records = Records::default();
        links.convert(&mut records).expect("convert");
        let sample = records
            .page(ObjectType::SpamTrainingSample.as_str(), None, 10)
            .expect("page");
        let [sample] = sample.as_slice() else {
            panic!("{sample:?}");
        };
        assert_eq!(sample.key.id, RegistryId::Id(5));
        assert_eq!(sample.json["isSpam"], true);
        assert_eq!(sample.json["deleteAfterUse"], false);
        assert!(sample.json["accountId"].is_null());
        let deleted = records
            .page(ObjectType::ArchivedItem.as_str(), None, 10)
            .expect("page");
        let [deleted] = deleted.as_slice() else {
            panic!("{deleted:?}");
        };
        assert_eq!(deleted.json["@type"], "SieveScript");
        assert_eq!(deleted.json["content"], "keep;");
        assert_eq!(deleted.json["archivedAt"], date(1_700_000_000).to_string());
        assert_eq!(
            deleted.json["archivedUntil"],
            date(1_800_000_000).to_string()
        );
        assert_eq!(records.issues.len(), 1);
    }

    // Ids derive from the key alone and fit the 48 bits the registry keeps for them
    #[test]
    fn item_ids_are_stable() {
        assert_eq!(item_id(b"one"), item_id(b"one"));
        assert_ne!(item_id(b"one"), item_id(b"two"));
        assert!(item_id(b"one") <= ITEM_ID_MASK);
    }
}
