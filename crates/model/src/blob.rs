/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::future::Future;

use bytes::Bytes;

use crate::{
    error::{Error, Result},
    ids::BlobHash,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobMarkers {
    Complete,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredBlob {
    Readable(Bytes),
    Misread(Bytes),
    Damaged(Bytes),
}

impl StoredBlob {
    pub fn into_content(self) -> Bytes {
        match self {
            StoredBlob::Readable(data) | StoredBlob::Misread(data) | StoredBlob::Damaged(data) => {
                data
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredObject {
    Missing,
    Complete(Bytes),
    Different,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Unknown,
    Missing,
    Complete,
    Different,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobWrite {
    Created,
    Replaced,
    AlreadyStored,
}

pub trait BlobObjects: Sync {
    fn read(&self, hash: &BlobHash) -> impl Future<Output = Result<Option<Vec<u8>>>> + Send;

    fn decode(&self, hash: &BlobHash, stored: Vec<u8>) -> Option<Vec<u8>>;

    fn write(&self, hash: &BlobHash, content: &[u8]) -> impl Future<Output = Result<()>> + Send;
}

pub async fn look_up_blob<O: BlobObjects>(objects: &O, hash: &BlobHash) -> Result<StoredObject> {
    let stored = objects
        .read(hash)
        .await
        .map_err(|err| err.about(format_args!("blob {hash} cannot be read")))?;
    Ok(match stored {
        None => StoredObject::Missing,
        Some(stored) => match objects.decode(hash, stored) {
            Some(content) if hash.matches(&content) => StoredObject::Complete(content.into()),
            _ => StoredObject::Different,
        },
    })
}

pub async fn store_blob<O: BlobObjects>(
    objects: &O,
    hash: &BlobHash,
    content: &[u8],
    seen: Seen,
) -> Result<BlobWrite> {
    let seen = match seen {
        Seen::Unknown => match look_up_blob(objects, hash).await? {
            StoredObject::Missing => Seen::Missing,
            StoredObject::Complete(_) => Seen::Complete,
            StoredObject::Different => Seen::Different,
        },
        seen => seen,
    };
    if seen == Seen::Complete {
        return Ok(BlobWrite::AlreadyStored);
    }
    if !hash.matches(content) {
        return Err(Error::account(format!(
            "refused to write blob {hash}: the content does not match the key"
        )));
    }
    write_blob(objects, hash, content).await?;
    if seen == Seen::Missing {
        return Ok(BlobWrite::Created);
    }
    match look_up_blob(objects, hash).await? {
        StoredObject::Complete(_) => Ok(BlobWrite::Replaced),
        _ => Err(Error::transient(format!(
            "blob {hash} does not read back as it was written"
        ))),
    }
}

pub async fn create_blob<O: BlobObjects>(
    objects: &O,
    hash: &BlobHash,
    content: &[u8],
) -> Result<BlobWrite> {
    match look_up_blob(objects, hash).await? {
        StoredObject::Missing => write_blob(objects, hash, content)
            .await
            .map(|()| BlobWrite::Created),
        _ => Ok(BlobWrite::AlreadyStored),
    }
}

async fn write_blob<O: BlobObjects>(objects: &O, hash: &BlobHash, content: &[u8]) -> Result<()> {
    objects.write(hash, content).await.map_err(|err| {
        err.about(format_args!(
            "blob {hash} ({} bytes) cannot be written",
            content.len()
        ))
    })
}

pub fn damaged_blob_message(hash: &BlobHash) -> String {
    format!(
        "the content of blob {hash} does not match its key, so the stored copy is probably damaged; it was migrated as it could be read"
    )
}

#[derive(Debug, Clone, Default)]
pub struct BlobCache {
    entries: Vec<(BlobHash, Bytes)>,
    damaged: Vec<BlobHash>,
    bytes: u64,
}

impl BlobCache {
    pub fn from_entries(mut entries: Vec<(BlobHash, Bytes)>) -> Self {
        entries.sort_unstable_by_key(|(hash, _)| *hash);
        entries.dedup_by_key(|(hash, _)| *hash);
        let bytes = entries.iter().map(|(_, data)| data.len() as u64).sum();
        BlobCache {
            entries,
            damaged: Vec::new(),
            bytes,
        }
    }

    pub fn with_damaged(mut self, damaged: Vec<BlobHash>) -> Self {
        self.damaged = damaged;
        self
    }

    pub fn is_damaged(&self, hash: &BlobHash) -> bool {
        self.damaged.contains(hash)
    }

    pub fn get(&self, hash: &BlobHash) -> Option<&Bytes> {
        self.entries
            .binary_search_by_key(hash, |(entry, _)| *entry)
            .ok()
            .and_then(|index| self.entries.get(index))
            .map(|(_, data)| data)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn iter(&self) -> impl Iterator<Item = (&BlobHash, &Bytes)> {
        self.entries.iter().map(|(hash, data)| (hash, data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Lookups find every kept blob regardless of insertion order, and duplicates are kept once.
    #[test]
    fn blob_cache_finds_kept_blobs() {
        let blob = |byte: u8| {
            (
                BlobHash([byte; 32]),
                Bytes::from(vec![byte; usize::from(byte)]),
            )
        };
        let cache = BlobCache::from_entries(vec![blob(9), blob(3), blob(7), blob(3)]);
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.bytes(), 19);
        for byte in [3, 7, 9] {
            assert_eq!(cache.get(&BlobHash([byte; 32])), Some(&blob(byte).1));
        }
        assert!(cache.get(&BlobHash([4; 32])).is_none());
        assert!(BlobCache::default().get(&BlobHash([3; 32])).is_none());
    }

    #[derive(Default)]
    struct Objects {
        stored: std::sync::Mutex<Option<Vec<u8>>>,
        writes: std::sync::atomic::AtomicUsize,
        unreadable: bool,
        torn: bool,
    }

    impl Objects {
        fn holding(stored: Option<&[u8]>) -> Self {
            Objects {
                stored: std::sync::Mutex::new(stored.map(<[u8]>::to_vec)),
                ..Default::default()
            }
        }

        fn state(&self) -> (Option<Vec<u8>>, usize) {
            (
                self.stored.lock().expect("lock").clone(),
                self.writes.load(std::sync::atomic::Ordering::SeqCst),
            )
        }
    }

    impl BlobObjects for Objects {
        async fn read(&self, _hash: &BlobHash) -> Result<Option<Vec<u8>>> {
            if self.unreadable {
                return Err(Error::transient("403"));
            }
            Ok(self.stored.lock().expect("lock").clone())
        }

        fn decode(&self, _hash: &BlobHash, stored: Vec<u8>) -> Option<Vec<u8>> {
            (stored != b"undecodable").then_some(stored)
        }

        async fn write(&self, _hash: &BlobHash, content: &[u8]) -> Result<()> {
            self.writes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let content = if self.torn { &[] } else { content };
            *self.stored.lock().expect("lock") = Some(content.to_vec());
            Ok(())
        }
    }

    // The guard writes only content that matches the key, and never over an object it cannot read or that is already right.
    #[test]
    fn blobs_are_written_only_when_needed_and_right() {
        const GOOD: &[u8] = b"content";
        let hash = BlobHash::of(GOOD);
        let store = |objects: &Objects, content: &[u8], seen| {
            ready(store_blob(objects, &hash, content, seen))
        };
        for (stored, outcome, writes) in [
            (None, BlobWrite::Created, 1),
            (Some(GOOD), BlobWrite::AlreadyStored, 0),
            (Some(&b"conte"[..]), BlobWrite::Replaced, 1),
            (Some(&b""[..]), BlobWrite::Replaced, 1),
            (Some(&b"undecodable"[..]), BlobWrite::Replaced, 1),
        ] {
            let objects = Objects::holding(stored);
            assert_eq!(store(&objects, GOOD, Seen::Unknown), Ok(outcome));
            assert_eq!(objects.state(), (Some(GOOD.to_vec()), writes));
        }
        for stored in [None, Some(&b"conte"[..])] {
            let objects = Objects::holding(stored);
            for seen in [Seen::Unknown, Seen::Missing, Seen::Different] {
                assert!(store(&objects, b"error page", seen).is_err());
            }
            assert_eq!(objects.state(), (stored.map(<[u8]>::to_vec), 0));
        }
        let objects = Objects {
            unreadable: true,
            ..Objects::holding(Some(b"conte"))
        };
        assert!(store(&objects, GOOD, Seen::Unknown).is_err());
        assert_eq!(objects.state().1, 0);
        let objects = Objects {
            torn: true,
            ..Objects::holding(Some(b"conte"))
        };
        assert!(store(&objects, GOOD, Seen::Unknown).is_err());
    }

    // An empty blob is right only under the key of the empty content.
    #[test]
    fn empty_objects_are_right_only_for_empty_content() {
        let look = |hash: BlobHash| {
            ready(look_up_blob(&Objects::holding(Some(b"")), &hash)).expect("look up")
        };
        assert_eq!(
            look(BlobHash::of(b"")),
            StoredObject::Complete(Bytes::new())
        );
        assert_eq!(look(BlobHash::of(b"x")), StoredObject::Different);
    }

    fn ready<T>(future: impl Future<Output = T>) -> T {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        match std::pin::pin!(future).poll(&mut context) {
            std::task::Poll::Ready(value) => value,
            std::task::Poll::Pending => panic!("the objects never wait"),
        }
    }
}
