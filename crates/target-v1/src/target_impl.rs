/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use crate::failpoint::failpoint;
use std::{borrow::Cow, path::PathBuf};

use bytes::Bytes;
use common::storage::index::ObjectIndexBuilder;
use email::message::{messagedata::MessageData, metadata::MetadataRow, thread::ThreadSubject};
use futures::{StreamExt, TryStreamExt, stream};
use model::{
    AccountPointers, BlobCache, BlobHash, BlobWrite, CategorySet, ChangeLogRecord, ClaimId,
    Collection, Counters, Edition, GlobalBatch, GlobalKey, LogCollection, RecordBatch,
    RegistryCounter, RegistryKey, RegistryRecord, Seen, ShareNotificationRecord, SieveRecord,
    SpamModelChange, StoredObject, Target, TargetProbe, WriteMode, WriteOutcome, look_up_blob,
    store_blob,
};
use roaring::RoaringBitmap;
use store::{
    IterateParams, U32_LEN, ValueKey,
    write::{BatchBuilder, BlobLink, BlobOp, SearchIndex, ValueClass, key::DeserializeBigEndian},
};
use types::{
    blob_hash::{BLOB_HASH_LEN, BlobHash as V1BlobHash},
    collection::Collection as V1Collection,
    field::EmailField,
};

use crate::{
    blobs::SharedObjects,
    counters::v1_collection,
    error::trc_error,
    target::V1Target,
    writer::{AccountContext, BLOB_CONCURRENCY},
};

impl Target for V1Target {
    fn max_batch_bytes(&self) -> Option<u64> {
        self.batch_limit()
    }

    fn created_paths(&self) -> Vec<PathBuf> {
        self.paths()
    }

    async fn blob_store_paths(&self) -> model::Result<Vec<PathBuf>> {
        self.file_system_blob_paths().await
    }

    async fn probe(&self) -> model::Result<TargetProbe> {
        self.probe_opened_store().await
    }

    async fn prepare_store(&self, edition: Edition) -> model::Result<()> {
        self.prepare(edition).await?;
        self.write_claim().await
    }

    async fn holds_claim(&self) -> model::Result<bool> {
        self.holds_own_claim().await
    }

    async fn claim_generation(&self) -> model::Result<Option<ClaimId>> {
        self.stored_generation().await
    }

    async fn swap_claim_generation(
        &self,
        expected: Option<ClaimId>,
        next: ClaimId,
    ) -> model::Result<bool> {
        V1Target::swap_claim_generation(self, expected, next).await
    }

    async fn read_registry(
        &self,
        keys: &[RegistryKey],
    ) -> model::Result<Vec<Option<RegistryRecord>>> {
        self.registry_read(keys).await
    }

    async fn write_registry(&self, records: &[RegistryRecord]) -> model::Result<WriteOutcome> {
        self.registry_write(records).await
    }

    async fn raise_registry_counters(&self, counters: &[RegistryCounter]) -> model::Result<()> {
        self.registry_counters(counters).await
    }

    async fn delete_registry(&self, keys: &[RegistryKey]) -> model::Result<()> {
        self.registry_delete(keys).await
    }

    async fn start_server(&self) -> model::Result<()> {
        self.boot_server().await
    }

    async fn write_pointers(
        &self,
        account_id: u32,
        pointers: &AccountPointers,
    ) -> model::Result<WriteOutcome> {
        self.store_pointers(account_id, pointers).await
    }

    async fn upsert(
        &self,
        account_id: u32,
        batch: &RecordBatch,
        mode: WriteMode,
    ) -> model::Result<WriteOutcome> {
        self.upsert_with_blobs(account_id, batch, mode, &BlobCache::default())
            .await
    }

    async fn upsert_with_blobs(
        &self,
        account_id: u32,
        batch: &RecordBatch,
        mode: WriteMode,
        blobs: &BlobCache,
    ) -> model::Result<WriteOutcome> {
        let server = self.server()?;
        let context = self.account_context(server, account_id).await?;
        let mut outcome = WriteOutcome::ok();
        match batch {
            RecordBatch::Mailbox(records) => {
                self.write_mailboxes(&context, account_id, records, mode, &mut outcome)
                    .await?
            }
            RecordBatch::Calendar(records) => {
                self.write_calendars(server, &context, account_id, records, mode, &mut outcome)
                    .await?
            }
            RecordBatch::AddressBook(records) => {
                self.write_address_books(server, &context, account_id, records, mode, &mut outcome)
                    .await?
            }
            RecordBatch::FileNode(records) => {
                self.write_file_nodes(server, &context, account_id, records, mode, &mut outcome)
                    .await?
            }
            RecordBatch::Identity(records) => {
                self.write_identities(&context, account_id, records, mode)
                    .await?
            }
            RecordBatch::SieveScript(records) => {
                self.write_sieve_scripts(&context, account_id, records, mode, blobs, &mut outcome)
                    .await?
            }
            RecordBatch::Email(records) => {
                self.write_emails(&context, account_id, records, mode, blobs, &mut outcome)
                    .await?
            }
            RecordBatch::EmailSubmission(records) => {
                self.write_submissions(&context, account_id, records, mode)
                    .await?
            }
            RecordBatch::CalendarEvent(records) => {
                self.write_calendar_events(
                    server,
                    &context,
                    account_id,
                    records,
                    mode,
                    &mut outcome,
                )
                .await?
            }
            RecordBatch::CalendarEventNotification(records) => {
                self.write_event_notifications(&context, account_id, records, mode, &mut outcome)
                    .await?
            }
            RecordBatch::ContactCard(records) => {
                self.write_contacts(server, &context, account_id, records, mode, &mut outcome)
                    .await?
            }
        }
        Ok(outcome)
    }

    async fn delete(
        &self,
        account_id: u32,
        collection: Collection,
        ids: &[u32],
    ) -> model::Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let server = self.server()?;
        let context = self.account_context(server, account_id).await?;
        let collection = v1_collection(collection);
        if collection == V1Collection::Email {
            self.delete_emails(&context, account_id, ids).await
        } else {
            self.delete_documents(server, &context, account_id, collection, ids)
                .await
        }
    }

    async fn exists(
        &self,
        account_id: u32,
        collection: Collection,
        ids: &[u32],
    ) -> model::Result<RoaringBitmap> {
        let wanted = ids.iter().copied().collect::<RoaringBitmap>();
        let mut found = RoaringBitmap::new();
        let (Some(first), Some(last)) = (wanted.min(), wanted.max()) else {
            return Ok(found);
        };
        let collection = v1_collection(collection);
        self.store
            .iterate(
                IterateParams::new(
                    ValueKey::archive(account_id, collection, first),
                    ValueKey::archive(account_id, collection, last),
                )
                .no_values()
                .ascending(),
                |key, _| {
                    let document_id = key.deserialize_be_u32(key.len() - U32_LEN)?;
                    if wanted.contains(document_id) {
                        found.insert(document_id);
                    }
                    Ok(true)
                },
            )
            .await
            .map_err(trc_error)?;
        Ok(found)
    }

    async fn wipe_account(&self, account_id: u32) -> model::Result<()> {
        self.wipe(account_id).await
    }

    async fn write_changelog(
        &self,
        account_id: u32,
        rows: &[ChangeLogRecord],
    ) -> model::Result<()> {
        self.write_log_rows(account_id, rows).await
    }

    async fn write_share_notifications(
        &self,
        account_id: u32,
        records: &[ShareNotificationRecord],
    ) -> model::Result<()> {
        self.write_shares(account_id, records).await
    }

    async fn retain_share_notifications(&self, account_id: u32, keep: &[u64]) -> model::Result<()> {
        self.retain_shares(account_id, keep).await
    }

    async fn raise_counters(&self, account_id: u32, counters: &Counters) -> model::Result<()> {
        self.raise_account_counters(account_id, counters).await
    }

    async fn blobs_exist(&self, hashes: &[BlobHash]) -> model::Result<Vec<bool>> {
        let store = &self.store;
        stream::iter(hashes.iter().copied())
            .map(|hash| async move { store.blob_exists(&V1BlobHash(hash.0)).await })
            .buffered(BLOB_CONCURRENCY)
            .map_err(trc_error)
            .try_collect()
            .await
    }

    async fn stored_blobs_exist(&self, hashes: &[BlobHash]) -> model::Result<Vec<bool>> {
        let server = self.server()?;
        let blob_store = server.blob_store();
        stream::iter(hashes.iter().copied())
            .map(|hash| async move { blob_store.has_blob(hash.as_bytes()).await })
            .buffered(BLOB_CONCURRENCY)
            .map_err(trc_error)
            .try_collect()
            .await
    }

    async fn look_up_blob(&self, hash: &BlobHash) -> model::Result<StoredObject> {
        look_up_blob(&SharedObjects(self.server()?), hash).await
    }

    async fn put_blob(&self, hash: &BlobHash, data: Bytes, seen: Seen) -> model::Result<BlobWrite> {
        self.write_blob(hash, &data, seen).await
    }

    async fn commit_blobs(&self, hashes: &[BlobHash]) -> model::Result<()> {
        if hashes.is_empty() && self.server.get().is_none() {
            return Ok(());
        }
        self.commit_blobs(hashes).await
    }

    async fn put_damaged_blob(&self, hash: &BlobHash, data: Bytes) -> model::Result<()> {
        self.create_blob(hash, &data).await
    }

    async fn replace_blob(&self, hash: &BlobHash, data: Bytes) -> model::Result<()> {
        store_blob(&SharedObjects(self.server()?), hash, &data, Seen::Different).await?;
        failpoint!("blob.replaced");
        Ok(())
    }

    async fn blob_is_linked(&self, hash: &BlobHash) -> model::Result<bool> {
        let hash = V1BlobHash(hash.0);
        let mut linked = false;
        self.store
            .iterate(
                IterateParams::new(
                    ValueKey::from(ValueClass::Blob(BlobOp::Commit { hash: hash.clone() })),
                    ValueKey {
                        account_id: u32::MAX,
                        collection: u8::MAX,
                        document_id: u32::MAX,
                        class: ValueClass::Blob(BlobOp::Link {
                            hash,
                            to: BlobLink::Document,
                        }),
                    },
                )
                .no_values()
                .ascending(),
                |key, _| {
                    linked |= key.len() > BLOB_HASH_LEN;
                    Ok(!linked)
                },
            )
            .await
            .map_err(trc_error)?;
        Ok(linked)
    }

    async fn adopt_scripts(
        &self,
        account_id: u32,
        records: &[SieveRecord],
        blobs: &BlobCache,
    ) -> model::Result<()> {
        self.adopt_scripts(account_id, records, blobs).await
    }

    async fn restore_script_blobs(
        &self,
        account_id: u32,
        records: &[SieveRecord],
        blobs: &BlobCache,
    ) -> model::Result<u64> {
        self.restore_script_blobs(account_id, records, blobs).await
    }

    fn registry_blob(&self, record: &RegistryRecord) -> Option<BlobHash> {
        self.registry_blob_hash(record)
    }

    async fn write_global(&self, batch: &GlobalBatch) -> model::Result<WriteOutcome> {
        self.global_write(batch).await
    }

    async fn delete_global(&self, keys: &[GlobalKey]) -> model::Result<WriteOutcome> {
        self.global_delete(keys).await
    }

    async fn apply_final_spam_model(
        &self,
        changes: &[SpamModelChange],
    ) -> model::Result<WriteOutcome> {
        self.apply_spam_model(changes).await
    }

    async fn finalize_account(
        &self,
        account_id: u32,
        counters: &Counters,
    ) -> model::Result<WriteOutcome> {
        self.finalize_one(account_id, counters).await
    }

    async fn reopen_account(
        &self,
        account_id: u32,
        copied: &[(LogCollection, u64)],
    ) -> model::Result<()> {
        self.reopen_one(account_id, copied).await
    }

    async fn finalize_store(&self, categories: CategorySet) -> model::Result<WriteOutcome> {
        let _ = categories;
        self.finalize_all().await
    }
}

impl V1Target {
    async fn delete_emails(
        &self,
        context: &AccountContext,
        account_id: u32,
        ids: &[u32],
    ) -> model::Result<()> {
        let mut batch = self.import_batch(account_id);
        for &document_id in ids {
            if self
                .remove_email(
                    &mut batch.batch,
                    context,
                    account_id,
                    document_id,
                    EmailRemoval::Destroy,
                )
                .await?
            {
                batch.record_done(256);
            }
        }
        batch.commit(&self.store).await
    }

    pub(crate) async fn remove_email(
        &self,
        batch: &mut BatchBuilder,
        context: &AccountContext,
        account_id: u32,
        document_id: u32,
        removal: EmailRemoval,
    ) -> model::Result<bool> {
        let Some(data) = self
            .store
            .get_value::<MessageData>(ValueKey::archive(
                account_id,
                V1Collection::Email,
                document_id,
            ))
            .await
            .map_err(trc_error)?
        else {
            return Ok(false);
        };
        batch
            .with_collection(V1Collection::Email)
            .with_document(document_id)
            .custom(
                ObjectIndexBuilder::<_, ()>::new()
                    .with_current(data)
                    .with_changed_by(context.changed_by),
            )
            .map_err(trc_error)?;
        self.unindex_email_metadata(batch, account_id, document_id)
            .await?;
        if let EmailRemoval::Destroy = removal {
            batch.queue_document_unindex(SearchIndex::Email, account_id, document_id);
        }
        Ok(true)
    }

    async fn unindex_email_metadata(
        &self,
        batch: &mut BatchBuilder,
        account_id: u32,
        document_id: u32,
    ) -> model::Result<()> {
        let Some(row) = self
            .store
            .get_value::<MetadataRow>(ValueKey {
                account_id,
                collection: V1Collection::Email.into(),
                document_id,
                class: ValueClass::Immutable(EmailField::Metadata.into()),
            })
            .await
            .map_err(trc_error)?
        else {
            return Ok(());
        };
        let metadata = row.unarchive().map_err(trc_error)?;
        let headers;
        let thread_subject = match metadata.thread_subject() {
            ThreadSubject::Resolved(name) => Cow::Borrowed(name),
            ThreadSubject::InHeaders => {
                headers = row.raw_headers().map_err(trc_error)?;
                metadata.thread_subject_in(&headers)
            }
        };
        metadata.unindex(batch, &thread_subject);
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum EmailRemoval {
    Destroy,
    Replace,
}
