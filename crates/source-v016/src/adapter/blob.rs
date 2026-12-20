/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use bytes::Bytes;
use model::{BlobHash, BlobMarkers, StoredBlob};
use registry::{
    schema::{
        prelude::{Object, ObjectInner, ObjectType},
        structs,
    },
    types::EnumImpl,
};
use store::{
    BlobStore, Store, ValueKey,
    backend::fs::FsStore,
    write::{RegistryClass, ValueClass},
};
use types::id::Id;

use super::{SourceConfig, error::trc_error};
use crate::open::OpenError;

const UNCOMPRESSED: u8 = 0x00;
const LZ4_COMPRESSED: u8 = 0xa1;

pub(super) async fn blob_store_config(data: &Store) -> trc::Result<Option<structs::BlobStore>> {
    let object = data
        .get_value::<Object>(ValueKey::from(ValueClass::Registry(RegistryClass::Item {
            object_id: ObjectType::BlobStore.to_id(),
            item_id: Id::singleton().id(),
        })))
        .await?;
    Ok(match object.map(|object| object.inner) {
        Some(ObjectInner::BlobStore(config)) => Some(config),
        _ => None,
    })
}

pub(super) fn rewrite_blob_store(
    config: structs::BlobStore,
    source: &SourceConfig,
) -> structs::BlobStore {
    match config {
        structs::BlobStore::FileSystem(mut store) => {
            store.path = source.rewrite(&store.path);
            structs::BlobStore::FileSystem(store)
        }
        structs::BlobStore::Sharded(mut store) => {
            for shard in store.stores.values_mut() {
                if let structs::BlobStoreBase::FileSystem(shard) = shard {
                    shard.path = source.rewrite(&shard.path);
                }
            }
            structs::BlobStore::Sharded(store)
        }
        other => other,
    }
}

pub(super) fn is_file_system(config: Option<&structs::BlobStore>) -> bool {
    match config {
        Some(structs::BlobStore::FileSystem(_)) => true,
        Some(structs::BlobStore::Sharded(store)) => store
            .stores
            .iter()
            .all(|shard| matches!(shard, structs::BlobStoreBase::FileSystem(_))),
        _ => false,
    }
}

pub(super) fn file_system_paths(config: Option<&structs::BlobStore>) -> impl Iterator<Item = &str> {
    let (single, shards) = match config {
        Some(structs::BlobStore::FileSystem(store)) => (Some(store.path.as_str()), None),
        Some(structs::BlobStore::Sharded(store)) => (None, Some(store.stores.iter())),
        _ => (None, None),
    };
    single.into_iter().chain(
        shards
            .into_iter()
            .flatten()
            .filter_map(|shard| match shard {
                structs::BlobStoreBase::FileSystem(store) => Some(store.path.as_str()),
                _ => None,
            }),
    )
}

#[allow(unreachable_patterns)]
pub(super) async fn open_blob_store(
    config: Option<structs::BlobStore>,
    data: &Store,
) -> Result<BlobStore, OpenError> {
    let result = match config.unwrap_or(structs::BlobStore::Default) {
        structs::BlobStore::Default => return Ok(BlobStore::Store(data.clone())),
        structs::BlobStore::FileSystem(store) => {
            if !std::path::Path::new(&store.path).is_dir() {
                return Err(OpenError(format!(
                    "the file system blob store {} does not exist",
                    store.path
                )));
            }
            FsStore::open(store).await
        }
        #[cfg(feature = "s3")]
        structs::BlobStore::S3(store) => store::backend::s3::S3Store::open(store).await,
        #[cfg(feature = "azure")]
        structs::BlobStore::Azure(store) => store::backend::azure::AzureStore::open(store).await,
        #[cfg(feature = "foundation")]
        structs::BlobStore::FoundationDb(store) => {
            store::backend::foundationdb::FdbStore::open(store)
                .await
                .map(BlobStore::Store)
        }
        #[cfg(feature = "postgres")]
        structs::BlobStore::PostgreSql(store) => {
            store::backend::postgres::PostgresStore::open(store)
                .await
                .map(BlobStore::Store)
        }
        #[cfg(feature = "mysql")]
        structs::BlobStore::MySql(store) => store::backend::mysql::MysqlStore::open(store)
            .await
            .map(BlobStore::Store),
        #[cfg(feature = "enterprise")]
        structs::BlobStore::Sharded(store) => {
            if let Some(missing) = store.stores.iter().find_map(|shard| match shard {
                structs::BlobStoreBase::FileSystem(shard)
                    if !std::path::Path::new(&shard.path).is_dir() =>
                {
                    Some(shard.path.as_str())
                }
                _ => None,
            }) {
                return Err(OpenError(format!(
                    "the file system blob store shard {missing} does not exist"
                )));
            }
            store::backend::composite::sharded_blob::ShardedBlob::open(store).await
        }
        _ => Err("this binary was not compiled with the configured blob store backend".into()),
    };
    result.map_err(OpenError)
}

pub(super) async fn read(
    blob: &BlobStore,
    hash: &BlobHash,
    markers: BlobMarkers,
) -> model::Result<Option<Bytes>> {
    let key = hash.as_bytes();
    let data = match markers {
        BlobMarkers::Complete => blob.get_blob(key, 0..usize::MAX).await,
        BlobMarkers::Partial => blob.get_raw_blob(key).await.and_then(|data| {
            data.map(|data| {
                if is_raw(hash, &data) {
                    Ok(data)
                } else {
                    BlobStore::decode_blob(key, data)
                }
            })
            .transpose()
        }),
    };
    data.map(|data| match data {
        Some(data) => Some(Bytes::from(data)),
        None => is_raw(hash, &[]).then(Bytes::new),
    })
    .map_err(trc_error)
}

pub(super) async fn read_unmarked(
    blob: &BlobStore,
    hash: &BlobHash,
) -> model::Result<Option<StoredBlob>> {
    let key = hash.as_bytes();
    let Some(data) = blob.get_raw_blob(key).await.map_err(trc_error)? else {
        return Ok(None);
    };
    Ok(Some(match data.last().copied() {
        Some(UNCOMPRESSED) => {
            let content = data.strip_suffix(&[UNCOMPRESSED]).unwrap_or_default();
            if hash.matches(content) {
                StoredBlob::Readable(without_marker(data))
            } else if is_raw(hash, &data) {
                StoredBlob::Misread(data.into())
            } else {
                StoredBlob::Damaged(without_marker(data))
            }
        }
        Some(LZ4_COMPRESSED) => match BlobStore::decompress_blob(key, &data) {
            Ok(content) if hash.matches(&content) => StoredBlob::Readable(content.into()),
            _ if is_raw(hash, &data) => StoredBlob::Misread(data.into()),
            Ok(content) => StoredBlob::Damaged(content.into()),
            Err(err) => return Err(trc_error(err)),
        },
        marker if is_raw(hash, &data) => match marker {
            Some(0xa0 | 0xa2 | 0xb0..=0xb2) => StoredBlob::Misread(data.into()),
            _ => StoredBlob::Readable(data.into()),
        },
        _ => StoredBlob::Damaged(data.into()),
    }))
}

fn without_marker(data: Vec<u8>) -> Bytes {
    let mut data = Bytes::from(data);
    data.truncate(data.len().saturating_sub(1));
    data
}

pub(super) fn is_raw(hash: &BlobHash, data: &[u8]) -> bool {
    hash.matches(data)
}
