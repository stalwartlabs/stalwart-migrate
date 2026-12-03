/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs LLC <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::{path::PathBuf, sync::Arc};

#[cfg(feature = "enterprise")]
use registry::schema::structs::{BlobStoreBase, MetricsStore, TracingStore};
use registry::schema::{
    prelude::{Object, ObjectInner},
    structs::{
        BlobStore, Coordinator, DataStore, FoundationDbCluster, FoundationDbStore, InMemoryStore,
        SearchStore,
    },
};
use store::registry::bootstrap::{ObjectRewrite, RewriteAction};

pub type PathRewrite = Arc<dyn Fn(&str) -> String + Send + Sync>;

fn rewrite_path(rewrite: &PathRewrite, path: &mut String) {
    *path = rewrite(path);
}

fn rewrite_cluster_file(rewrite: &PathRewrite, store: &mut FoundationDbStore) {
    if let FoundationDbCluster::File(file) = &mut store.cluster
        && let Some(path) = &mut file.path
    {
        rewrite_path(rewrite, path);
    }
}

pub(crate) fn rewrite_data_store(rewrite: &PathRewrite, mut store: DataStore) -> DataStore {
    match &mut store {
        DataStore::RocksDb(store) => rewrite_path(rewrite, &mut store.path),
        DataStore::Sqlite(store) => rewrite_path(rewrite, &mut store.path),
        DataStore::FoundationDb(store) => rewrite_cluster_file(rewrite, store),
        DataStore::PostgreSql(_) | DataStore::MySql(_) => {}
    }
    store
}

#[cfg(feature = "enterprise")]
pub(crate) fn primary_only(mut store: DataStore) -> DataStore {
    match &mut store {
        DataStore::PostgreSql(store) => store.read_replicas = Default::default(),
        DataStore::MySql(store) => store.read_replicas = Default::default(),
        DataStore::RocksDb(_) | DataStore::Sqlite(_) | DataStore::FoundationDb(_) => {}
    }
    store
}

#[cfg(not(feature = "enterprise"))]
pub(crate) fn primary_only(store: DataStore) -> DataStore {
    store
}

#[cfg(feature = "enterprise")]
fn primary_member(member: &mut BlobStoreBase) {
    match member {
        BlobStoreBase::PostgreSql(store) => store.read_replicas = Default::default(),
        BlobStoreBase::MySql(store) => store.read_replicas = Default::default(),
        BlobStoreBase::S3(_)
        | BlobStoreBase::Azure(_)
        | BlobStoreBase::FileSystem(_)
        | BlobStoreBase::FoundationDb(_) => {}
    }
}

#[cfg(feature = "enterprise")]
fn rewrite_member(rewrite: &PathRewrite, member: &mut BlobStoreBase) {
    match member {
        BlobStoreBase::FileSystem(store) => rewrite_path(rewrite, &mut store.path),
        BlobStoreBase::FoundationDb(store) => rewrite_cluster_file(rewrite, store),
        BlobStoreBase::S3(_)
        | BlobStoreBase::Azure(_)
        | BlobStoreBase::PostgreSql(_)
        | BlobStoreBase::MySql(_) => {}
    }
}

#[cfg(feature = "enterprise")]
fn member_path(member: &BlobStoreBase) -> Option<PathBuf> {
    match member {
        BlobStoreBase::FileSystem(store) => Some(PathBuf::from(&store.path)),
        BlobStoreBase::S3(_)
        | BlobStoreBase::Azure(_)
        | BlobStoreBase::FoundationDb(_)
        | BlobStoreBase::PostgreSql(_)
        | BlobStoreBase::MySql(_) => None,
    }
}

#[cfg(feature = "enterprise")]
fn primary_blob_store(store: &mut BlobStore) {
    match store {
        BlobStore::PostgreSql(store) => store.read_replicas = Default::default(),
        BlobStore::MySql(store) => store.read_replicas = Default::default(),
        BlobStore::Sharded(sharded) => sharded.stores.values_mut().for_each(primary_member),
        BlobStore::Mirrored(mirrored) => {
            primary_member(&mut mirrored.primary);
            primary_member(&mut mirrored.secondary);
        }
        BlobStore::Default
        | BlobStore::S3(_)
        | BlobStore::Azure(_)
        | BlobStore::FileSystem(_)
        | BlobStore::FoundationDb(_) => {}
    }
}

#[cfg(not(feature = "enterprise"))]
fn primary_blob_store(_: &mut BlobStore) {}

pub(crate) fn rewrite_blob_store(rewrite: &PathRewrite, store: &mut BlobStore) {
    match store {
        BlobStore::FileSystem(store) => rewrite_path(rewrite, &mut store.path),
        BlobStore::FoundationDb(store) => rewrite_cluster_file(rewrite, store),
        #[cfg(feature = "enterprise")]
        BlobStore::Sharded(sharded) => sharded
            .stores
            .values_mut()
            .for_each(|member| rewrite_member(rewrite, member)),
        #[cfg(feature = "enterprise")]
        BlobStore::Mirrored(mirrored) => {
            rewrite_member(rewrite, &mut mirrored.primary);
            rewrite_member(rewrite, &mut mirrored.secondary);
        }
        BlobStore::Default
        | BlobStore::S3(_)
        | BlobStore::Azure(_)
        | BlobStore::PostgreSql(_)
        | BlobStore::MySql(_) => {}
    }
}

pub(crate) fn file_system_paths(store: &BlobStore) -> Vec<PathBuf> {
    match store {
        BlobStore::FileSystem(store) => vec![PathBuf::from(&store.path)],
        #[cfg(feature = "enterprise")]
        BlobStore::Sharded(sharded) => sharded.stores.values().filter_map(member_path).collect(),
        #[cfg(feature = "enterprise")]
        BlobStore::Mirrored(mirrored) => [&mirrored.primary, &mirrored.secondary]
            .into_iter()
            .filter_map(member_path)
            .collect(),
        BlobStore::Default
        | BlobStore::S3(_)
        | BlobStore::Azure(_)
        | BlobStore::FoundationDb(_)
        | BlobStore::PostgreSql(_)
        | BlobStore::MySql(_) => Vec::new(),
    }
}

pub(crate) fn boot_rewrite(paths: Option<PathRewrite>) -> ObjectRewrite {
    Arc::new(move |object: &mut Object| {
        match &mut object.inner {
            ObjectInner::BlobStore(store) => {
                if let Some(paths) = &paths {
                    rewrite_blob_store(paths, store);
                }
                primary_blob_store(store);
            }
            ObjectInner::SearchStore(store) => **store = SearchStore::Default,
            ObjectInner::InMemoryStore(store) => **store = InMemoryStore::Default,
            ObjectInner::Coordinator(coordinator) => **coordinator = Coordinator::Disabled,
            #[cfg(feature = "enterprise")]
            ObjectInner::TracingStore(store) => **store = TracingStore::Disabled,
            #[cfg(feature = "enterprise")]
            ObjectInner::MetricsStore(store) => **store = MetricsStore::Disabled,
            ObjectInner::StoreLookup(_)
            | ObjectInner::HttpLookup(_)
            | ObjectInner::Directory(_) => {
                return RewriteAction::Skip;
            }
            _ => {}
        }
        RewriteAction::Keep
    })
}
