/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::{
    pin::pin,
    sync::{Mutex, PoisonError, RwLock},
};

use bytes::Bytes;
use futures::{StreamExt, stream};
use model::{
    BlobHash, Collection, Explanation, Issue, IssueKind, QueuedMessageRecord, RecordBatch, Seen,
    Severity, Source, StoredBlob, StoredObject, Subject, Target, WriteMode, damaged_blob_message,
};
use rustc_hash::{FxHashMap, FxHashSet};
use state::{ReportRow, StateStore};
use tokio::time::sleep;

use super::{
    BlobMode, ErrorPolicy, RegistryConverter, RunKind,
    blobs::{HeldSlot, SHARED_BLOB_READS},
    context::Context,
    error::RunError,
    job::AccountJob,
    retry::{RetryPolicy, retry},
    stats::add,
};
use crate::failpoint::failpoint;

const DAMAGED_BLOB_READS: u32 = 4;
const NAMED_DAMAGE: usize = 20;
pub(super) const CONTENT_MISMATCH: &str = "its content does not match its key";

#[derive(Default)]
pub(crate) struct DamagedBlobs(RwLock<FxHashSet<BlobHash>>);

impl DamagedBlobs {
    pub(super) fn insert(&self, hash: BlobHash) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(hash);
    }

    pub(super) fn contains(&self, hash: &BlobHash) -> bool {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(hash)
    }

    fn is_empty(&self) -> bool {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }
}

#[derive(Default)]
pub(crate) struct FlaggedDocuments(Mutex<FxHashSet<(u32, Collection, u32)>>);

impl FlaggedDocuments {
    pub(super) fn record(&self, account_id: u32, issues: &[Issue]) {
        let mut flagged = None;
        for issue in issues {
            if let Subject::Document {
                collection,
                document_id,
            } = issue.subject
                && (issue.severity == Severity::Error
                    || matches!(issue.explains, Some(Explanation::DamagedBlob(_))))
            {
                flagged
                    .get_or_insert_with(|| self.0.lock().unwrap_or_else(PoisonError::into_inner))
                    .insert((account_id, collection, document_id));
            }
        }
    }

    fn clear(&self, account_id: u32, collection: Collection, document_id: u32) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(account_id, collection, document_id));
    }

    fn contains(&self, account_id: u32, collection: Collection, document_id: u32) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&(account_id, collection, document_id))
    }
}

pub(super) enum CheckedBlob {
    Readable(Bytes),
    Misread(Bytes),
    Damaged(Bytes),
    Unreadable(Box<str>),
    Missing,
}

pub(super) async fn read_checked<S: Source, T: Target>(
    source: &S,
    target: &T,
    policy: RetryPolicy,
    mode: BlobMode,
    hash: &BlobHash,
    mut slot: Option<&mut HeldSlot>,
) -> model::Result<CheckedBlob> {
    let mut reads = 1;
    loop {
        let read = match retry(policy, || source.read_stored_blob(hash)).await {
            Ok(Some(StoredBlob::Readable(data))) => return Ok(CheckedBlob::Readable(data)),
            Ok(Some(StoredBlob::Misread(data))) => return Ok(CheckedBlob::Misread(data)),
            Ok(None) => return Ok(CheckedBlob::Missing),
            Ok(Some(StoredBlob::Damaged(data))) => CheckedBlob::Damaged(data),
            Err(model::Error::Account(message)) => CheckedBlob::Unreadable(message),
            Err(err) => return Err(err),
        };
        if mode == BlobMode::Shared
            && let StoredObject::Complete(data) =
                retry(policy, || target.look_up_blob(hash)).await?
        {
            return Ok(CheckedBlob::Readable(data));
        }
        if reads == DAMAGED_BLOB_READS {
            return Ok(read);
        }
        let delay = policy.base_delay.saturating_mul(1 << reads);
        match slot.as_deref_mut() {
            Some(slot) => slot.pause(delay).await?,
            None => sleep(delay).await,
        }
        reads += 1;
    }
}

pub(super) async fn read_matching<S: Source>(
    source: &S,
    policy: RetryPolicy,
    hash: &BlobHash,
) -> model::Result<Option<Bytes>> {
    let mut reads = 1;
    loop {
        match retry(policy, || source.read_stored_blob(hash)).await {
            Ok(Some(StoredBlob::Readable(data) | StoredBlob::Misread(data))) => {
                return Ok(Some(data));
            }
            Ok(None) => return Ok(None),
            Ok(Some(StoredBlob::Damaged(_))) | Err(model::Error::Account(_)) => {
                if reads == DAMAGED_BLOB_READS {
                    return Ok(None);
                }
            }
            Err(err) => return Err(err),
        }
        sleep(policy.base_delay.saturating_mul(1 << reads)).await;
        reads += 1;
    }
}

pub(super) type DamagedReports = FxHashMap<u32, Vec<ReportRow>>;

impl<S: Source, T: Target, St: StateStore, C: RegistryConverter> Context<S, T, St, C> {
    pub(super) async fn read_blob_checked(&self, hash: &BlobHash) -> Result<CheckedBlob, RunError> {
        let read = read_checked(
            &*self.source,
            &*self.target,
            self.policy(),
            self.options.blob_mode,
            hash,
            None,
        )
        .await?;
        if matches!(read, CheckedBlob::Damaged(_)) {
            self.damaged.insert(*hash);
        }
        Ok(read)
    }

    fn damage_verdict(&self, hash: &BlobHash) -> (Severity, Box<str>) {
        let (severity, outlook) = match (self.options.kind, self.options.errors) {
            (RunKind::Final, ErrorPolicy::Refuse) => (
                Severity::Error,
                "the final run stops here: restore the blob and repeat the run, or accept the damage with --allow-errors",
            ),
            (RunKind::Final, ErrorPolicy::Allow) => {
                (Severity::Warning, "this was accepted with --allow-errors")
            }
            (RunKind::Incremental, _) => (
                Severity::Warning,
                "every run reads it again, and the final run stops if it still does not match",
            ),
        };
        (
            severity,
            format!("{}; {outlook}", damaged_blob_message(hash)).into(),
        )
    }

    pub(super) fn judge_issue(&self, issue: &mut Issue) {
        if let (IssueKind::Changed, Some(Explanation::DamagedBlob(hash))) =
            (issue.kind, &issue.explains)
        {
            (issue.severity, issue.message) = self.damage_verdict(hash);
        }
    }

    pub(super) async fn outstanding_damage(&self) -> Result<u64, RunError> {
        let accepted = self.accepted_errors().await?;
        let mut rows = self.state.damaged_reports().await?;
        rows.retain(|row| {
            row.run_id > accepted
                && !is_queued(row)
                && document_of(row).is_none_or(|(_, collection, _)| {
                    self.options.categories.contains_collection(collection)
                })
        });
        if rows.is_empty() {
            return Ok(0);
        }
        let accounts: FxHashSet<u32> = self
            .state
            .accounts()
            .await?
            .into_iter()
            .map(|account| account.account_id)
            .collect();
        rows.retain(|row| row.account_id.is_none_or(|id| accounts.contains(&id)));
        if self.options.kind == RunKind::Final {
            for row in rows.iter().take(NAMED_DAMAGE) {
                tracing::warn!(
                    account_id = row.account_id,
                    object = row.object.as_deref(),
                    object_id = row.object_id,
                    "{}",
                    row.message
                );
            }
        }
        Ok(rows.len() as u64)
    }

    pub(super) fn damaged_blob(&self, subject: Subject, hash: BlobHash) -> Issue {
        Issue::new(
            Severity::Warning,
            IssueKind::Changed,
            subject,
            damaged_blob_message(&hash),
        )
        .explaining(Explanation::DamagedBlob(hash))
    }

    pub(super) async fn settle_damaged(
        &self,
        account_id: u32,
        batch: &mut RecordBatch,
    ) -> Result<Vec<BlobHash>, RunError> {
        if self.damaged.is_empty() {
            return Ok(Vec::new());
        }
        let collection = batch.collection();
        let mut refs = Vec::new();
        batch.collect_blob_refs(&mut refs);
        refs.retain(|(hash, _)| self.damaged.contains(hash));
        if refs.is_empty() {
            return Ok(Vec::new());
        }
        let is_script = collection == Collection::SieveScript;
        let issues = refs
            .iter()
            .map(|&(hash, document_id)| {
                let subject = Subject::Document {
                    collection,
                    document_id,
                };
                if is_script {
                    Issue::new(
                        Severity::Error,
                        IssueKind::Skipped,
                        subject,
                        format!(
                            "blob {hash} of this script was not used: {CONTENT_MISMATCH}; the script was not copied, and the target has it only as an earlier run left it, if one copied it"
                        ),
                    )
                    .explaining(Explanation::DamagedBlob(hash))
                } else {
                    self.damaged_blob(subject, hash)
                }
            })
            .collect();
        if is_script {
            batch.retain_ids(|id| !refs.iter().any(|(_, document_id)| *document_id == id));
            add(&self.stats.objects_skipped, refs.len() as u64);
        }
        self.report(Some(account_id), issues).await?;
        let mut hashes: Vec<BlobHash> = refs.into_iter().map(|(hash, _)| hash).collect();
        hashes.sort_unstable();
        hashes.dedup();
        Ok(hashes)
    }

    pub(super) async fn recheck_damaged_blobs(
        &self,
        mut rows: Vec<ReportRow>,
    ) -> Result<DamagedReports, RunError> {
        let mut hashes: Vec<BlobHash> = rows.iter().filter_map(damaged_hash).collect();
        hashes.sort_unstable();
        hashes.dedup();
        if hashes.is_empty() {
            return Ok(DamagedReports::default());
        }
        failpoint!("damaged.recheck");
        let mut healed = FxHashSet::default();
        {
            let mut reads = pin!(
                stream::iter(hashes)
                    .map(|hash| async move {
                        self.recheck_damaged_blob(hash)
                            .await
                            .map(|healed| (hash, healed))
                    })
                    .buffer_unordered(SHARED_BLOB_READS)
            );
            while let Some(read) = reads.next().await {
                let (hash, is_healed) = read?;
                if is_healed {
                    healed.insert(hash);
                }
            }
        }
        failpoint!("damaged.rechecked");
        let documents = rows.extract_if(.., |row| document_of(row).is_some());
        let mut by_account = DamagedReports::default();
        for row in documents {
            if let Some((account_id, ..)) = document_of(&row) {
                by_account.entry(account_id).or_default().push(row);
            }
        }
        let mut resolved = Vec::new();
        let mut left = Vec::new();
        for row in rows {
            let Some(hash) = damaged_hash(&row) else {
                continue;
            };
            if healed.contains(&hash) || !self.retry(|| self.target.blob_is_linked(&hash)).await? {
                resolved.extend(row.id);
            } else if !is_queued(&row) {
                left.push(row);
            }
        }
        self.state.delete_reports(resolved).await?;
        self.renew_damaged(left).await?;
        Ok(by_account)
    }

    async fn recheck_damaged_blob(&self, hash: BlobHash) -> Result<bool, RunError> {
        let _slot = self.blob_slot().await?;
        self.check_shutdown()?;
        let data = match self.read_blob_checked(&hash).await? {
            CheckedBlob::Readable(data) => data,
            CheckedBlob::Misread(data) => {
                if self.options.blob_mode == BlobMode::Shared {
                    self.state
                        .add_blobs(self.run_id, vec![(hash, data.len() as u64)])
                        .await?;
                }
                data
            }
            CheckedBlob::Damaged(_) | CheckedBlob::Unreadable(_) | CheckedBlob::Missing => {
                self.unhealed.insert(hash);
                return Ok(false);
            }
        };
        if self.options.blob_mode == BlobMode::Copy {
            self.retry(|| self.target.put_blob(&hash, data.clone(), Seen::Unknown))
                .await?;
            self.commit_blobs(&[hash]).await?;
        }
        Ok(true)
    }

    pub(super) async fn renew_damaged(&self, mut rows: Vec<ReportRow>) -> Result<(), RunError> {
        if rows.is_empty() {
            return Ok(());
        }
        let accepted = self.accepted_errors().await?;
        rows.retain(|row| row.run_id > accepted);
        for row in &mut rows {
            if let Some(hash) = damaged_hash(row)
                && IssueKind::parse(&row.category) == Some(IssueKind::Changed)
            {
                (row.severity, row.message) = self.damage_verdict(&hash);
            }
        }
        if rows.is_empty() {
            return Ok(());
        }
        let added = self.state.renew_reports(self.run_id, rows).await?;
        add(&self.stats.issues, added.rows);
        add(&self.stats.errors, added.errors);
        Ok(())
    }
}

impl<S: Source, T: Target, St: StateStore, C: RegistryConverter> AccountJob<'_, S, T, St, C> {
    pub(crate) async fn retry_damaged(&mut self, rows: Vec<ReportRow>) -> Result<(), RunError> {
        let mut rows = rows;
        rows.sort_unstable_by(|left, right| {
            (&left.object, left.object_id).cmp(&(&right.object, right.object_id))
        });
        for rows in rows.chunk_by(|left, right| left.object == right.object) {
            let Some((_, collection, _)) = rows.first().and_then(document_of) else {
                continue;
            };
            if !self.includes(collection) {
                continue;
            }
            for rows in rows.chunks(self.context.options.tuning.batch_ops.max(1)) {
                self.retry_damaged_documents(collection, rows).await?;
            }
        }
        Ok(())
    }

    async fn retry_damaged_documents(
        &mut self,
        collection: Collection,
        rows: &[ReportRow],
    ) -> Result<(), RunError> {
        let context = self.context;
        let account_id = self.account_id;
        let mut ids: Vec<u32> = rows
            .iter()
            .filter_map(|row| document_of(row).map(|(_, _, document_id)| document_id))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        for document_id in &ids {
            context.flagged.clear(account_id, collection, *document_id);
        }
        let mut present = FxHashSet::default();
        let mut damaged = FxHashSet::default();
        let mut pending = ids.iter().copied();
        let mut refs = Vec::new();
        let mut found = Vec::new();
        while let Some(mut batch) = self.read_next(collection, &mut pending).await? {
            batch.collect_ids(&mut found);
            present.extend(found.drain(..));
            batch.collect_blob_refs(&mut refs);
            for (hash, document_id) in refs.drain(..) {
                if context.unhealed.contains(&hash) {
                    damaged.insert(document_id);
                }
            }
            batch.retain_ids(|id| !damaged.contains(&id));
            self.write_chunked(&mut batch, WriteMode::Replace).await?;
            failpoint!("damaged.rewritten");
        }
        let copied = context
            .retry(|| context.target.exists(account_id, collection, &ids))
            .await?;
        let resolved = |document_id: u32| {
            !damaged.contains(&document_id)
                && !context
                    .flagged
                    .contains(account_id, collection, document_id)
                && (copied.contains(document_id) || !present.contains(&document_id))
        };
        let (resolved, left): (Vec<ReportRow>, Vec<ReportRow>) = rows
            .iter()
            .cloned()
            .partition(|row| document_of(row).is_some_and(|(_, _, id)| resolved(id)));
        context.renew_damaged(left).await?;
        context
            .state
            .delete_reports(resolved.into_iter().filter_map(|row| row.id).collect())
            .await?;
        failpoint!("damaged.settled");
        Ok(())
    }
}

fn damaged_hash(row: &ReportRow) -> Option<BlobHash> {
    match row.explains {
        Some(Explanation::DamagedBlob(hash)) => Some(hash),
        _ => None,
    }
}

fn is_queued(row: &ReportRow) -> bool {
    row.object.as_deref() == Some(QueuedMessageRecord::OBJECT)
}

fn document_of(row: &ReportRow) -> Option<(u32, Collection, u32)> {
    Some((
        row.account_id?,
        Collection::parse(row.object.as_deref()?)?,
        u32::try_from(row.object_id?).ok()?,
    ))
}
