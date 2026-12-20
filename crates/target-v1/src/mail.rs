/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use crate::failpoint::failpoint;
use std::{borrow::Cow, time::Duration};

use common::{MAX_RECEIVED_AT, MessageUid, Server, storage::index::ObjectIndexBuilder};
use email::{
    identity::{EmailAddress, Identity},
    mailbox::Mailbox,
    message::{
        import::{EmailImport, ImportMessage},
        messagedata::{MessageData, PendingMessageData},
        metadata::ExtraHeaders,
    },
    sieve::{
        SieveScript,
        rules::{
            MANAGED_SCRIPT_ID, MANAGED_SCRIPT_NAME, ManagedScript,
            VacationResponse as ManagedVacation,
        },
    },
    submission::{Address, Delivered, DeliveryStatus, EmailSubmission, Envelope, UndoStatus},
};
use futures::{StreamExt, stream};
use mail_parser::MessageParser;
use model::{
    AclRecord, BlobCache, BlobWrite, EmailAddressRecord, EmailRecord, Explanation, IdentityRecord,
    Issue, IssueKind, MailboxRecord, Severity, SieveRecord, SmtpAddressRecord, Subject,
    SubmissionRecord, WriteMode, WriteOutcome, damaged_blob_message, store_blob,
};
use store::{
    ValueKey,
    write::{Archive, ArchiveBytes, SlotRange},
};
use tokio::time::sleep;
use types::{
    acl::{Acl, AclGrant},
    blob_hash::BlobHash,
    collection::Collection,
    keyword::{HASATTACHMENT, HASNOATTACHMENT, Keyword},
    special_use::SpecialUse,
};
use utils::map::{bitmap::Bitmap, vec_map::VecMap};

use crate::{
    blobs::SharedObjects,
    error::trc_error,
    objects::{delete_object, write_object},
    target::V1Target,
    target_impl::EmailRemoval,
    writer::{AccountContext, BLOB_CONCURRENCY},
};

const DAMAGED_BLOB_READS: u32 = 4;
const DAMAGED_BLOB_DELAY: Duration = Duration::from_millis(250);
const ACL_MASK: u64 = (1 << (Acl::ModifyRSVP as u64 + 1)) - 1;
const ATTACHMENT_BITS: u32 = (1 << HASATTACHMENT) | (1 << HASNOATTACHMENT);

pub(crate) fn acl_grants(acls: &[AclRecord]) -> Vec<AclGrant> {
    acls.iter()
        .map(|acl| AclGrant {
            account_id: acl.account_id,
            grants: Bitmap::from(acl.grants & ACL_MASK),
        })
        .collect()
}

pub(crate) fn issue(
    severity: Severity,
    kind: IssueKind,
    collection: model::Collection,
    document_id: u32,
    message: impl Into<Box<str>>,
) -> Issue {
    Issue::new(
        severity,
        kind,
        Subject::Document {
            collection,
            document_id,
        },
        message,
    )
}

const fn stored_parent(parent_id: Option<u32>) -> u32 {
    match parent_id {
        Some(id) => id + 1,
        None => 0,
    }
}

fn email_addresses(addresses: &Option<Vec<EmailAddressRecord>>) -> Option<Vec<EmailAddress>> {
    addresses.as_ref().map(|list| {
        list.iter()
            .map(|address| EmailAddress {
                name: address.name.clone(),
                email: address.email.clone(),
            })
            .collect()
    })
}

fn smtp_address(address: &SmtpAddressRecord) -> Address {
    Address {
        email: address.email.clone(),
        parameters: address.parameters.as_ref().map(|parameters| {
            let mut map = VecMap::with_capacity(parameters.len());
            for (name, value) in parameters {
                map.append(name.clone(), value.clone());
            }
            map
        }),
    }
}

impl V1Target {
    pub(crate) async fn write_mailboxes(
        &self,
        context: &AccountContext,
        account_id: u32,
        records: &[MailboxRecord],
        mode: WriteMode,
        outcome: &mut WriteOutcome,
    ) -> model::Result<()> {
        let mut batch = self.import_batch(account_id);
        for record in records {
            let mut mailbox = Mailbox {
                name: record.name.clone(),
                parent_id: stored_parent(record.parent_id),
                sort_order: record.sort_order,
                uid_validity: record.uid_validity,
                subscribers: record.subscribers.clone(),
                acls: acl_grants(&record.acls),
                flags: 0,
            };
            if let Some(role) = record.role.as_deref() {
                match SpecialUse::parse(role) {
                    Some(role) => mailbox.set_role(role),
                    None => outcome.issues.push(
                        issue(
                            Severity::Warning,
                            IssueKind::Dropped,
                            model::Collection::Mailbox,
                            record.document_id,
                            format!("mailbox role {role} has no v1 equivalent"),
                        )
                        .explaining(Explanation::MailboxRole),
                    ),
                }
            }
            let current = self
                .existing(account_id, Collection::Mailbox, record.document_id, mode)
                .await?;
            write_object(
                &mut batch.batch,
                Collection::Mailbox,
                record.document_id,
                current.as_ref(),
                mailbox,
                context.changed_by,
            )
            .map_err(trc_error)?;
            batch.record_done(256);
        }
        batch.commit(&self.store).await
    }

    pub(crate) async fn existing(
        &self,
        account_id: u32,
        collection: Collection,
        document_id: u32,
        mode: WriteMode,
    ) -> model::Result<Option<Archive<ArchiveBytes>>> {
        if mode == WriteMode::Create {
            Ok(None)
        } else {
            self.current_archive(account_id, collection, document_id)
                .await
        }
    }

    pub(crate) async fn write_identities(
        &self,
        context: &AccountContext,
        account_id: u32,
        records: &[IdentityRecord],
        mode: WriteMode,
    ) -> model::Result<()> {
        let mut batch = self.import_batch(account_id);
        for record in records {
            let identity = Identity {
                name: record.name.clone(),
                email: record.email.clone(),
                reply_to: email_addresses(&record.reply_to),
                bcc: email_addresses(&record.bcc),
                text_signature: record.text_signature.clone(),
                html_signature: record.html_signature.clone(),
            };
            let current = self
                .existing(account_id, Collection::Identity, record.document_id, mode)
                .await?;
            write_object(
                &mut batch.batch,
                Collection::Identity,
                record.document_id,
                current.as_ref(),
                identity,
                context.changed_by,
            )
            .map_err(trc_error)?;
            batch.record_done(256);
        }
        batch.commit(&self.store).await
    }

    pub(crate) async fn write_submissions(
        &self,
        context: &AccountContext,
        account_id: u32,
        records: &[SubmissionRecord],
        mode: WriteMode,
    ) -> model::Result<()> {
        let mut batch = self.import_batch(account_id);
        for record in records {
            let mut delivery_status = VecMap::with_capacity(record.delivery_status.len());
            for (recipient, status) in &record.delivery_status {
                delivery_status.append(
                    recipient.clone(),
                    DeliveryStatus {
                        smtp_reply: status.smtp_reply.clone(),
                        delivered: match status.delivered {
                            model::Delivered::Queued => Delivered::Queued,
                            model::Delivered::Yes => Delivered::Yes,
                            model::Delivered::No => Delivered::No,
                            model::Delivered::Unknown => Delivered::Unknown,
                        },
                        displayed: status.displayed,
                    },
                );
            }
            let submission = EmailSubmission {
                email_id: record.email_id,
                thread_id: record.thread_id,
                identity_id: record.identity_id,
                send_at: record.send_at,
                queue_id: record.queue_id,
                undo_status: match record.undo_status {
                    model::UndoStatus::Pending => UndoStatus::Pending,
                    model::UndoStatus::Final => UndoStatus::Final,
                    model::UndoStatus::Canceled => UndoStatus::Canceled,
                },
                envelope: Envelope {
                    mail_from: smtp_address(&record.envelope.mail_from),
                    rcpt_to: record.envelope.rcpt_to.iter().map(smtp_address).collect(),
                },
                delivery_status,
            };
            let current = self
                .existing(
                    account_id,
                    Collection::EmailSubmission,
                    record.document_id,
                    mode,
                )
                .await?;
            write_object(
                &mut batch.batch,
                Collection::EmailSubmission,
                record.document_id,
                current.as_ref(),
                submission,
                context.changed_by,
            )
            .map_err(trc_error)?;
            batch.record_done(256);
        }
        batch.commit(&self.store).await
    }

    pub(crate) async fn adopt_scripts(
        &self,
        account_id: u32,
        records: &[SieveRecord],
        blobs: &BlobCache,
    ) -> model::Result<()> {
        let server = self.server()?;
        for record in records {
            let Ok(Some(script)) = script_body(server, account_id, record, blobs).await? else {
                continue;
            };
            let hash = BlobHash::generate(&script);
            if self.store.blob_exists(&hash).await.map_err(trc_error)? {
                continue;
            }
            self.create_blob(&model::BlobHash(hash.0), &script).await?;
            failpoint!("sieve.shared_blob");
        }
        Ok(())
    }

    pub(crate) async fn restore_script_blobs(
        &self,
        account_id: u32,
        records: &[SieveRecord],
        blobs: &BlobCache,
    ) -> model::Result<u64> {
        let server = self.server()?;
        let mut restored = 0;
        for record in records {
            let Ok(Some(script)) = script_body(server, account_id, record, blobs).await? else {
                continue;
            };
            let hash = BlobHash::generate(&script);
            if store_blob(
                &SharedObjects(server),
                &model::BlobHash(hash.0),
                &script,
                model::Seen::Unknown,
            )
            .await?
                != BlobWrite::AlreadyStored
            {
                restored += 1;
            }
        }
        Ok(restored)
    }

    pub(crate) async fn write_sieve_scripts(
        &self,
        context: &AccountContext,
        account_id: u32,
        records: &[SieveRecord],
        mode: WriteMode,
        blobs: &BlobCache,
        outcome: &mut WriteOutcome,
    ) -> model::Result<()> {
        let server = self.server()?;
        for record in records {
            let name = if is_managed(record) {
                MANAGED_SCRIPT_NAME
            } else {
                record.name.as_str()
            };
            let raw = match script_body(server, account_id, record, blobs).await? {
                Ok(Some(raw)) => raw,
                unreadable => {
                    outcome.issues.push(issue(
                        Severity::Error,
                        IssueKind::Failed,
                        model::Collection::SieveScript,
                        record.document_id,
                        unreadable_blob("sieve script", record.blob_hash, unreadable.err()),
                    ));
                    continue;
                }
            };
            let raw = &*raw;
            let mut script =
                SieveScript::new(name, BlobHash::default()).with_size(raw.len() as u32);
            match server.core.sieve.untrusted_compiler.compile(raw) {
                Ok(compiled) => script.set_script(&compiled),
                Err(err) => outcome.issues.push(issue(
                    Severity::Warning,
                    IssueKind::Changed,
                    model::Collection::SieveScript,
                    record.document_id,
                    format!(
                        "sieve script does not compile in v1 and stays inactive until fixed: {err}"
                    ),
                )),
            }
            let blob_hash = BlobHash::generate(raw);
            if !self
                .store
                .blob_exists(&blob_hash)
                .await
                .map_err(trc_error)?
            {
                self.store_blob(&model::BlobHash(blob_hash.0), raw, model::Seen::Unknown)
                    .await?;
            }
            let (blob_hash, hold) = server
                .hold_blob(account_id, blob_hash, raw, 60, &server.core.blob.email)
                .await
                .map_err(trc_error)?;
            script = script.with_blob_hash(blob_hash);
            let current = self
                .existing(
                    account_id,
                    Collection::SieveScript,
                    record.document_id,
                    mode,
                )
                .await?;
            let mut batch = self.import_batch(account_id);
            write_object(
                &mut batch.batch,
                Collection::SieveScript,
                record.document_id,
                current.as_ref(),
                script,
                context.changed_by,
            )
            .map_err(trc_error)?;
            hold.release(&mut batch.batch);
            batch.record_done(raw.len() as u64);
            batch.commit(&self.store).await?;
        }
        Ok(())
    }

    pub(crate) async fn write_emails(
        &self,
        context: &AccountContext,
        account_id: u32,
        records: &[EmailRecord],
        mode: WriteMode,
        blobs: &BlobCache,
        outcome: &mut WriteOutcome,
    ) -> model::Result<()> {
        let server = self.server()?;
        let limits = &server.core.email.limits;
        let mut batch = self.import_batch(account_id);
        let fetches = stream::iter(records.iter().map(email_blob_hash))
            .map(|hash| stored_body(server, blobs, hash))
            .buffered(BLOB_CONCURRENCY);
        let mut prefetched = match mode {
            WriteMode::Create => Some(fetches.left_stream()),
            WriteMode::Replace => {
                Some(stream::iter(fetches.collect::<Vec<_>>().await).right_stream())
            }
            WriteMode::Update => None,
        };
        for record in records {
            let prefetched = match prefetched.as_mut() {
                Some(blobs) => blobs.next().await,
                None => None,
            };
            let mailboxes = self.email_mailboxes(record, limits.mailboxes_per_email, outcome);
            let keywords = email_keywords(record, limits, outcome);
            if mode == WriteMode::Update
                && let Some(current) = self
                    .store
                    .get_value::<MessageData>(ValueKey::archive(
                        account_id,
                        Collection::Email,
                        record.document_id,
                    ))
                    .await
                    .map_err(trc_error)?
            {
                let mut data = current.clone();
                data.set_mailboxes(mailboxes.iter().copied().collect());
                data.set_keywords(keywords);
                data.keywords |= current.keywords & ATTACHMENT_BITS;
                batch
                    .batch
                    .with_collection(Collection::Email)
                    .with_document(record.document_id)
                    .custom(
                        ObjectIndexBuilder::new()
                            .with_current(current)
                            .with_changes(PendingMessageData {
                                data,
                                uid_slots: SlotRange::default(),
                                thread_slot: None,
                                change_id: Some(record.change_id),
                            })
                            .with_changed_by(context.changed_by),
                    )
                    .map_err(trc_error)?;
                batch.record_done(256);
                continue;
            }

            let raw = match prefetched {
                Some(raw) => raw,
                None => stored_body(server, blobs, record.blob_hash).await,
            };
            let raw = match raw? {
                Ok(Some(StoredBody { content, damaged })) => {
                    if damaged {
                        outcome.issues.push(damaged_blob(
                            model::Collection::Email,
                            record.document_id,
                            record.blob_hash,
                        ));
                    }
                    content
                }
                unreadable => {
                    outcome.issues.push(issue(
                        Severity::Error,
                        IssueKind::Failed,
                        model::Collection::Email,
                        record.document_id,
                        unreadable_blob("message", record.blob_hash, unreadable.err()),
                    ));
                    continue;
                }
            };
            let Some(message) = MessageParser::new().parse(&raw) else {
                outcome.issues.push(issue(
                    Severity::Error,
                    IssueKind::Failed,
                    model::Collection::Email,
                    record.document_id,
                    "the message cannot be parsed by v1",
                ));
                continue;
            };
            let extra_headers = match ExtraHeaders::from_raw(&record.extra_headers) {
                Some(headers) => headers,
                None => {
                    outcome.issues.push(
                        issue(
                            Severity::Warning,
                            IssueKind::Dropped,
                            model::Collection::Email,
                            record.document_id,
                            "server-added headers could not be parsed and were dropped",
                        )
                        .explaining(Explanation::ExtraHeaders),
                    );
                    ExtraHeaders::default()
                }
            };
            if record.received_at > MAX_RECEIVED_AT {
                outcome.issues.push(
                    issue(
                        Severity::Warning,
                        IssueKind::Clamped,
                        model::Collection::Email,
                        record.document_id,
                        format!(
                            "received time {} is beyond the v1 maximum and was clamped to {MAX_RECEIVED_AT}",
                            record.received_at
                        ),
                    )
                    .explaining(Explanation::ReceivedAt),
                );
            }
            if mode != WriteMode::Create {
                self.remove_email(
                    &mut batch.batch,
                    context,
                    account_id,
                    record.document_id,
                    EmailRemoval::Replace,
                )
                .await?;
            }
            batch
                .batch
                .import_message(ImportMessage {
                    account_id,
                    #[cfg(feature = "enterprise")]
                    tenant_id: context.tenant_id,
                    document_id: record.document_id,
                    thread_id: record.thread_id,
                    change_id: record.change_id,
                    mailboxes: &mailboxes,
                    keywords,
                    received_at: record.received_at,
                    message: &message,
                    extra_headers: &extra_headers,
                    blob_hash: BlobHash(record.blob_hash.0),
                    commit_blob: true,
                })
                .map_err(trc_error)?;
            batch.record_done(raw.len() as u64);
        }
        batch.commit(&self.store).await
    }

    fn email_mailboxes(
        &self,
        record: &EmailRecord,
        limit: usize,
        outcome: &mut WriteOutcome,
    ) -> Vec<MessageUid> {
        if record.mailboxes.len() > limit {
            outcome.issues.push(issue(
                Severity::Warning,
                IssueKind::Truncated,
                model::Collection::Email,
                record.document_id,
                format!(
                    "the message is in {} mailboxes, v1 keeps the first {limit} (raise Email.maxMailboxesPerEmail to keep all)",
                    record.mailboxes.len()
                ),
            )
            .explaining(Explanation::Mailboxes(
                u32::try_from(limit).unwrap_or(u32::MAX),
            )));
        }
        record
            .mailboxes
            .iter()
            .take(limit)
            .map(|uid| MessageUid::new(uid.mailbox_id, uid.uid))
            .collect()
    }

    pub(crate) async fn delete_documents(
        &self,
        server: &Server,
        context: &AccountContext,
        account_id: u32,
        collection: Collection,
        ids: &[u32],
    ) -> model::Result<()> {
        let mut batch = self.import_batch(account_id);
        for &document_id in ids {
            let Some(current) = self
                .current_archive(account_id, collection, document_id)
                .await?
            else {
                continue;
            };
            let changed_by = context.changed_by;
            let result = match collection {
                Collection::Mailbox => delete_object::<Mailbox>(
                    &mut batch.batch,
                    collection,
                    document_id,
                    &current,
                    changed_by,
                ),
                Collection::Identity => delete_object::<Identity>(
                    &mut batch.batch,
                    collection,
                    document_id,
                    &current,
                    changed_by,
                ),
                Collection::SieveScript => delete_object::<SieveScript>(
                    &mut batch.batch,
                    collection,
                    document_id,
                    &current,
                    changed_by,
                ),
                Collection::EmailSubmission => delete_object::<EmailSubmission>(
                    &mut batch.batch,
                    collection,
                    document_id,
                    &current,
                    changed_by,
                ),
                _ => {
                    self.delete_groupware(
                        server,
                        context,
                        &mut batch.batch,
                        account_id,
                        collection,
                        document_id,
                        current,
                    )
                    .await?;
                    Ok(())
                }
            };
            result.map_err(trc_error)?;
            batch.record_done(256);
        }
        batch.commit(&self.store).await
    }
}

fn email_blob_hash(record: &EmailRecord) -> model::BlobHash {
    record.blob_hash
}

fn damaged_blob(collection: model::Collection, document_id: u32, hash: model::BlobHash) -> Issue {
    issue(
        Severity::Warning,
        IssueKind::Changed,
        collection,
        document_id,
        damaged_blob_message(&hash),
    )
    .explaining(Explanation::DamagedBlob(hash))
}

type Readable<T> = Result<Option<T>, model::Error>;

fn readable<T>(read: trc::Result<Option<T>>) -> model::Result<Readable<T>> {
    match read.map_err(trc_error) {
        Err(err) if err.is_transient() || err.is_fatal() => Err(err),
        read => Ok(read),
    }
}

fn unreadable_blob(what: &str, hash: model::BlobHash, err: Option<model::Error>) -> String {
    match err {
        Some(err) => format!(
            "{what} blob {hash} cannot be decoded ({}); the object was not copied, and v1 has it only as an earlier run left it, if one copied it",
            err.message()
        ),
        None => format!("{what} blob {hash} is missing"),
    }
}

async fn script_body<'x>(
    server: &Server,
    account_id: u32,
    record: &SieveRecord,
    blobs: &'x BlobCache,
) -> model::Result<Readable<Cow<'x, [u8]>>> {
    if let Some(vacation) = record.vacation.as_ref().filter(|_| is_managed(record)) {
        let account = server.account_info(account_id).await.map_err(trc_error)?;
        let mut script = ManagedScript::default();
        script.set_vacation(ManagedVacation {
            is_enabled: true,
            from_date: vacation.from_date,
            to_date: vacation.to_date,
            subject: vacation.subject.clone(),
            text_body: vacation.text_body.clone(),
            html_body: vacation.html_body.clone(),
        });
        let script = script.emit(None, account.addresses(), None);
        return Ok(Ok(Some(Cow::Owned(script.as_bytes().to_vec()))));
    }
    Ok(match stored_body(server, blobs, record.blob_hash).await? {
        Ok(Some(body)) if body.damaged || blobs.is_damaged(&record.blob_hash) => {
            Err(model::Error::account("the content does not match its key"))
        }
        Ok(Some(body)) => Ok(Some(match body.content {
            Cow::Borrowed(blob) => Cow::Borrowed(record.script(blob)),
            Cow::Owned(mut blob) => {
                blob.truncate(record.script(&blob).len());
                Cow::Owned(blob)
            }
        })),
        Ok(None) => Ok(None),
        Err(err) => Err(err),
    })
}

fn is_managed(record: &SieveRecord) -> bool {
    record.vacation.is_some() && record.document_id == MANAGED_SCRIPT_ID
}

struct StoredBody<'x> {
    content: Cow<'x, [u8]>,
    damaged: bool,
}

async fn stored_body<'x>(
    server: &Server,
    blobs: &'x BlobCache,
    hash: model::BlobHash,
) -> model::Result<Readable<StoredBody<'x>>> {
    if let Some(data) = blobs.get(&hash) {
        return Ok(Ok(Some(StoredBody {
            content: Cow::Borrowed(data),
            damaged: false,
        })));
    }
    let mut reads = 1;
    loop {
        let read = readable(server.get_blob(hash.as_bytes(), 0..usize::MAX).await)?;
        let damaged = match &read {
            Ok(Some(data)) => !hash.matches(data),
            Ok(None) => false,
            Err(_) => true,
        };
        if !damaged || reads == DAMAGED_BLOB_READS || blobs.is_damaged(&hash) {
            return Ok(read.map(|data| {
                data.map(|data| StoredBody {
                    content: Cow::Owned(data),
                    damaged: damaged && !blobs.is_damaged(&hash),
                })
            }));
        }
        sleep(DAMAGED_BLOB_DELAY.saturating_mul(reads)).await;
        reads += 1;
    }
}

fn email_keywords(
    record: &EmailRecord,
    limits: &common::config::mailstore::limits::EmailLimits,
    outcome: &mut WriteOutcome,
) -> Vec<Keyword> {
    let mut keywords = Vec::with_capacity(record.keywords.len());
    for name in &record.keywords {
        let keyword = Keyword::parse(name);
        if matches!(keyword, Keyword::HasAttachment | Keyword::HasNoAttachment) {
            continue;
        }
        if limits.is_keyword_allowed(&keyword) {
            keywords.push(keyword);
        } else {
            outcome.issues.push(issue(
                Severity::Warning,
                IssueKind::Dropped,
                model::Collection::Email,
                record.document_id,
                format!(
                    "keyword {name} is longer than {} characters and was dropped (raise Email.maxFlagLength to keep it)",
                    limits.keyword_length
                ),
            )
            .explaining(Explanation::Keyword(Box::from(&**name))));
        }
    }
    let mut keywords = Keyword::unique(keywords);
    if keywords.len() > limits.keywords_per_email {
        outcome.issues.push(issue(
            Severity::Warning,
            IssueKind::Truncated,
            model::Collection::Email,
            record.document_id,
            format!(
                "the message has {} keywords, v1 keeps {} (raise Email.maxFlagsPerEmail to keep all)",
                keywords.len(),
                limits.keywords_per_email
            ),
        )
        .explaining(Explanation::Keywords(
            u32::try_from(limits.keywords_per_email).unwrap_or(u32::MAX),
        )));
        keywords.truncate(limits.keywords_per_email);
    }
    keywords
}
