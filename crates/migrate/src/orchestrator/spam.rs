/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::fmt::Write;

use crate::failpoint::failpoint;
use model::{
    Category, GlobalBatch, GlobalCategory, Issue, IssueKind, RegistryKey, Severity, Source,
    SpamModelChange, SpamModelDigest, SpamModelKind, SpamModelRecord, Subject, Target,
};
use state::{ContentHash, MetaKey, StateStore};
use tokio::time::sleep;

use super::{ErrorPolicy, RegistryConverter, context::Context, error::RunError};

const SPAM_MODEL_ID: u64 = 0;
const SPAM_MODEL_READS: u32 = 4;
const ALL_KINDS: u8 = (1 << SpamModelKind::ALL.len()) - 1;
const INTERRUPTED_WRITE: &str = "an interrupted final run was writing the spam model into the shared blob store, and the stored model is now neither the model it read nor the model it wrote; it was left untouched. Delete the spamClassifier and spamTrainer keys from the blob store so that the server trains a new model, then repeat the command";

fn object_of(issue: &Issue) -> Option<&str> {
    match &issue.subject {
        Subject::Registry(key) => Some(&key.object),
        _ => None,
    }
}

#[derive(Debug, Clone)]
enum ModelRead {
    Found(SpamModelRecord),
    Undecodable(Box<str>),
    Absent,
    Unclear,
}

#[derive(Default)]
struct ModelReads {
    found: Option<(ContentHash, SpamModelRecord)>,
    agreeing: u32,
    conflicting: bool,
    absent: u32,
    undecodable: u32,
    reason: Option<Box<str>>,
}

impl ModelReads {
    fn add(&mut self, read: ModelRead) {
        match read {
            ModelRead::Found(record) => {
                let mut digest = SpamModelDigest::default();
                digest.record(&record);
                let digest = ContentHash(digest.finish());
                match &self.found {
                    None => {
                        self.found = Some((digest, record));
                        self.agreeing = 1;
                    }
                    Some((first, _)) if *first == digest => self.agreeing += 1,
                    Some(_) => self.conflicting = true,
                }
            }
            ModelRead::Absent => self.absent += 1,
            ModelRead::Undecodable(reason) => {
                self.undecodable += 1;
                self.reason.get_or_insert(reason);
            }
            ModelRead::Unclear => {}
        }
    }

    fn agreed(&self) -> bool {
        self.agreeing >= 2 && !self.conflicting
    }

    fn settled(self) -> ModelRead {
        let agreed = self.agreed();
        let unanimous = |count: u32| count == SPAM_MODEL_READS;
        match (self.found, self.reason) {
            (Some((_, record)), _) if agreed => ModelRead::Found(record),
            (None, None) if unanimous(self.absent) => ModelRead::Absent,
            (None, Some(reason)) if unanimous(self.undecodable) => ModelRead::Undecodable(reason),
            _ => ModelRead::Unclear,
        }
    }
}

impl ModelRead {
    fn of(kind: SpamModelKind, records: &[SpamModelRecord], issues: &[Issue]) -> Self {
        if let Some(record) = records.iter().find(|record| record.kind() == kind) {
            return ModelRead::Found(record.clone());
        }
        match issues.iter().find(|issue| {
            issue.kind == IssueKind::Skipped && object_of(issue) == Some(kind.as_str())
        }) {
            Some(issue) => ModelRead::Undecodable(issue.message.clone()),
            None => ModelRead::Absent,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum SpamDeletion {
    Absent,
    Undecodable,
}

impl SpamDeletion {
    fn note(self, kind: SpamModelKind, store: &str) -> Issue {
        let key = kind.as_str();
        let reason = match self {
            SpamDeletion::Absent => "all reads of the source found no such model",
            SpamDeletion::Undecodable => {
                "the source model cannot be read and --allow-errors was given"
            }
        };
        Issue::new(
            Severity::Info,
            IssueKind::Changed,
            Subject::Registry(RegistryKey::new(key, SPAM_MODEL_ID)),
            format!(
                "the spam model key {key} was deleted from {store}, if it existed, because {reason}"
            ),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingWrite {
    written: ContentHash,
    read: ContentHash,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SharedSpamModel {
    written: u8,
    pending: [Option<PendingWrite>; SpamModelKind::ALL.len()],
}

impl SharedSpamModel {
    fn encode(&self) -> String {
        let mut out = format!("written {}", self.written);
        for (position, pending) in self.pending.iter().enumerate() {
            if let Some(pending) = pending {
                let _ = write!(
                    out,
                    " writing {position} {} {}",
                    hex(pending.written.as_bytes()),
                    hex(pending.read.as_bytes())
                );
            }
        }
        out
    }

    fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split(' ');
        let written = match (parts.next()?, parts.next()) {
            ("written", Some(written)) => written.parse().ok()?,
            _ => return None,
        };
        let mut record = SharedSpamModel {
            written,
            ..Default::default()
        };
        while let Some(part) = parts.next() {
            if part != "writing" {
                return None;
            }
            let position: usize = parts.next()?.parse().ok()?;
            let slot = record.pending.get_mut(position)?;
            if slot.is_some() {
                return None;
            }
            *slot = Some(PendingWrite {
                written: unhex(parts.next()?)?,
                read: unhex(parts.next()?)?,
            });
        }
        Some(record)
    }

    fn pending_kinds(&self) -> u8 {
        self.pending
            .iter()
            .enumerate()
            .filter(|(_, pending)| pending.is_some())
            .fold(0, |mask, (position, _)| mask | 1 << position)
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn unhex(text: &str) -> Option<ContentHash> {
    let bytes: Option<Vec<u8>> = text
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect();
    ContentHash::from_slice(&bytes?)
}

fn position(kind: SpamModelKind) -> Option<usize> {
    SpamModelKind::ALL.iter().position(|known| *known == kind)
}

fn kind_mask(kinds: impl Iterator<Item = SpamModelKind>) -> u8 {
    kinds.fold(0, |mask, kind| {
        mask | position(kind).map_or(0, |position| 1 << position)
    })
}

fn masked_kinds(mask: u8) -> impl Iterator<Item = SpamModelKind> {
    SpamModelKind::ALL
        .into_iter()
        .enumerate()
        .filter(move |(position, _)| mask & (1 << position) != 0)
        .map(|(_, kind)| kind)
}

fn settled_digest(models: &[(SpamModelKind, ModelRead)], mask: u8) -> ContentHash {
    let mut digest = SpamModelDigest::default();
    for kind in masked_kinds(mask) {
        match models.iter().find(|(known, _)| *known == kind) {
            Some((_, ModelRead::Found(record))) => digest.record(record),
            Some((_, ModelRead::Absent)) | None => digest.absent(kind),
            Some((_, ModelRead::Undecodable(_) | ModelRead::Unclear)) => digest.undecodable(kind),
        }
    }
    ContentHash(digest.finish())
}

fn digest<'x>(
    models: impl Iterator<Item = (SpamModelKind, Option<&'x SpamModelRecord>)>,
) -> ContentHash {
    let mut digest = SpamModelDigest::default();
    for (kind, record) in models {
        match record {
            Some(record) => digest.record(record),
            None => digest.absent(kind),
        }
    }
    ContentHash(digest.finish())
}

impl<S: Source, T: Target, St: StateStore, C: RegistryConverter> Context<S, T, St, C> {
    pub(super) async fn write_final_spam_model<R: Source>(
        &self,
        reader: &R,
    ) -> Result<u64, RunError> {
        if !self.options.categories.contains(Category::SpamModel) {
            return Ok(0);
        }
        let shared = self.options.spam_model_shared();
        let mut recorded = SharedSpamModel::default();
        if shared && let Some(value) = self.state.meta(MetaKey::SharedSpamModel).await? {
            match SharedSpamModel::parse(&value) {
                Some(parsed) => recorded = parsed,
                None => {
                    return self
                        .refuse_spam_write(
                            "the state records the spam model write in a format this version does not read, so it is not known which keys an earlier final run wrote; the stored model was left untouched. Delete the spamClassifier and spamTrainer keys from the blob store so that the server trains a new model, then repeat the command with a new --state",
                        )
                        .await;
                }
            }
        }
        let pending_kinds = recorded.pending_kinds();
        let mut source_models = None;
        if pending_kinds != 0 {
            self.retry(|| reader.catch_up()).await?;
            let stored = self.settled_models(reader).await?;
            self.retry(|| self.source.catch_up()).await?;
            let models = self.settled_models(&*self.source).await?;
            let mut written = 0u8;
            let mut removed = Vec::new();
            for (position, pending) in recorded.pending.iter().enumerate() {
                let Some(pending) = pending else {
                    continue;
                };
                let mask = 1 << position;
                if settled_digest(&stored, mask) == pending.written {
                    written |= mask;
                    continue;
                }
                if settled_digest(&models, mask) == pending.read {
                    continue;
                }
                match models
                    .iter()
                    .find(|(kind, _)| kind_mask([*kind].into_iter()) == mask)
                {
                    Some((kind, ModelRead::Absent)) => removed.push(*kind),
                    _ => return self.refuse_spam_write(INTERRUPTED_WRITE).await,
                }
            }
            recorded.written |= written;
            recorded.pending = Default::default();
            self.record_spam_model(recorded).await?;
            self.report(
                None,
                removed
                    .into_iter()
                    .map(|kind| {
                        let key = kind.as_str();
                        Issue::new(
                            Severity::Info,
                            IssueKind::Changed,
                            Subject::Registry(RegistryKey::new(key, SPAM_MODEL_ID)),
                            format!(
                                "the spam model key {key} was removed from the blob store after an interrupted final run; it is deleted from the target if it is still there, and the server trains a new model"
                            ),
                        )
                    })
                    .collect(),
            )
            .await?;
            if written == pending_kinds {
                self.spam_note(
                    "an interrupted final run had already written the spam model into the shared blob store; the model was kept",
                )
                .await?;
            } else if written != 0 {
                self.spam_note(
                    "an interrupted final run had already written part of the spam model into the shared blob store; that part was kept and the rest was written again",
                )
                .await?;
            }
            source_models = Some(models);
        }
        let open = !recorded.written;
        if open & ALL_KINDS == 0 {
            if pending_kinds == 0 {
                self.spam_note(
                    "an earlier final run already wrote the spam model into the shared blob store, so its keys no longer hold the source format; the model was kept",
                )
                .await?;
            }
            return Ok(0);
        }
        let mut models = match source_models {
            Some(models) => models,
            None => {
                self.retry(|| self.source.catch_up()).await?;
                self.settled_models(&*self.source).await?
            }
        };
        models.retain(|(kind, _)| open & kind_mask([*kind].into_iter()) != 0);
        let mut notes = Vec::new();
        let mut refused = 0u64;
        let mut changes = Vec::with_capacity(models.len());
        let mut deletions = Vec::new();
        for (kind, read) in &models {
            let subject = Subject::Registry(RegistryKey::new(kind.as_str(), SPAM_MODEL_ID));
            match read {
                ModelRead::Found(record) => changes.push(SpamModelChange::Write(record.clone())),
                ModelRead::Absent => {
                    changes.push(SpamModelChange::Delete(*kind));
                    deletions.push((*kind, SpamDeletion::Absent));
                }
                ModelRead::Undecodable(reason) if self.options.errors == ErrorPolicy::Allow => {
                    changes.push(SpamModelChange::Delete(*kind));
                    deletions.push((*kind, SpamDeletion::Undecodable));
                    notes.push(Issue::new(
                        Severity::Warning,
                        IssueKind::Skipped,
                        subject,
                        format!(
                            "the source spam model cannot be read ({reason}); this was accepted with --allow-errors, so the model is deleted from the target and the server trains a new one"
                        ),
                    ));
                }
                ModelRead::Unclear => {
                    refused += 1;
                    notes.push(Issue::new(
                        Severity::Error,
                        IssueKind::Skipped,
                        subject,
                        format!(
                            "the source spam model read differently on {SPAM_MODEL_READS} reads, so it is not known whether it exists; the stored model was left untouched. Check the blob store and repeat the command"
                        ),
                    ));
                }
                ModelRead::Undecodable(reason) => {
                    refused += 1;
                    notes.push(Issue::new(
                        Severity::Error,
                        IssueKind::Skipped,
                        subject,
                        format!(
                            "the source spam model cannot be read ({reason}); the stored model was left untouched, and the server cannot use it in this format. Restore the model and repeat the command, or repeat it with --allow-errors to delete the model so that the server trains a new one"
                        ),
                    ));
                }
            }
        }
        let kinds = kind_mask(changes.iter().map(SpamModelChange::kind));
        if shared && kinds != 0 {
            for change in &changes {
                let Some(position) = position(change.kind()) else {
                    continue;
                };
                let written = match change {
                    SpamModelChange::Write(record) => {
                        digest([(record.kind(), Some(record))].into_iter())
                    }
                    SpamModelChange::Delete(kind) => digest([(*kind, None)].into_iter()),
                };
                recorded.pending[position] = Some(PendingWrite {
                    written,
                    read: settled_digest(&models, 1 << position),
                });
            }
            self.record_spam_model(recorded).await?;
            failpoint!("spam.pending");
        }
        let outcome = self
            .retry(|| self.target.apply_final_spam_model(&changes))
            .await?;
        failpoint!("spam.final");
        let issues = outcome.issues;
        let skipped = |kind: SpamModelKind| {
            issues.iter().any(|issue| {
                issue.kind == IssueKind::Skipped && object_of(issue) == Some(kind.as_str())
            })
        };
        if self.options.errors == ErrorPolicy::Refuse {
            refused += changes
                .iter()
                .filter(|change| skipped(change.kind()))
                .count() as u64;
        }
        let store = if shared {
            "the shared blob store"
        } else {
            "the target"
        };
        notes.extend(
            deletions
                .iter()
                .filter(|(kind, _)| !skipped(*kind))
                .map(|(kind, deletion)| deletion.note(*kind, store)),
        );
        let expected: Vec<(SpamModelKind, Option<&SpamModelRecord>)> = changes
            .iter()
            .filter(|change| !skipped(change.kind()))
            .map(|change| match change {
                SpamModelChange::Write(record) => (record.kind(), Some(record)),
                SpamModelChange::Delete(kind) => (*kind, None),
            })
            .collect();

        self.retry(|| reader.catch_up()).await?;
        let mut mismatches = Vec::new();
        for reads in 1..=SPAM_MODEL_READS {
            let (written, reader_issues) = self.spam_model_of(reader).await?;
            mismatches.clear();
            for (kind, expected) in &expected {
                let message = match (ModelRead::of(*kind, &written, &reader_issues), expected) {
                    (ModelRead::Found(actual), Some(expected)) if expected.bit_eq(&actual) => {
                        continue;
                    }
                    (ModelRead::Absent, None) => continue,
                    (ModelRead::Undecodable(_) | ModelRead::Unclear, _) => {
                        "the spam model written by the final step cannot be read back from the target"
                    }
                    (ModelRead::Found(_), Some(_)) => {
                        "the spam model read back from the target differs from the source"
                    }
                    (ModelRead::Absent, Some(_)) => {
                        "the spam model written by the final step is missing"
                    }
                    (ModelRead::Found(_), None) => {
                        "the source has no spam model but the target still holds one"
                    }
                };
                mismatches.push(Issue::new(
                    Severity::Verify,
                    IssueKind::Mismatch,
                    Subject::Registry(RegistryKey::new(kind.as_str(), SPAM_MODEL_ID)),
                    message,
                ));
            }
            if mismatches.is_empty() || reads == SPAM_MODEL_READS {
                break;
            }
            sleep(self.policy().base_delay.saturating_mul(1 << reads)).await;
        }
        failpoint!("spam.read_back");
        let count = mismatches.len() as u64 + refused;
        if shared && kinds != 0 && mismatches.is_empty() {
            recorded.written |= kind_mask(expected.iter().map(|(kind, _)| *kind));
            recorded.pending = Default::default();
            self.record_spam_model(recorded).await?;
            failpoint!("spam.recorded");
        }
        self.report(None, issues).await?;
        self.report(None, notes).await?;
        self.report(None, mismatches).await?;
        Ok(count)
    }

    async fn record_spam_model(&self, record: SharedSpamModel) -> Result<(), RunError> {
        self.state
            .set_meta(MetaKey::SharedSpamModel, record.encode())
            .await?;
        Ok(())
    }

    async fn refuse_spam_write(&self, message: &str) -> Result<u64, RunError> {
        self.report(
            None,
            vec![Issue::new(
                Severity::Error,
                IssueKind::Skipped,
                Subject::None,
                message,
            )],
        )
        .await?;
        Ok(1)
    }

    async fn spam_note(&self, message: &str) -> Result<(), RunError> {
        self.report(
            None,
            vec![Issue::new(
                Severity::Info,
                IssueKind::Changed,
                Subject::None,
                message,
            )],
        )
        .await
    }

    async fn settled_models<X: Source>(
        &self,
        source: &X,
    ) -> Result<Vec<(SpamModelKind, ModelRead)>, RunError> {
        let mut tallies: Vec<(SpamModelKind, ModelReads)> = SpamModelKind::ALL
            .into_iter()
            .map(|kind| (kind, ModelReads::default()))
            .collect();
        for reads in 1..=SPAM_MODEL_READS {
            let (records, issues) = self.spam_model_of(source).await?;
            for (kind, tally) in &mut tallies {
                tally.add(ModelRead::of(*kind, &records, &issues));
            }
            if reads == SPAM_MODEL_READS || tallies.iter().all(|(_, tally)| tally.agreed()) {
                break;
            }
            sleep(self.policy().base_delay.saturating_mul(1 << reads)).await;
        }
        Ok(tallies
            .into_iter()
            .map(|(kind, tally)| (kind, tally.settled()))
            .collect())
    }

    async fn spam_model_of<X: Source>(
        &self,
        source: &X,
    ) -> Result<(Vec<SpamModelRecord>, Vec<Issue>), RunError> {
        let limit = self.options.tuning.batch_ops;
        let mut records = Vec::new();
        let mut issues = Vec::new();
        let mut cursor: Option<Vec<u8>> = None;
        loop {
            self.check_shutdown()?;
            let page = self
                .retry(|| source.global_page(GlobalCategory::SpamModel, cursor.as_deref(), limit))
                .await?;
            issues.extend(page.issues);
            if let GlobalBatch::SpamModel(batch) = page.batch {
                records.extend(batch);
            }
            match page.next {
                Some(next) if cursor.as_deref() != Some(next.as_slice()) => cursor = Some(next),
                Some(_) => {
                    return Err(
                        model::Error::fatal("source spam model pages did not advance").into(),
                    );
                }
                None => return Ok((records, issues)),
            }
        }
    }
}
