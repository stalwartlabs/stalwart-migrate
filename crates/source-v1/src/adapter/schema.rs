/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs LLC <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use store::{
    Store, Subspace,
    write::{AnyKey, key::SystemKind},
};

use super::{OpenError, SourceConfig, V1Source, require_existing, rewrite_data_store};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreSchema {
    V016(u32),
    V1(u32),
    Missing,
}

async fn schema_version(store: &Store, subspace: Subspace) -> Result<Option<u32>, OpenError> {
    store
        .get_value::<u32>(AnyKey {
            subspace,
            key: vec![SystemKind::SchemaVersion as u8],
        })
        .await
        .map_err(|err| OpenError(format!("cannot read the schema version: {err}")))
}

impl V1Source {
    pub async fn probe_schema(config: &SourceConfig) -> Result<StoreSchema, OpenError> {
        let data_store =
            rewrite_data_store(config.data_store.clone(), config.path_rewrite.as_ref());
        require_existing(&data_store)?;
        let store = Store::build_read_only(data_store)
            .await
            .map_err(OpenError)?;
        if let Some(version) = schema_version(&store, Subspace::System).await? {
            return Ok(StoreSchema::V1(version));
        }
        Ok(match schema_version(&store, Subspace::Property).await? {
            Some(version) => StoreSchema::V016(version),
            None => StoreSchema::Missing,
        })
    }
}
