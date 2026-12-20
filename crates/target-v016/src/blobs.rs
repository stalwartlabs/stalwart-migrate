/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::time::Duration;

use common::Server;
use model::{
    BlobHash, BlobObjects, BlobWrite, Seen, StoredObject, create_blob, look_up_blob, store_blob,
};
use store::{
    BlobStore,
    write::{BatchBuilder, BlobOp},
};
use tokio::time::sleep;
use types::blob_hash::BlobHash as V016BlobHash;

use crate::{error::trc_error, failpoint::failpoint, target::V016Target};

const CONTENT_READS: u32 = 4;
const CONTENT_DELAY: Duration = Duration::from_millis(250);

pub(crate) struct SharedObjects<'x>(pub(crate) &'x Server);

pub(crate) async fn read_content<O: BlobObjects>(
    objects: &O,
    hash: &BlobHash,
) -> model::Result<StoredObject> {
    let mut reads = 1;
    loop {
        let read = look_up_blob(objects, hash).await?;
        if matches!(read, StoredObject::Complete(_)) || reads == CONTENT_READS {
            return Ok(read);
        }
        sleep(CONTENT_DELAY.saturating_mul(reads)).await;
        reads += 1;
    }
}

impl BlobObjects for SharedObjects<'_> {
    async fn read(&self, hash: &BlobHash) -> model::Result<Option<Vec<u8>>> {
        self.0
            .blob_store()
            .get_raw_blob(hash.as_bytes())
            .await
            .map_err(trc_error)
    }

    fn decode(&self, hash: &BlobHash, stored: Vec<u8>) -> Option<Vec<u8>> {
        BlobStore::decode_blob(hash.as_bytes(), stored).ok()
    }

    async fn write(&self, hash: &BlobHash, content: &[u8]) -> model::Result<()> {
        failpoint!("blob.write");
        let written = self
            .0
            .blob_store()
            .replace_blob_at_once(hash.as_bytes(), content, self.0.core.email.compression)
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

impl V016Target {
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
                    hash: V016BlobHash(hash.0),
                },
                Vec::new(),
            );
        }
        self.commit(batch).await
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::{Mutex, PoisonError},
    };

    use model::{BlobHash, BlobObjects, StoredObject};

    use super::{CONTENT_READS, read_content};

    const CONTENT: &[u8] = b"Subject: hello\r\n\r\nbody";

    struct Answers(Mutex<VecDeque<Option<&'static [u8]>>>);

    impl BlobObjects for Answers {
        async fn read(&self, _hash: &BlobHash) -> model::Result<Option<Vec<u8>>> {
            let answer = self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front();
            Ok(answer.unwrap_or(Some(CONTENT)).map(<[u8]>::to_vec))
        }

        fn decode(&self, _hash: &BlobHash, stored: Vec<u8>) -> Option<Vec<u8>> {
            Some(stored)
        }

        async fn write(&self, _hash: &BlobHash, _content: &[u8]) -> model::Result<()> {
            panic!("a read never writes");
        }
    }

    // Wrong answers are read again and never returned as the content, however many follow each other.
    #[tokio::test]
    async fn wrong_answers_are_never_used_as_content() {
        let wrong = [&CONTENT[..12], b"<html>503</html>", b""];
        let cases = wrong.into_iter().flat_map(|wrong| {
            (0..=CONTENT_READS).map(move |count| async move {
                let answers = Answers(Mutex::new((0..count).map(|_| Some(wrong)).collect()));
                let read = read_content(&answers, &BlobHash::of(CONTENT)).await;
                let expected = if count < CONTENT_READS {
                    StoredObject::Complete(CONTENT.into())
                } else {
                    StoredObject::Different
                };
                assert_eq!(read, Ok(expected), "{count} wrong answers");
            })
        });
        futures::future::join_all(cases).await;
    }
}
