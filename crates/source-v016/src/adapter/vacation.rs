/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::borrow::Cow;

use email::sieve::SieveScript;
use model::{
    ChangeLogRecord, ChangeSet, Collection, Issue, IssueKind, LogCollection, LogEntry, RecordBatch,
    RecordPage, Severity, Subject,
};
use store::{
    IndexKey, IndexKeyPrefix, IterateParams, Store, U32_LEN,
    write::{AlignedBytes, Archive, key::DeserializeBigEndian},
};
use types::field::{Field, SieveField};

use super::{
    error::trc_error,
    keys::{archive_key, get_property},
    records,
};

pub(super) const MANAGED_SCRIPT_ID: u32 = 0;
const VACATION_SCRIPT_NAME: &[u8] = b"vacation";
const SIEVE: u8 = Collection::SieveScript.as_u8();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VacationScript {
    Absent,
    Managed(u32),
    Blocked(u32),
}

impl VacationScript {
    pub(super) async fn locate(store: &Store, account_id: u32) -> model::Result<Self> {
        let key_len = IndexKeyPrefix::len() + VACATION_SCRIPT_NAME.len() + U32_LEN;
        let field = u8::from(SieveField::Name);
        let mut found = None;
        store
            .iterate(
                IterateParams::new(
                    IndexKey {
                        account_id,
                        collection: SIEVE,
                        document_id: 0,
                        field,
                        key: VACATION_SCRIPT_NAME,
                    },
                    IndexKey {
                        account_id,
                        collection: SIEVE,
                        document_id: u32::MAX,
                        field,
                        key: VACATION_SCRIPT_NAME,
                    },
                )
                .no_values(),
                |key, _| {
                    if key.len() == key_len {
                        found = Some(key.deserialize_be_u32(key.len() - U32_LEN)?);
                        return Ok(false);
                    }
                    Ok(true)
                },
            )
            .await
            .map_err(trc_error)?;
        let Some(document_id) = found else {
            return Ok(Self::Absent);
        };
        let is_vacation = get_property::<Archive<AlignedBytes>>(
            store,
            account_id,
            SIEVE,
            document_id,
            Field::ARCHIVE.into(),
        )
        .await
        .and_then(|archive| {
            archive
                .map(|archive| {
                    archive
                        .unarchive::<SieveScript>()
                        .map(|script| script.vacation_response.is_some())
                        .map_err(trc_error)
                })
                .unwrap_or(Ok(false))
        });
        match is_vacation {
            Ok(true) => {}
            Ok(false) => return Ok(Self::Absent),
            Err(err) if err.is_transient() || err.is_fatal() => return Err(err),
            Err(_) => return Ok(Self::Absent),
        }
        if document_id == MANAGED_SCRIPT_ID || !slot_taken(store, account_id).await? {
            Ok(Self::Managed(document_id))
        } else {
            Ok(Self::Blocked(document_id))
        }
    }

    fn moved(self) -> Option<u32> {
        match self {
            Self::Managed(document_id) if document_id != MANAGED_SCRIPT_ID => Some(document_id),
            _ => None,
        }
    }

    pub(super) fn source_ids<'x>(self, ids: &'x [u32]) -> Cow<'x, [u32]> {
        match self.moved() {
            Some(source_id) if ids.contains(&MANAGED_SCRIPT_ID) => {
                let mut mapped: Vec<u32> = ids
                    .iter()
                    .map(|&id| {
                        if id == MANAGED_SCRIPT_ID {
                            source_id
                        } else {
                            id
                        }
                    })
                    .collect();
                mapped.sort_unstable();
                mapped.dedup();
                mapped.into()
            }
            _ => ids.into(),
        }
    }

    pub(super) async fn remap_scan(
        self,
        store: &Store,
        account_id: u32,
        after: Option<u32>,
        page: &mut RecordPage,
    ) -> model::Result<()> {
        if let (Some(source_id), RecordBatch::SieveScript(list)) = (self.moved(), &mut page.batch) {
            if after.is_some() {
                list.retain(|record| record.document_id != source_id);
            } else if !list.iter().any(|record| record.document_id == source_id) {
                let found =
                    records::read(store, account_id, Collection::SieveScript, &[source_id]).await?;
                if let RecordBatch::SieveScript(found) = found.batch {
                    list.extend(found);
                }
            }
        }
        self.remap_page(page);
        Ok(())
    }

    pub(super) fn remap_page(self, page: &mut RecordPage) {
        let RecordBatch::SieveScript(list) = &mut page.batch else {
            return;
        };
        match self {
            Self::Managed(_) => {
                let Some(source_id) = self.moved() else {
                    return;
                };
                let Some(record) = list
                    .iter_mut()
                    .find(|record| record.document_id == source_id)
                else {
                    return;
                };
                record.document_id = MANAGED_SCRIPT_ID;
                list.sort_unstable_by_key(|record| record.document_id);
            }
            Self::Blocked(source_id) => {
                if list.iter().any(|record| record.document_id == source_id) {
                    page.issues.push(Issue::new(
                        Severity::Warning,
                        IssueKind::Changed,
                        Subject::Document {
                            collection: Collection::SieveScript,
                            document_id: source_id,
                        },
                        "the vacation response stays a plain Sieve script because document 0 holds another script; it keeps working but must be recreated to show as a vacation response",
                    ));
                }
            }
            Self::Absent => {}
        }
    }

    pub(super) async fn remap_changes(
        self,
        store: &Store,
        account_id: u32,
        changes: &mut ChangeSet,
    ) -> model::Result<()> {
        if let Some(source_id) = self.moved() {
            for bitmap in [
                &mut changes.inserted,
                &mut changes.updated,
                &mut changes.deleted,
            ] {
                if bitmap.remove(source_id) {
                    bitmap.insert(MANAGED_SCRIPT_ID);
                }
            }
        } else if self == Self::Absent
            && !changes.deleted.is_empty()
            && !slot_taken(store, account_id).await?
        {
            changes.deleted.insert(MANAGED_SCRIPT_ID);
        }
        Ok(())
    }

    pub(super) fn remap_changelog(self, records: &mut [ChangeLogRecord]) {
        let Some(source_id) = self.moved().map(u64::from) else {
            return;
        };
        for record in records {
            if let (LogCollection::SieveScript, LogEntry::Changes(changes)) =
                (record.collection, &mut record.entry)
            {
                for id in changes
                    .inserted_items
                    .iter_mut()
                    .chain(changes.updated_items.iter_mut())
                    .chain(changes.deleted_items.iter_mut())
                {
                    if *id == source_id {
                        *id = u64::from(MANAGED_SCRIPT_ID);
                    }
                }
            }
        }
    }

    pub(super) fn remap_active(self, active: Option<u32>) -> Option<u32> {
        match (active, self.moved()) {
            (Some(active), Some(source_id)) if active == source_id => Some(MANAGED_SCRIPT_ID),
            _ => active,
        }
    }
}

async fn slot_taken(store: &Store, account_id: u32) -> model::Result<bool> {
    store
        .key_exists(archive_key(account_id, SIEVE, MANAGED_SCRIPT_ID))
        .await
        .map_err(trc_error)
}
