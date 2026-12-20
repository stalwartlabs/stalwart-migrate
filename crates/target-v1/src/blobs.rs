/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use common::Server;
use model::{BlobHash, BlobObjects, BlobWrite, Seen, create_blob, store_blob};
use store::write::{BatchBuilder, BlobOp};
use types::blob_hash::BlobHash as V1BlobHash;

use crate::{error::trc_error, failpoint::failpoint, target::V1Target};

pub(crate) struct SharedObjects<'x>(pub(crate) &'x Server);

impl BlobObjects for SharedObjects<'_> {
    async fn read(&self, hash: &BlobHash) -> model::Result<Option<Vec<u8>>> {
        self.0
            .blob_store()
            .get_raw_blob(hash.as_bytes())
            .await
            .map_err(trc_error)
    }

    fn decode(&self, hash: &BlobHash, stored: Vec<u8>) -> Option<Vec<u8>> {
        self.0.core.blob.keys.decode(hash.as_bytes(), stored).ok()
    }

    async fn write(&self, hash: &BlobHash, content: &[u8]) -> model::Result<()> {
        failpoint!("blob.write");
        let written = self
            .0
            .blob_store()
            .replace_blob_at_once(hash.as_bytes(), content, &self.0.core.blob.email)
            .await
            .map_err(trc_error)?;
        failpoint!("blob.written");
        if written {
            Ok(())
        } else {
            Err(model::Error::too_large(
                "FoundationDB cannot replace it in a single transaction, and an interruption would damage it",
            ))
        }
    }
}

impl V1Target {
    pub(crate) async fn store_blob(
        &self,
        hash: &BlobHash,
        content: &[u8],
        seen: Seen,
    ) -> model::Result<BlobWrite> {
        let write = self.write_blob(hash, content, seen).await?;
        self.commit_blobs(&[*hash]).await?;
        Ok(write)
    }

    pub(crate) async fn write_blob(
        &self,
        hash: &BlobHash,
        content: &[u8],
        seen: Seen,
    ) -> model::Result<BlobWrite> {
        let write = store_blob(&SharedObjects(self.server()?), hash, content, seen).await?;
        failpoint!("blob.put");
        Ok(write)
    }

    pub(crate) async fn create_blob(&self, hash: &BlobHash, content: &[u8]) -> model::Result<()> {
        create_blob(&SharedObjects(self.server()?), hash, content).await?;
        failpoint!("blob.put");
        self.commit_blobs(&[*hash]).await
    }

    pub(crate) async fn commit_blobs(&self, hashes: &[BlobHash]) -> model::Result<()> {
        self.server()?
            .blob_store()
            .sync()
            .await
            .map_err(trc_error)?;
        failpoint!("blob.synced");
        if hashes.is_empty() {
            return Ok(());
        }
        let mut batch = BatchBuilder::new();
        for hash in hashes {
            batch.set(
                BlobOp::Commit {
                    hash: V1BlobHash(hash.0),
                },
                Vec::new(),
            );
        }
        self.store
            .write_batch(&mut batch)
            .await
            .map(|_| ())
            .map_err(trc_error)
    }
}
