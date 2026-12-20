/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::{
    path::Path,
    sync::{Arc, PoisonError, RwLock},
};

use bytes::Bytes;
use model::{
    AccountPointers, AccountRef, BlobHash, BlobMarkers, ChangeLogRecord, Changes, Collection,
    Counters, GlobalBatch, GlobalCategory, GlobalPage, Issue, IssueKind, LogCollection, LogRange,
    Pointer, QueuedMessageRecord, RecordPage, RegistryCounter, RegistryEntries, RegistryKey,
    RegistryRecord, SampleReservoir, Severity, ShareNotificationRecord, Source, SpamModelRecord,
    StoredBlob, Subject,
};
use registry::{
    schema::{
        prelude::{OBJ_SEQ_ID, ObjectType},
        structs::BlobStore,
    },
    types::EnumImpl,
};
use roaring::RoaringBitmap;
use rustc_hash::FxHashMap;
use source_v016::{LegacyV015, OpenError, SourceConfig, V016Source, trc_error};
use store::{
    IterateParams, SUBSPACE_BLOB_LINK, Store, U32_LEN, ValueKey,
    write::{AlignedBytes, AnyClass, Archive, ValueClass},
};
use tokio::task::JoinSet;
use utils::sanitize_domain;

use crate::{
    convert::{Inputs, Records, convert},
    directory::Directory,
    encryption::EncryptionParams,
    export::{Export, ExportError, NO_BLOB_STORE, error},
    links::BlobLinks,
    naming::{bare_names, common_domain},
    principal::PrincipalType,
    tasks,
};

const ENCRYPTION_KEYS_FIELD: u8 = 46;
const FALLBACK_ADMIN: u32 = u32::MAX;
const KEY_CONCURRENCY: usize = 32;
const ADDRESS_BOOK_PROBE: usize = 2;
const BLOB_SAMPLE: usize = 64;
const BLOB_SAMPLE_TOLERANCE: usize = 16;
const DOCUMENT_LINK_LEN: usize = 32 + 2 * U32_LEN + 1;
const RCPT_SPAM_PAYLOAD: u64 = 1 << 34;
const RCPT_SPAM_SHIFT: u64 = 56;
const SPAM_PERCENTAGE: u64 = 100;

pub struct V015Config {
    pub source: SourceConfig,
    pub blob_store: BlobStore,
    pub export: Export,
    pub default_domain: Option<Box<str>>,
}

impl V015Config {
    /// Takes the blob store from `blob_store`, or else from the export.
    pub fn from_files(
        source: SourceConfig,
        blob_store: Option<&Path>,
        export: Option<&Path>,
        default_domain: Option<Box<str>>,
    ) -> Result<Self, ExportError> {
        let export = export
            .map(Export::from_file)
            .transpose()?
            .unwrap_or_default();
        let blob_store = match blob_store {
            Some(path) => Export::blob_store_from_file(path)?,
            None => export
                .blob_store
                .clone()
                .ok_or_else(|| error(NO_BLOB_STORE))?,
        };
        Ok(V015Config {
            source: SourceConfig {
                v015: Some(LegacyV015 {
                    blob_store: blob_store.clone(),
                }),
                ..source
            },
            blob_store,
            export,
            default_domain,
        })
    }
}

/// The names that need a default domain, and the domain to propose for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultDomain {
    pub names: Vec<Box<str>>,
    pub suggested: Option<Box<str>>,
}

struct Contents {
    directory: Directory,
    encryption: FxHashMap<u32, Option<EncryptionParams>>,
    links: BlobLinks,
    has_fallback_admin: bool,
}

#[derive(Default)]
struct Snapshot {
    records: Records,
    last_id: u32,
}

/// Reads a v0.15 store: account data through the v0.16 reader, whose formats are the same, and the
/// directory, deleted items, spam samples and calendar invitations as v0.16 records.
pub struct V015Source {
    inner: V016Source,
    blob_store: BlobStore,
    export: Export,
    default_domain: Option<Box<str>>,
    proposed_domain: Option<DefaultDomain>,
    opened: RwLock<Option<Arc<Contents>>>,
    snapshot: RwLock<Arc<Snapshot>>,
}

impl V015Source {
    pub async fn open(config: V015Config) -> Result<Self, OpenError> {
        let inner = V016Source::open(config.source).await?;
        let contents = Contents::load(&inner)
            .await
            .map_err(|err| OpenError(format!("cannot read the v0.15 directory: {err}")))?;
        Ok(V015Source {
            inner,
            blob_store: config.blob_store,
            export: config.export,
            default_domain: config.default_domain,
            proposed_domain: proposed_domain(&contents.directory),
            opened: RwLock::new(Some(Arc::new(contents))),
            snapshot: RwLock::default(),
        })
    }

    pub fn reader(&self) -> &V016Source {
        &self.inner
    }

    pub fn export(&self) -> &Export {
        &self.export
    }

    pub fn is_domain(name: &str) -> bool {
        sanitize_domain(name).is_some()
    }

    pub const fn default_domain(&self) -> Option<&DefaultDomain> {
        self.proposed_domain.as_ref()
    }

    /// The registry records the source would return with another default domain, from the contents
    /// read when it was opened. They are released once the registry has been read.
    pub fn records_with_default_domain(
        &self,
        domain: Option<&str>,
    ) -> model::Result<(Vec<RegistryRecord>, Vec<Issue>)> {
        let contents = self
            .opened
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| model::Error::fatal("the v0.15 directory is no longer loaded"))?;
        let records = contents.convert(&self.blob_store, &self.export, domain)?;
        let mut objects = Vec::new();
        for object in records.object_types() {
            objects.extend(records.page(object, None, usize::MAX)?);
        }
        Ok((objects, records.issues))
    }

    /// Reads a sample of the blobs that the documents reference and fails when the configured blob
    /// store is not the one that holds them.
    pub async fn check_blobs(&self) -> model::Result<()> {
        let hashes = self.linked_blobs().await?;
        let mut missing = 0;
        for hash in &hashes {
            if !is_stored(self.inner.read_blob(hash).await)? {
                missing += 1;
            }
        }
        let sampled = hashes.len();
        if missing > 0 && (missing == sampled || missing * BLOB_SAMPLE_TOLERANCE > sampled) {
            return Err(model::Error::fatal(format!(
                "{missing} of {sampled} sampled blobs are not in the configured v0.15 blob store; check the blob store definition (migrate_v016.py writes a default blob store in place of a sharded or unknown one) and pass the right one with --v015-blob-store"
            )));
        }
        Ok(())
    }

    async fn linked_blobs(&self) -> model::Result<Vec<BlobHash>> {
        let key = |fill: u8| {
            ValueKey::from(ValueClass::Any(AnyClass {
                subspace: SUBSPACE_BLOB_LINK,
                key: vec![fill; DOCUMENT_LINK_LEN],
            }))
        };
        let mut hashes: Vec<BlobHash> = Vec::with_capacity(BLOB_SAMPLE);
        self.inner
            .data()
            .iterate(
                IterateParams::new(key(0), key(u8::MAX))
                    .ascending()
                    .no_values(),
                |key, _| {
                    if key.len() == DOCUMENT_LINK_LEN
                        && let Some(hash) = key.first_chunk().copied().map(BlobHash)
                        && hashes.last() != Some(&hash)
                    {
                        hashes.push(hash);
                    }
                    Ok(hashes.len() < BLOB_SAMPLE)
                },
            )
            .await
            .map_err(trc_error)?;
        Ok(hashes)
    }

    fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn is_stored(read: model::Result<Option<Bytes>>) -> model::Result<bool> {
    match read {
        Ok(data) => Ok(data.is_some()),
        Err(model::Error::Account(_)) => Ok(true),
        Err(err) => Err(err),
    }
}

fn proposed_domain(directory: &Directory) -> Option<DefaultDomain> {
    let names: Vec<Box<str>> = bare_names(directory)
        .map(|entry| Box::from(entry.principal.name.as_str()))
        .collect();
    (!names.is_empty()).then(|| DefaultDomain {
        names,
        suggested: common_domain(directory),
    })
}

impl Contents {
    async fn load(source: &V016Source) -> model::Result<Self> {
        let store = source.data();
        let directory = Directory::load(&store).await?;
        Ok(Contents {
            encryption: encryption_keys(&store, &directory).await?,
            links: BlobLinks::load(source, &store).await?,
            has_fallback_admin: source
                .counted_accounts()
                .await?
                .iter()
                .any(|account| account.account_id == FALLBACK_ADMIN),
            directory,
        })
    }

    fn convert(
        &self,
        blob_store: &BlobStore,
        export: &Export,
        default_domain: Option<&str>,
    ) -> model::Result<Records> {
        let mut records = convert(Inputs {
            directory: &self.directory,
            encryption: &self.encryption,
            blob_store,
            export,
            default_domain,
        })?;
        self.links.convert(&mut records)?;
        if self.has_fallback_admin {
            records.issues.push(Issue::new(
                Severity::Warning,
                IssueKind::Dropped,
                Subject::Registry(RegistryKey::new(
                    ObjectType::Account.as_str(),
                    u64::from(FALLBACK_ADMIN),
                )),
                "the fallback administrator is a v0.15 setting, so its own mailboxes and other data were not migrated",
            ));
        }
        Ok(records)
    }
}

async fn encryption_keys(
    store: &Store,
    directory: &Directory,
) -> model::Result<FxHashMap<u32, Option<EncryptionParams>>> {
    let mut accounts = directory
        .entries()
        .iter()
        .filter(|entry| entry.principal.typ == PrincipalType::Individual)
        .map(|entry| entry.principal.id);
    let mut tasks = JoinSet::new();
    let mut keys = FxHashMap::default();
    loop {
        while tasks.len() < KEY_CONCURRENCY {
            let Some(account_id) = accounts.next() else {
                break;
            };
            let store = store.clone();
            tasks.spawn(async move {
                let value = store
                    .get_value::<Archive<AlignedBytes>>(ValueKey {
                        account_id,
                        collection: Collection::Principal.as_u8(),
                        document_id: 0,
                        class: ValueClass::Property(ENCRYPTION_KEYS_FIELD),
                    })
                    .await
                    .map_err(trc_error)?;
                Ok::<_, model::Error>((
                    account_id,
                    value.map(|archive| archive.deserialize::<EncryptionParams>().ok()),
                ))
            });
        }
        let Some(joined) = tasks.join_next().await else {
            return Ok(keys);
        };
        let (account_id, params) =
            joined.map_err(|err| model::Error::transient(err.to_string()))??;
        if let Some(params) = params {
            keys.insert(account_id, params);
        }
    }
}

fn convert_queue_flags(message: &mut QueuedMessageRecord) {
    for recipient in &mut message.recipients {
        if recipient.flags & RCPT_SPAM_PAYLOAD != 0 {
            recipient.flags &= !RCPT_SPAM_PAYLOAD;
            recipient.flags |= (SPAM_PERCENTAGE + 1) << RCPT_SPAM_SHIFT;
        }
    }
}

fn reset_reservoir(reservoir: &mut SampleReservoir) {
    let kept = u64::try_from(reservoir.samples.len()).unwrap_or(u64::MAX);
    reservoir.total_seen = reservoir.total_seen.min(kept);
    reservoir.samples.clear();
}

fn reset_training_position(record: &mut SpamModelRecord) {
    if let SpamModelRecord::Trainer(trainer) = record {
        trainer.last_id = 0;
        reset_reservoir(&mut trainer.spam);
        reset_reservoir(&mut trainer.ham);
    }
}

impl Source for V015Source {
    fn catch_up(&self) -> impl Future<Output = model::Result<()>> + Send {
        self.inner.catch_up()
    }

    fn check_unchanged(&self) -> model::Result<()> {
        self.inner.check_unchanged()
    }

    async fn registry_types(&self) -> model::Result<Vec<Box<str>>> {
        self.opened
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let contents = Contents::load(&self.inner).await?;
        let records = contents.convert(
            &self.blob_store,
            &self.export,
            self.default_domain.as_deref(),
        )?;
        let types = records.types();
        let snapshot = Snapshot {
            records,
            last_id: contents.directory.last_id,
        };
        *self
            .snapshot
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::new(snapshot);
        Ok(types)
    }

    async fn registry_page(
        &self,
        object: &str,
        after: Option<u64>,
        limit: usize,
    ) -> model::Result<RegistryEntries> {
        Ok(RegistryEntries {
            records: self.snapshot().records.page(object, after, limit)?,
            unreadable: Vec::new(),
        })
    }

    fn registry_issues(&self) -> Vec<Issue> {
        self.snapshot().records.issues.clone()
    }

    async fn registry_id_counters(&self) -> model::Result<Vec<RegistryCounter>> {
        let value = u64::from(self.snapshot().last_id);
        Ok([
            ObjectType::Account,
            ObjectType::Domain,
            ObjectType::MailingList,
            ObjectType::OAuthClient,
            ObjectType::Role,
            ObjectType::Tenant,
        ]
        .into_iter()
        .filter(|object_type| value > 0 && object_type.flags() & OBJ_SEQ_ID != 0)
        .map(|object_type| RegistryCounter {
            object: object_type.as_str().into(),
            value,
        })
        .collect())
    }

    fn canonical_registry(&self, record: RegistryRecord) -> model::Result<RegistryRecord> {
        self.inner.canonical_registry(record)
    }

    async fn accounts(&self) -> model::Result<Vec<AccountRef>> {
        let counted = self.inner.counted_accounts().await?;
        let directory = Directory::load(&self.inner.data()).await?;
        let registered: RoaringBitmap = directory
            .entries()
            .iter()
            .filter(|entry| entry.principal.typ.is_account())
            .map(|entry| entry.principal.id)
            .collect();
        Ok(AccountRef::registered(counted, &registered))
    }

    async fn changes(
        &self,
        account_id: u32,
        collection: Collection,
        since: u64,
    ) -> model::Result<Changes> {
        self.inner.changes(account_id, collection, since).await
    }

    async fn changelog(
        &self,
        account_id: u32,
        collection: LogCollection,
        range: LogRange,
        limit: usize,
    ) -> model::Result<Vec<ChangeLogRecord>> {
        self.inner
            .changelog(account_id, collection, range, limit)
            .await
    }

    async fn last_change_id(
        &self,
        account_id: u32,
        collection: LogCollection,
        up_to: u64,
    ) -> model::Result<Option<u64>> {
        self.inner
            .last_change_id(account_id, collection, up_to)
            .await
    }

    async fn scan(
        &self,
        account_id: u32,
        collection: Collection,
        after: Option<u32>,
        limit: usize,
    ) -> model::Result<RecordPage> {
        self.inner.scan(account_id, collection, after, limit).await
    }

    async fn read(
        &self,
        account_id: u32,
        collection: Collection,
        ids: &[u32],
    ) -> model::Result<RecordPage> {
        self.inner.read(account_id, collection, ids).await
    }

    async fn share_notifications(
        &self,
        account_id: u32,
        after: Option<u64>,
        limit: usize,
    ) -> model::Result<Vec<ShareNotificationRecord>> {
        self.inner
            .share_notifications(account_id, after, limit)
            .await
    }

    async fn read_blob(&self, hash: &BlobHash) -> model::Result<Option<Bytes>> {
        self.inner.read_blob(hash).await
    }

    fn blob_markers(&self) -> BlobMarkers {
        self.inner.blob_markers()
    }

    async fn read_stored_blob(&self, hash: &BlobHash) -> model::Result<Option<StoredBlob>> {
        self.inner.read_stored_blob(hash).await
    }

    async fn pointers(&self, account_id: u32) -> model::Result<AccountPointers> {
        let mut pointers = self.inner.pointers(account_id).await?;
        if pointers.default_address_book == Pointer::Set(None) {
            let books = self
                .inner
                .scan(
                    account_id,
                    Collection::AddressBook,
                    None,
                    ADDRESS_BOOK_PROBE,
                )
                .await?;
            let mut ids = Vec::with_capacity(ADDRESS_BOOK_PROBE);
            books.batch.collect_ids(&mut ids);
            if let [book_id] = ids.as_slice() {
                pointers.default_address_book = Pointer::Set(Some(*book_id));
            }
        }
        Ok(pointers)
    }

    async fn counters(&self, account_id: u32) -> model::Result<Counters> {
        self.inner.counters(account_id).await
    }

    async fn global_page(
        &self,
        category: GlobalCategory,
        cursor: Option<&[u8]>,
        limit: usize,
    ) -> model::Result<GlobalPage> {
        match category {
            GlobalCategory::Reports => Ok(GlobalPage::last(GlobalBatch::Reports(Vec::new()))),
            GlobalCategory::Telemetry => Ok(GlobalPage::last(GlobalBatch::Telemetry(Vec::new()))),
            GlobalCategory::Tasks => tasks::page(&self.inner.data()).await,
            GlobalCategory::Queue => {
                let mut page = self.inner.global_page(category, cursor, limit).await?;
                if let GlobalBatch::Queue(messages) = &mut page.batch {
                    messages.iter_mut().for_each(convert_queue_flags);
                }
                Ok(page)
            }
            GlobalCategory::SpamModel => {
                let mut page = self.inner.global_page(category, cursor, limit).await?;
                if let GlobalBatch::SpamModel(records) = &mut page.batch {
                    records.iter_mut().for_each(reset_training_position);
                }
                Ok(page)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use model::{
        DeliveryStatus, Ftrl, FtrlWeight, QueueExpiry, QueueName, QueueRecipient, QueueSchedule,
        SpamOptimizer, SpamTrainerModel, TrainingSample,
    };

    use super::*;

    // A blob that is there but cannot be decoded says nothing against the blob store, unlike a missing one or an outage
    #[test]
    fn undecodable_blobs_count_as_stored() {
        assert_eq!(
            is_stored(Err(model::Error::account("bad marker"))),
            Ok(true)
        );
        assert_eq!(is_stored(Ok(Some(Bytes::new()))), Ok(true));
        assert_eq!(is_stored(Ok(None)), Ok(false));
        assert!(is_stored(Err(model::Error::transient("timeout"))).is_err());
    }

    // v0.15 marks spam with one bit where v0.16 keeps a percentage, and other flags stay
    #[test]
    fn queue_flags_are_converted() {
        let schedule = QueueSchedule { due: 1, attempt: 0 };
        let recipient = |flags| QueueRecipient {
            address: "bob@example.net".into(),
            retry: schedule,
            notify: schedule,
            expires: QueueExpiry::Attempts(1),
            queue: QueueName([0; 8]),
            status: DeliveryStatus::Scheduled,
            flags,
            orcpt: None,
        };
        let mut message = QueuedMessageRecord {
            queue_id: 1,
            created: 1,
            blob_hash: BlobHash([0; 32]),
            size: 1,
            return_path: Box::default(),
            recipients: vec![recipient(RCPT_SPAM_PAYLOAD | 5), recipient(5)],
            received_from_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
            received_via_port: 25,
            flags: 0,
            env_id: None,
            priority: 0,
            metadata: Vec::new(),
        };
        convert_queue_flags(&mut message);
        let flags: Vec<u64> = message.recipients.iter().map(|rcpt| rcpt.flags).collect();
        assert_eq!(flags, [(101 << 56) | 5, 5]);
    }

    // v0.15 counts samples by document id, so training starts again from the first sample
    #[test]
    fn training_position_is_reset() {
        let weight = FtrlWeight { z: 1.0, n: 2.0 };
        let optimizer = Ftrl {
            alpha: 1.0,
            beta: 1.0,
            l1_ratio: 0.0,
            l2_ratio: 0.0,
            zn: vec![weight],
            zn_bias: weight,
        };
        let reservoir = |samples| SampleReservoir {
            samples: vec![
                TrainingSample {
                    blob_hash: BlobHash([1; 32]),
                    account_id: 1,
                };
                samples
            ],
            total_seen: 50,
        };
        let mut record = SpamModelRecord::Trainer(Box::new(SpamTrainerModel {
            optimizer: SpamOptimizer::Fh(optimizer.clone()),
            spam: reservoir(2),
            ham: reservoir(0),
            last_id: 99,
        }));
        reset_training_position(&mut record);
        let SpamModelRecord::Trainer(trainer) = record else {
            panic!("{record:?}");
        };
        assert_eq!(trainer.last_id, 0);
        assert_eq!((trainer.spam.total_seen, trainer.ham.total_seen), (2, 0));
        assert!(trainer.spam.samples.is_empty());
        assert_eq!(trainer.optimizer, SpamOptimizer::Fh(optimizer));
    }
}
