/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use crate::failpoint::failpoint;
use std::{
    future::ready,
    mem,
    pin::pin,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use bytes::Bytes;
use futures::{StreamExt, stream};
use model::{
    BlobCache, BlobHash, BlobMarkers, BlobWrite, Collection, Explanation, Issue, IssueKind,
    RecordBatch, Seen, Severity, Source, StoredObject, Subject, Target,
};
use rustc_hash::FxHashMap;
use state::{AccountPhase, StateStore};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, SemaphorePermit, watch},
    task::{JoinError, JoinSet},
    time::{sleep, timeout},
};

use super::{
    BlobMode, ErrorPolicy, RegistryConverter, RunDirection,
    context::Context,
    damaged::{CONTENT_MISMATCH, CheckedBlob, read_checked},
    error::RunError,
    retry::{RetryPolicy, retry},
    stats::{add, incr},
};

pub(crate) const BLOB_MEMORY_PER_SLOT: u64 = 16 * 1024 * 1024;
const PERMIT_UNIT: u64 = 1024;
const KEPT_BLOB_BYTES: u64 = BLOB_MEMORY_PER_SLOT;
const MAX_BLOB_MEMORY_SLOTS: usize = 16;
pub(super) const SHARED_BLOB_READS: usize = 16;
const REWRITE_PAGE: u32 = 1000;
const FOLLOW_GRACE: Duration = Duration::from_millis(50);

pub(crate) struct BlobPermits {
    slots: Arc<Semaphore>,
    memory: Arc<Semaphore>,
    memory_units: u32,
    flights: Arc<BlobFlights>,
}

impl BlobPermits {
    pub(crate) fn new(concurrency: usize) -> Self {
        let concurrency = concurrency.max(1);
        let memory_slots = concurrency.min(MAX_BLOB_MEMORY_SLOTS) as u64;
        let memory_units =
            u32::try_from(memory_slots.saturating_mul(BLOB_MEMORY_PER_SLOT) / PERMIT_UNIT)
                .unwrap_or(u32::MAX)
                .min(u32::try_from(Semaphore::MAX_PERMITS).unwrap_or(u32::MAX));
        BlobPermits {
            slots: Arc::new(Semaphore::new(concurrency)),
            memory: Arc::new(Semaphore::new(memory_units as usize)),
            memory_units,
            flights: Arc::default(),
        }
    }

    fn units(&self, size: u64) -> u32 {
        u32::try_from(size.div_ceil(PERMIT_UNIT))
            .unwrap_or(u32::MAX)
            .clamp(1, self.memory_units)
    }

    pub(super) async fn reserve(&self, size: u64) -> model::Result<BlobReservation> {
        let closed = |_| model::Error::fatal("the blob slots were closed");
        let memory = self
            .memory
            .clone()
            .acquire_many_owned(self.units(size))
            .await
            .map_err(closed)?;
        let slot = self.slots.clone().acquire_owned().await.map_err(closed)?;
        Ok(BlobReservation {
            _memory: memory,
            _slot: slot,
        })
    }
}

pub(super) struct BlobReservation {
    _memory: OwnedSemaphorePermit,
    _slot: OwnedSemaphorePermit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flight {
    Running,
    Present,
    Missing,
}

#[derive(Default)]
struct BlobFlights(Mutex<FxHashMap<BlobHash, watch::Receiver<Flight>>>);

enum Claim {
    Lead(FlightLead),
    Follow(watch::Receiver<Flight>),
}

impl BlobFlights {
    fn claim(self: &Arc<Self>, hash: BlobHash) -> Claim {
        let mut flights = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(receiver) = flights.get(&hash) {
            return Claim::Follow(receiver.clone());
        }
        let (sender, receiver) = watch::channel(Flight::Running);
        flights.insert(hash, receiver);
        Claim::Lead(FlightLead {
            flights: self.clone(),
            hash,
            sender,
        })
    }
}

struct FlightLead {
    flights: Arc<BlobFlights>,
    hash: BlobHash,
    sender: watch::Sender<Flight>,
}

impl FlightLead {
    fn finish(self, flight: Flight) {
        self.sender.send_replace(flight);
    }
}

impl Drop for FlightLead {
    fn drop(&mut self) {
        self.flights
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.hash);
    }
}

async fn follow(mut receiver: watch::Receiver<Flight>) -> Flight {
    receiver
        .wait_for(|flight| *flight != Flight::Running)
        .await
        .map_or(Flight::Running, |flight| *flight)
}

#[derive(Default)]
pub(super) struct KeptBlobs {
    pub(super) cache: BlobCache,
    pub(super) memory: Option<OwnedSemaphorePermit>,
}

#[derive(Default)]
pub(super) struct SharedBlobs {
    pub(super) kept: KeptBlobs,
    pub(super) absent: AbsentBlobs,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SharedRead {
    Keep,
    Discard,
}

enum BlobCopy {
    Copied {
        hash: BlobHash,
        data: Bytes,
        state: CopyState,
        memory: OwnedSemaphorePermit,
    },
    Missing {
        hash: BlobHash,
    },
    Unreadable {
        hash: BlobHash,
        reason: Box<str>,
    },
    Followed {
        hash: BlobHash,
        size: u64,
        flight: Flight,
    },
}

#[derive(Default)]
pub(super) struct AbsentBlobs {
    pub(super) missing: Vec<BlobHash>,
    unreadable: Vec<(BlobHash, Box<str>)>,
}

impl AbsentBlobs {
    pub(super) fn is_empty(&self) -> bool {
        self.missing.is_empty() && self.unreadable.is_empty()
    }

    pub(super) fn sort(&mut self) {
        self.missing.sort_unstable();
        self.unreadable.sort_unstable_by_key(|(hash, _)| *hash);
        self.unreadable.dedup_by_key(|(hash, _)| *hash);
    }

    pub(super) fn reason(&self, hash: &BlobHash) -> Option<String> {
        if self.missing.binary_search(hash).is_ok() {
            return Some("is missing in the source".into());
        }
        self.unreadable
            .binary_search_by_key(hash, |(hash, _)| *hash)
            .ok()
            .and_then(|position| self.unreadable.get(position))
            .map(|(_, reason)| format!("cannot be decoded in the source ({reason})"))
    }
}

#[derive(Default)]
struct RestoredScripts {
    restored: u64,
    unread: u64,
}

enum Rewrite {
    NotNeeded,
    Written,
    Left(Box<str>),
}

type CopyTasks = JoinSet<model::Result<BlobCopy>>;

struct Collected {
    keep_bytes: u64,
    copied: Vec<BlobHash>,
    absent: AbsentBlobs,
    kept: Vec<(BlobHash, Bytes)>,
    kept_bytes: u64,
    held: Option<OwnedSemaphorePermit>,
    failure: Option<RunError>,
    followers: usize,
    abandoned: Vec<(BlobHash, u64)>,
}

impl Collected {
    fn evict(&mut self) {
        self.kept.clear();
        self.kept_bytes = 0;
        self.held = None;
    }
}

impl<S: Source, T: Target, St: StateStore, C: RegistryConverter> Context<S, T, St, C> {
    pub(super) async fn copy_blobs(
        &self,
        account_id: u32,
        batch: &mut RecordBatch,
    ) -> Result<KeptBlobs, RunError> {
        let mut blobs = Vec::new();
        batch.collect_blobs(&mut blobs);
        let (absent, kept, memory) = self.copy_blobs_keeping(blobs, KEPT_BLOB_BYTES).await?;
        if !absent.is_empty() {
            self.drop_absent_blob_objects(account_id, batch, &absent)
                .await?;
        }
        let damaged = self.settle_damaged(account_id, batch).await?;
        Ok(KeptBlobs {
            cache: BlobCache::from_entries(kept).with_damaged(damaged),
            memory,
        })
    }

    pub(super) async fn load_shared_blobs(
        &self,
        mut blobs: Vec<(BlobHash, u64)>,
        read: SharedRead,
    ) -> Result<SharedBlobs, RunError> {
        if blobs.is_empty() || self.source.blob_markers() == BlobMarkers::Complete {
            return Ok(SharedBlobs::default());
        }
        blobs.sort_unstable_by_key(|(hash, _)| *hash);
        blobs.dedup_by_key(|(hash, _)| *hash);
        let keep_bytes = if blobs.len() == 1 {
            u64::MAX
        } else {
            KEPT_BLOB_BYTES
        };
        let memory = if read == SharedRead::Keep {
            let expected = blobs
                .iter()
                .fold(0u64, |total, (_, size)| total.saturating_add(*size));
            Some(self.blob_memory(expected.min(keep_bytes)).await?)
        } else {
            None
        };
        let mut kept = Vec::new();
        let mut kept_bytes = 0u64;
        let mut misread = Vec::new();
        let mut absent = AbsentBlobs::default();
        let mut reads = pin!(
            stream::iter(blobs)
                .map(|(hash, size)| async move {
                    let memory = if read == SharedRead::Discard {
                        Some(self.blob_memory(size).await?)
                    } else {
                        None
                    };
                    let _slot = self.blob_slot().await?;
                    self.check_shutdown()?;
                    let blob = self.read_blob_checked(&hash).await?;
                    Ok::<_, RunError>((hash, blob, memory))
                })
                .buffer_unordered(SHARED_BLOB_READS)
        );
        while let Some(result) = reads.next().await {
            let (hash, blob, _memory) = result?;
            match blob {
                CheckedBlob::Misread(data) => {
                    misread.push((hash, data.len() as u64));
                    if read == SharedRead::Keep {
                        kept.push((hash, data));
                    }
                }
                CheckedBlob::Damaged(data) => {
                    if read == SharedRead::Keep {
                        kept.push((hash, data));
                    }
                }
                CheckedBlob::Readable(data) => {
                    let size = data.len() as u64;
                    if read == SharedRead::Keep && kept_bytes.saturating_add(size) <= keep_bytes {
                        kept_bytes += size;
                        kept.push((hash, data));
                    }
                }
                CheckedBlob::Missing => absent.missing.push(hash),
                CheckedBlob::Unreadable(reason) => absent.unreadable.push((hash, reason)),
            }
        }
        absent.sort();
        if !misread.is_empty() {
            self.state.add_blobs(self.run_id, misread).await?;
            failpoint!("blob.misread");
        }
        Ok(SharedBlobs {
            kept: KeptBlobs {
                cache: BlobCache::from_entries(kept),
                memory,
            },
            absent,
        })
    }

    pub(super) async fn sync_blobs(&self) -> Result<(), RunError> {
        self.commit_blobs(&[]).await
    }

    pub(super) async fn commit_blobs(&self, hashes: &[BlobHash]) -> Result<(), RunError> {
        self.retry(|| self.target.commit_blobs(hashes)).await
    }

    pub(super) async fn blob_slot(&self) -> Result<SemaphorePermit<'_>, RunError> {
        self.blob_permits
            .slots
            .acquire()
            .await
            .map_err(|_| RunError::Interrupted)
    }

    async fn blob_memory(&self, size: u64) -> Result<OwnedSemaphorePermit, RunError> {
        self.blob_permits
            .memory
            .clone()
            .acquire_many_owned(self.blob_permits.units(size))
            .await
            .map_err(|_| RunError::Interrupted)
    }

    pub(super) async fn load_shared_batch(
        &self,
        account_id: u32,
        batch: &mut RecordBatch,
    ) -> Result<KeptBlobs, RunError> {
        let mut blobs = Vec::new();
        batch.collect_blobs(&mut blobs);
        let SharedBlobs { mut kept, absent } =
            self.load_shared_blobs(blobs, SharedRead::Keep).await?;
        if !absent.is_empty() {
            self.drop_absent_blob_objects(account_id, batch, &absent)
                .await?;
        }
        let damaged = self.settle_damaged(account_id, batch).await?;
        kept.cache = kept.cache.with_damaged(damaged);
        if let RecordBatch::SieveScript(scripts) = &*batch {
            self.retry(|| self.target.adopt_scripts(account_id, scripts, &kept.cache))
                .await?;
        }
        Ok(kept)
    }

    pub(super) async fn restore_script_blobs(&self) -> Result<(), RunError> {
        if self.options.blob_mode != BlobMode::Shared {
            return Ok(());
        }
        let accounts = self.state.accounts().await?;
        let mut restores = pin!(
            stream::iter(accounts)
                .filter(|account| ready(account.phase == AccountPhase::Done))
                .map(|account| self.restore_account_scripts(account.account_id))
                .buffer_unordered(self.options.tuning.blob_concurrency.max(1))
        );
        let mut restored = 0u64;
        let mut unread = 0u64;
        while let Some(scripts) = restores.next().await {
            let scripts = scripts?;
            restored += scripts.restored;
            unread += scripts.unread;
        }
        self.sync_blobs().await?;
        if restored > 0 {
            self.report(
                None,
                vec![Issue::new(
                    Severity::Info,
                    IssueKind::Changed,
                    Subject::None,
                    format!(
                        "{restored} Sieve scripts that were missing, incomplete or misread in the shared blob store were written again"
                    ),
                )],
            )
            .await?;
        }
        if unread > 0 {
            self.stop_or_warn(format!(
                "{unread} Sieve scripts could not be read from the shared blob store; list them with stalwart-migrate report --severity error"
            ))?;
        }
        Ok(())
    }

    fn stop_or_warn(&self, message: String) -> Result<(), RunError> {
        if self.options.errors == ErrorPolicy::Allow {
            tracing::warn!("{message}");
            Ok(())
        } else {
            Err(model::Error::fatal(message).into())
        }
    }

    async fn restore_account_scripts(&self, account_id: u32) -> Result<RestoredScripts, RunError> {
        let mut result = RestoredScripts::default();
        let mut after = None;
        loop {
            self.check_shutdown()?;
            let mut page = self
                .retry(|| {
                    self.source.scan(
                        account_id,
                        Collection::SieveScript,
                        after,
                        self.options.tuning.batch_ops,
                    )
                })
                .await?;
            let mut blobs = Vec::new();
            page.batch.collect_blobs(&mut blobs);
            let SharedBlobs { kept, absent } =
                self.load_shared_blobs(blobs, SharedRead::Keep).await?;
            let scripts = page.batch.len();
            if !absent.is_empty() {
                self.drop_absent_blob_objects(account_id, &mut page.batch, &absent)
                    .await?;
            }
            self.settle_damaged(account_id, &mut page.batch).await?;
            result.unread += (scripts - page.batch.len()) as u64;
            if let RecordBatch::SieveScript(scripts) = &page.batch
                && !scripts.is_empty()
            {
                let _slot = self.blob_slot().await?;
                result.restored += self
                    .retry(|| {
                        self.target
                            .restore_script_blobs(account_id, scripts, &kept.cache)
                    })
                    .await?;
            }
            if page.last_scanned.is_none() {
                return Ok(result);
            }
            after = page.last_scanned;
        }
    }

    pub(super) async fn rewrite_misread_blobs(&self) -> Result<(), RunError> {
        if self.options.blob_mode != BlobMode::Shared
            || self.source.blob_markers() == BlobMarkers::Complete
        {
            return Ok(());
        }
        let mut rewritten = 0u64;
        let mut left = Vec::new();
        let mut after = None;
        loop {
            let hashes = self.state.blobs(after, REWRITE_PAGE).await?;
            let Some(last) = hashes.last().copied() else {
                break;
            };
            after = Some(last);
            let mut rewrites = pin!(
                stream::iter(hashes)
                    .map(|hash| async move {
                        self.rewrite_misread_blob(&hash)
                            .await
                            .map(|rewrite| (hash, rewrite))
                    })
                    .buffer_unordered(SHARED_BLOB_READS)
            );
            while let Some(result) = rewrites.next().await {
                match result? {
                    (_, Rewrite::NotNeeded) => (),
                    (_, Rewrite::Written) => rewritten += 1,
                    (hash, Rewrite::Left(reason)) => left.push(Issue::new(
                        Severity::Error,
                        IssueKind::Failed,
                        Subject::Blob(hash),
                        reason,
                    )),
                }
            }
        }
        if rewritten > 0 {
            self.report(
                None,
                vec![Issue::new(
                    Severity::Info,
                    IssueKind::Changed,
                    Subject::None,
                    format!(
                        "{rewritten} blobs of the shared blob store were rewritten with the marker that v1 needs to read them"
                    ),
                )],
            )
            .await?;
        }
        if left.is_empty() {
            return Ok(());
        }
        let count = left.len();
        self.report(None, left).await?;
        self.stop_or_warn(format!(
            "{count} blobs of the shared blob store could not be given the marker that v1 needs to read them and were left as they are; list them with stalwart-migrate report --severity error"
        ))
    }

    async fn rewrite_misread_blob(&self, hash: &BlobHash) -> Result<Rewrite, RunError> {
        self.check_shutdown()?;
        let reason = match self.read_blob_checked(hash).await? {
            CheckedBlob::Readable(_) => return Ok(Rewrite::NotNeeded),
            CheckedBlob::Misread(data) => {
                return match self
                    .retry(|| self.target.replace_blob(hash, data.clone()))
                    .await
                {
                    Ok(()) => Ok(Rewrite::Written),
                    Err(RunError::Data(err)) if err.is_too_large() => {
                        Ok(Rewrite::Left(err.message().into()))
                    }
                    Err(err) => Err(err),
                };
            }
            CheckedBlob::Damaged(_) => CONTENT_MISMATCH.into(),
            CheckedBlob::Missing => "it is missing".into(),
            CheckedBlob::Unreadable(reason) => format!("it cannot be decoded ({reason})"),
        };
        Ok(if self.retry(|| self.target.blob_is_linked(hash)).await? {
            Rewrite::Left(format!("migrated objects need blob {hash}, but {reason}").into())
        } else {
            Rewrite::NotNeeded
        })
    }

    pub(super) async fn copy_missing_blobs(
        &self,
        blobs: Vec<(BlobHash, u64)>,
    ) -> Result<AbsentBlobs, RunError> {
        self.copy_blobs_keeping(blobs, 0)
            .await
            .map(|(absent, _, _)| absent)
    }

    async fn copy_blobs_keeping(
        &self,
        mut blobs: Vec<(BlobHash, u64)>,
        keep_bytes: u64,
    ) -> Result<
        (
            AbsentBlobs,
            Vec<(BlobHash, Bytes)>,
            Option<OwnedSemaphorePermit>,
        ),
        RunError,
    > {
        if blobs.is_empty() {
            return Ok((AbsentBlobs::default(), Vec::new(), None));
        }
        let mut tasks = JoinSet::new();
        let mut collected = Collected {
            keep_bytes,
            copied: Vec::new(),
            absent: AbsentBlobs::default(),
            kept: Vec::new(),
            kept_bytes: 0,
            held: None,
            failure: None,
            followers: 0,
            abandoned: Vec::new(),
        };
        loop {
            blobs.sort_unstable_by_key(|(hash, _)| *hash);
            blobs.dedup_by_key(|(hash, _)| *hash);
            self.copy_round(&mut blobs, &mut tasks, &mut collected)
                .await?;
            self.drain(&mut tasks, &mut collected).await;
            if collected.failure.is_some() || collected.abandoned.is_empty() {
                break;
            }
            blobs = mem::take(&mut collected.abandoned);
        }
        let Collected {
            copied,
            mut absent,
            kept,
            held,
            failure,
            ..
        } = collected;
        match failure {
            Some(failure) => Err(failure),
            None => {
                self.commit_blobs(&copied).await?;
                absent.sort();
                Ok((absent, kept, held))
            }
        }
    }

    async fn copy_round(
        &self,
        blobs: &mut Vec<(BlobHash, u64)>,
        tasks: &mut CopyTasks,
        collected: &mut Collected,
    ) -> Result<(), RunError> {
        let mut hashes = Vec::with_capacity(blobs.len());
        let mut leads = Vec::with_capacity(blobs.len());
        for (hash, size) in blobs.drain(..) {
            match self.blob_permits.flights.claim(hash) {
                Claim::Lead(lead) => {
                    hashes.push(hash);
                    leads.push((size, lead));
                }
                Claim::Follow(receiver) => {
                    collected.followers += 1;
                    tasks.spawn(async move {
                        Ok(BlobCopy::Followed {
                            hash,
                            size,
                            flight: follow(receiver).await,
                        })
                    });
                }
            }
        }
        if leads.is_empty() {
            return Ok(());
        }
        let exists = self.retry(|| self.target.blobs_exist(&hashes)).await?;
        if exists.len() != hashes.len() {
            return Err(model::Error::account(format!(
                "target answered {} blob existence checks for {} hashes",
                exists.len(),
                hashes.len()
            ))
            .into());
        }
        for ((size, lead), exists) in leads.into_iter().zip(exists) {
            if exists {
                lead.finish(Flight::Present);
                continue;
            }
            self.check_shutdown()?;
            let memory = self.acquire_memory(size, tasks, collected).await?;
            if collected.failure.is_some() {
                break;
            }
            let slot = loop {
                let acquire = self.blob_permits.slots.clone().acquire_owned();
                tokio::select! {
                    slot = acquire => break slot.map_err(|_| RunError::Interrupted)?,
                    Some(joined) = tasks.join_next(), if !tasks.is_empty() => {
                        self.collect(collected, tasks, joined);
                    }
                }
            };
            if collected.failure.is_some() {
                break;
            }
            let hash = lead.hash;
            let source = self.source.clone();
            let target = self.target.clone();
            let policy = self.policy();
            let direction = self.options.direction;
            let mut slot = HeldSlot {
                slots: self.blob_permits.slots.clone(),
                permit: Some(slot),
            };
            tasks.spawn(async move {
                let copied = copy_blob(source, target, policy, direction, hash, &mut slot).await;
                drop(slot);
                match copied? {
                    CopiedBlob::Unreadable(reason) => Ok(BlobCopy::Unreadable { hash, reason }),
                    CopiedBlob::Stored { data, state } => {
                        if state != CopyState::Damaged {
                            lead.finish(Flight::Present);
                        }
                        Ok(BlobCopy::Copied {
                            hash,
                            data,
                            state,
                            memory,
                        })
                    }
                    CopiedBlob::Missing => {
                        lead.finish(Flight::Missing);
                        Ok(BlobCopy::Missing { hash })
                    }
                }
            });
        }
        Ok(())
    }

    async fn acquire_memory(
        &self,
        size: u64,
        tasks: &mut CopyTasks,
        collected: &mut Collected,
    ) -> Result<OwnedSemaphorePermit, RunError> {
        let units = self.blob_permits.units(size);
        loop {
            if let Ok(memory) = self
                .blob_permits
                .memory
                .clone()
                .try_acquire_many_owned(units)
            {
                return Ok(memory);
            }
            if collected.held.is_some() {
                collected.evict();
                continue;
            }
            let acquire = self.blob_permits.memory.clone().acquire_many_owned(units);
            tokio::select! {
                memory = acquire => return memory.map_err(|_| RunError::Interrupted),
                Some(joined) = tasks.join_next(), if !tasks.is_empty() => {
                    self.collect(collected, tasks, joined);
                }
            }
        }
    }

    async fn drain(&self, tasks: &mut CopyTasks, collected: &mut Collected) {
        loop {
            let joined = if collected.held.is_some() && tasks.len() == collected.followers {
                match timeout(FOLLOW_GRACE, tasks.join_next()).await {
                    Ok(joined) => joined,
                    Err(_) => {
                        collected.evict();
                        continue;
                    }
                }
            } else {
                tasks.join_next().await
            };
            let Some(joined) = joined else {
                return;
            };
            self.collect(collected, tasks, joined);
        }
    }

    fn collect(
        &self,
        collected: &mut Collected,
        tasks: &mut CopyTasks,
        joined: Result<model::Result<BlobCopy>, JoinError>,
    ) {
        match joined {
            Ok(Ok(BlobCopy::Copied {
                hash,
                data,
                state,
                mut memory,
            })) => {
                match state {
                    CopyState::Copied => collected.copied.push(hash),
                    CopyState::Replaced => {
                        incr(&self.stats.blobs_replaced);
                        collected.copied.push(hash);
                    }
                    CopyState::Damaged => self.damaged.insert(hash),
                }
                let size = data.len() as u64;
                incr(&self.stats.blobs_copied);
                add(&self.stats.blob_bytes, size);
                if collected.kept_bytes.saturating_add(size) > collected.keep_bytes {
                    drop(data);
                    return;
                }
                let needed = self.blob_permits.units(size) as usize;
                if let Some(extra) = needed
                    .checked_sub(memory.num_permits())
                    .filter(|extra| *extra > 0)
                {
                    let Ok(extra) = u32::try_from(extra).map_err(|_| ()).and_then(|extra| {
                        self.blob_permits
                            .memory
                            .clone()
                            .try_acquire_many_owned(extra)
                            .map_err(|_| ())
                    }) else {
                        drop(data);
                        return;
                    };
                    memory.merge(extra);
                }
                collected.kept_bytes += size;
                collected.kept.push((hash, data));
                match &mut collected.held {
                    Some(held) => held.merge(memory),
                    None => collected.held = Some(memory),
                }
            }
            Ok(Ok(BlobCopy::Missing { hash })) => collected.absent.missing.push(hash),
            Ok(Ok(BlobCopy::Unreadable { hash, reason })) => {
                collected.absent.unreadable.push((hash, reason));
            }
            Ok(Ok(BlobCopy::Followed { hash, size, flight })) => {
                collected.followers = collected.followers.saturating_sub(1);
                match flight {
                    Flight::Present => {}
                    Flight::Missing => collected.absent.missing.push(hash),
                    Flight::Running => collected.abandoned.push((hash, size)),
                }
            }
            Ok(Err(err)) => {
                if collected.failure.is_none() {
                    tasks.abort_all();
                    collected.failure = Some(RunError::Data(err));
                }
            }
            Err(err) if err.is_cancelled() => {}
            Err(err) => {
                if collected.failure.is_none() {
                    tasks.abort_all();
                    collected.failure = Some(RunError::Panic(err.to_string().into_boxed_str()));
                }
            }
        }
    }

    async fn drop_absent_blob_objects(
        &self,
        account_id: u32,
        batch: &mut RecordBatch,
        absent: &AbsentBlobs,
    ) -> Result<(), RunError> {
        let mut refs = Vec::new();
        batch.collect_blob_refs(&mut refs);
        let mut dropped: Vec<(u32, BlobHash, String)> = refs
            .into_iter()
            .filter_map(|(hash, document_id)| {
                absent.reason(&hash).map(|why| (document_id, hash, why))
            })
            .collect();
        dropped.sort_unstable();
        dropped.dedup_by_key(|(document_id, ..)| *document_id);
        let ids: Vec<u32> = dropped
            .iter()
            .map(|(document_id, ..)| *document_id)
            .collect();
        let collection = batch.collection();
        let page = self
            .retry(|| self.source.read(account_id, collection, &ids))
            .await?;
        let mut still_present = Vec::new();
        page.batch.collect_ids(&mut still_present);
        still_present.sort_unstable();
        let issues = dropped
            .into_iter()
            .filter(|(document_id, ..)| still_present.binary_search(document_id).is_ok())
            .map(|(document_id, hash, why)| {
                Issue::new(
                    Severity::Error,
                    IssueKind::Skipped,
                    Subject::Document {
                        collection,
                        document_id,
                    },
                    format!(
                        "blob {hash} of this object {why}; the object was not copied, and the target has it only as an earlier run left it, if one copied it"
                    ),
                )
                .explaining(Explanation::DamagedBlob(hash))
            })
            .collect();
        batch.retain_ids(|document_id| ids.binary_search(&document_id).is_err());
        add(&self.stats.objects_skipped, ids.len() as u64);
        self.report(Some(account_id), issues).await
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CopyState {
    Copied,
    Replaced,
    Damaged,
}

pub(super) enum CopiedBlob {
    Stored { data: Bytes, state: CopyState },
    Missing,
    Unreadable(Box<str>),
}

pub(super) async fn copy_blob<S: Source, T: Target>(
    source: Arc<S>,
    target: Arc<T>,
    policy: RetryPolicy,
    direction: RunDirection,
    hash: BlobHash,
    slot: &mut HeldSlot,
) -> model::Result<CopiedBlob> {
    let mut stored = retry(policy, || target.look_up_blob(&hash)).await?;
    let again = match stored {
        StoredObject::Different => {
            slot.pause(policy.base_delay).await?;
            true
        }
        StoredObject::Missing => direction == RunDirection::Rollback,
        StoredObject::Complete(_) => false,
    };
    if again {
        stored = retry(policy, || target.look_up_blob(&hash)).await?;
    }
    let (data, seen) = match stored {
        StoredObject::Complete(data) => (data, Seen::Complete),
        stored => {
            let seen = match stored {
                StoredObject::Missing => Seen::Missing,
                _ => Seen::Different,
            };
            match read_checked(
                &*source,
                &*target,
                policy,
                BlobMode::Copy,
                &hash,
                Some(slot),
            )
            .await?
            {
                CheckedBlob::Readable(data) | CheckedBlob::Misread(data) => (data, seen),
                CheckedBlob::Missing if hash.matches(&[]) => (Bytes::new(), seen),
                CheckedBlob::Missing => return Ok(CopiedBlob::Missing),
                CheckedBlob::Unreadable(reason) => return Ok(CopiedBlob::Unreadable(reason)),
                CheckedBlob::Damaged(_) if direction == RunDirection::Rollback => {
                    return Ok(CopiedBlob::Unreadable(CONTENT_MISMATCH.into()));
                }
                CheckedBlob::Damaged(data) => {
                    retry(policy, || target.put_damaged_blob(&hash, data.clone())).await?;
                    return Ok(CopiedBlob::Stored {
                        data,
                        state: CopyState::Damaged,
                    });
                }
            }
        }
    };
    let write = retry(policy, || target.put_blob(&hash, data.clone(), seen)).await?;
    failpoint!("blob.copied");
    Ok(CopiedBlob::Stored {
        data,
        state: match write {
            BlobWrite::Replaced => {
                tracing::info!(%hash, "replaced a blob that the target could not read");
                CopyState::Replaced
            }
            BlobWrite::Created | BlobWrite::AlreadyStored => CopyState::Copied,
        },
    })
}

pub(super) struct HeldSlot {
    slots: Arc<Semaphore>,
    permit: Option<OwnedSemaphorePermit>,
}

impl HeldSlot {
    pub(super) async fn pause(&mut self, delay: Duration) -> model::Result<()> {
        self.permit = None;
        sleep(delay).await;
        let permit = self
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| model::Error::fatal("the blob slots were closed"))?;
        self.permit = Some(permit);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A copy that waits gives its slot to others and takes one again before it goes on
    #[tokio::test]
    async fn paused_copies_give_up_their_slot() {
        let slots = Arc::new(Semaphore::new(1));
        let permit = slots.clone().acquire_owned().await.expect("slot");
        let mut slot = HeldSlot {
            slots: slots.clone(),
            permit: Some(permit),
        };
        let waiting = async {
            let other = slots.acquire().await.expect("free slot");
            assert_eq!(slots.available_permits(), 0);
            drop(other);
        };
        let (paused, ()) = tokio::join!(slot.pause(Duration::from_millis(50)), waiting);
        paused.expect("pause");
        assert_eq!(slots.available_permits(), 0);
        drop(slot);
        assert_eq!(slots.available_permits(), 1);
    }

    #[test]
    fn permits_scale_with_size_and_are_capped() {
        let permits = BlobPermits::new(2);
        assert_eq!(permits.units(0), 1);
        assert_eq!(permits.units(1), 1);
        assert_eq!(permits.units(4096), 4);
        assert_eq!(permits.units(u64::MAX), permits.memory_units);
        assert_eq!(
            u64::from(permits.memory_units),
            2 * BLOB_MEMORY_PER_SLOT / PERMIT_UNIT
        );
        let wide = BlobPermits::new(64);
        assert_eq!(
            u64::from(wide.memory_units),
            MAX_BLOB_MEMORY_SLOTS as u64 * BLOB_MEMORY_PER_SLOT / PERMIT_UNIT
        );
    }

    // Reservations share the memory budget and the slots, and a blob above the budget waits for all of it
    #[tokio::test]
    async fn reservations_stay_within_the_budget() {
        let permits = BlobPermits::new(2);
        let budget = u64::from(permits.memory_units) * PERMIT_UNIT;
        let wait = Duration::from_millis(20);
        let first = permits.reserve(budget / 2 + 1).await.expect("first");
        assert!(timeout(wait, permits.reserve(budget / 2)).await.is_err());
        let small = permits.reserve(1).await.expect("small");
        assert!(timeout(wait, permits.reserve(1)).await.is_err());
        drop((first, small));
        let whole = permits.reserve(u64::MAX).await.expect("whole");
        assert!(timeout(wait, permits.reserve(1)).await.is_err());
        drop(whole);
        assert!(timeout(wait, permits.reserve(budget)).await.is_ok());
    }
}
