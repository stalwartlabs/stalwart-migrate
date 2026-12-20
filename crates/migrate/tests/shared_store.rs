/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

#![cfg(feature = "rocks")]

use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

use bytes::Bytes;
use model::{
    BlobHash, BlobWrite, Edition, RegistryKey, RegistryRecord, Seen, Source, StoredBlob,
    StoredObject, Target,
};
use serde_json::{Value, json};
use source_v1::V1Source;
use target_v1::V1Target;
use target_v016::{SharedDeletes, V016Target};

const EDITION: Edition = if cfg!(feature = "enterprise") {
    Edition::Enterprise
} else {
    Edition::Community
};

fn data_store(dir: &Path, name: &str) -> PathBuf {
    let config = dir.join(format!("{name}.json"));
    let path = dir.join(name);
    std::fs::write(
        &config,
        json!({"@type": "RocksDb", "path": path.to_string_lossy()}).to_string(),
    )
    .expect("config");
    config
}

fn blob_store(dir: &Path) -> RegistryRecord {
    RegistryRecord {
        key: RegistryKey::singleton("BlobStore"),
        json: json!({"@type": "FileSystem", "path": dir.join("blobs"), "depth": 1}),
    }
}

async fn v1(dir: &Path, name: &str, email: Value) -> V1Target {
    let target = V1Target::open(target_v1::TargetConfig {
        data_store: data_store(dir, name),
        fdb_txn_bytes: 9_000_000,
    })
    .await
    .expect("open v1");
    target.prepare_store(EDITION).await.expect("prepare v1");
    let outcome = target
        .write_registry(&[
            RegistryRecord {
                key: RegistryKey::new("Domain", 3),
                json: json!({"name": "example.org"}),
            },
            blob_store(dir),
            RegistryRecord {
                key: RegistryKey::new("SymmetricKey", 5),
                json: json!({
                    "description": "blobs",
                    "fingerprint": "abf702291d5b8f9599dc8f0f10259299",
                    "key": {
                        "@type": "Value",
                        "secret": "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="
                    }
                }),
            },
            RegistryRecord {
                key: RegistryKey::singleton("Email"),
                json: email,
            },
        ])
        .await
        .expect("registry");
    assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
    target.start_server().await.expect("start v1");
    target
}

async fn v016(dir: &Path) -> V016Target {
    let target = V016Target::open(target_v016::TargetConfig {
        data_store: data_store(dir, "v016"),
        shared_deletes: SharedDeletes::Forbid,
    })
    .await
    .expect("open v0.16");
    target.prepare_store(EDITION).await.expect("prepare v0.16");
    let outcome = target
        .write_registry(&[blob_store(dir)])
        .await
        .expect("registry");
    assert!(outcome.issues.is_empty(), "{:?}", outcome.issues);
    target.start_server().await.expect("start v0.16");
    target
}

fn blob_files(dir: &Path) -> Vec<(PathBuf, SystemTime, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir.join("blobs"))
        .expect("blobs")
        .flat_map(|folder| std::fs::read_dir(folder.expect("folder").path()).expect("folder"))
        .map(|file| {
            let path = file.expect("file").path();
            let modified = std::fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .expect("modified");
            let content = std::fs::read(&path).expect("read");
            (path, modified, content)
        })
        .collect();
    files.sort();
    files
}

fn contents() -> Vec<Bytes> {
    vec![
        Bytes::new(),
        Bytes::from_static(b"short\0"),
        Bytes::from_static(b"reserved\xa1"),
        Bytes::from("a message that compresses well\r\n".repeat(100)),
    ]
}

// Rollback leaves every shared blob that v0.16 can read untouched, and rewrites the ones v1 stored with zstd or encryption so that both versions read them
#[tokio::test(flavor = "multi_thread")]
async fn rollback_rewrites_only_blobs_that_v016_cannot_read() {
    for (email, marker, rewritten) in [
        (json!({"compressionAlgorithm": "lz4"}), 0xa1, 0),
        (json!({"compressionAlgorithm": "none"}), 0x00, 0),
        (json!({"compressionAlgorithm": "zstd"}), 0xa2, 1),
        (
            json!({"compressionAlgorithm": "lz4", "blobEncryptionKey": "f"}),
            0xb1,
            4,
        ),
        (
            json!({"compressionAlgorithm": "zstd", "blobEncryptionKey": "f"}),
            0xb2,
            4,
        ),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let written = v1(dir.path(), "v1", email.clone()).await;
        for content in contents() {
            let write = written
                .put_blob(&BlobHash::of(&content), content, Seen::Unknown)
                .await
                .expect("store");
            assert_eq!(write, BlobWrite::Created);
        }
        let before = blob_files(dir.path());
        assert!(
            before
                .iter()
                .any(|(_, _, content)| content.last() == Some(&marker)),
            "{email}"
        );
        let rollback = v016(dir.path()).await;
        let mut replaced = 0;
        for content in contents() {
            let hash = BlobHash::of(&content);
            let refused = rollback
                .put_blob(&hash, Bytes::from_static(b"error page"), Seen::Different)
                .await;
            assert!(refused.is_err(), "{email}");
            match rollback
                .put_blob(&hash, content.clone(), Seen::Unknown)
                .await
                .expect("roll back")
            {
                BlobWrite::AlreadyStored => {}
                BlobWrite::Replaced => replaced += 1,
                BlobWrite::Created => panic!("{email}: a stored blob counted as missing"),
            }
            for stored in [
                rollback.look_up_blob(&hash).await.expect("v0.16"),
                written.look_up_blob(&hash).await.expect("v1"),
            ] {
                assert_eq!(stored, StoredObject::Complete(content.clone()), "{email}");
            }
        }
        assert_eq!(replaced, rewritten, "{email}");
        if rewritten == 0 {
            assert_eq!(blob_files(dir.path()), before, "{email}");
        }
    }
}

// Rollback reads every blob of a shared store whole whatever its last byte, with and without a marker, and changes only the ones v0.16 misreads
#[tokio::test(flavor = "multi_thread")]
async fn rollback_keeps_every_last_byte() {
    for marked in [false, true] {
        let dir = tempfile::tempdir().expect("tempdir");
        let written = v1(dir.path(), "v1", json!({"compressionAlgorithm": "none"})).await;
        let contents: Vec<Bytes> = (0x00..=0xff)
            .map(|last| {
                [b"a file without a marker".as_slice(), &[last]]
                    .concat()
                    .into()
            })
            .collect();
        for content in &contents {
            written
                .put_blob(&BlobHash::of(content), content.clone(), Seen::Unknown)
                .await
                .expect("store");
        }
        if !marked {
            for (path, _, mut stored) in blob_files(dir.path()) {
                assert_eq!(stored.pop(), Some(0));
                std::fs::write(path, stored).expect("remove the marker");
            }
        }
        let before = blob_files(dir.path());
        let source = V1Source::open(
            source_v1::SourceConfig::from_file(dir.path().join("v1.json")).expect("config"),
        )
        .await
        .expect("open source");
        let rollback = v016(dir.path()).await;
        for content in &contents {
            let hash = BlobHash::of(content);
            let last = content.last().copied().unwrap_or_default();
            let read = source
                .read_stored_blob(&hash)
                .await
                .expect("read")
                .map(StoredBlob::into_content);
            assert_eq!(read.as_ref(), Some(content), "{marked} {last:02x}");
            let write = rollback
                .put_blob(&hash, content.clone(), Seen::Unknown)
                .await
                .expect("roll back");
            let expected = if !marked && matches!(last, 0x00 | 0xa1) {
                BlobWrite::Replaced
            } else {
                BlobWrite::AlreadyStored
            };
            assert_eq!(write, expected, "{marked} {last:02x}");
            assert_eq!(
                rollback.look_up_blob(&hash).await.expect("v0.16"),
                StoredObject::Complete(content.clone()),
                "{marked} {last:02x}"
            );
        }
        let changed = blob_files(dir.path())
            .iter()
            .zip(&before)
            .filter(|(after, before)| after != before)
            .count();
        assert_eq!(changed, if marked { 0 } else { 2 });
    }
}

// Blobs that the final run rewrites are readable for v1 with every setting for new blobs
#[tokio::test(flavor = "multi_thread")]
async fn rewritten_blobs_are_readable_with_every_setting() {
    for email in [
        json!({"compressionAlgorithm": "zstd"}),
        json!({"compressionAlgorithm": "zstd", "blobEncryptionKey": "f"}),
        json!({"compressionAlgorithm": "none", "blobEncryptionKey": "f"}),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = v1(dir.path(), "v1", email.clone()).await;
        for content in contents() {
            let hash = BlobHash::of(&content);
            target
                .put_blob(&hash, content.clone(), Seen::Unknown)
                .await
                .expect("store");
        }
        for (path, ..) in blob_files(dir.path()) {
            std::fs::write(&path, b"cut").expect("damage");
        }
        for content in contents() {
            let hash = BlobHash::of(&content);
            target
                .replace_blob(&hash, content.clone())
                .await
                .expect("rewrite");
            assert_eq!(
                target.look_up_blob(&hash).await.expect("look up"),
                StoredObject::Complete(content),
                "{email}"
            );
        }
    }
}

// A shared file is replaced only when its content is wrong, and never from content that does not match, through a dangling link, or when it cannot be read
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn shared_files_are_replaced_only_when_needed_and_possible() {
    const DATA: &[u8] = b"a blob of the shared store";
    async fn check<T: Target>(dir: &Path, target: T) {
        let hash = BlobHash::of(DATA);
        let put = async |data: &'static [u8], seen| {
            target.put_blob(&hash, Bytes::from_static(data), seen).await
        };
        assert_eq!(
            put(DATA, Seen::Unknown).await.expect("create"),
            BlobWrite::Created
        );
        let files = blob_files(dir);
        let [(file, ..)] = files.as_slice() else {
            panic!("one blob expected: {files:?}");
        };
        assert_eq!(
            put(DATA, Seen::Unknown).await.expect("keep"),
            BlobWrite::AlreadyStored
        );
        assert_eq!(blob_files(dir), files);
        let stored = std::fs::read(file).expect("stored");
        let mut wrong = stored.clone();
        wrong.iter_mut().for_each(|byte| *byte = 0);
        for damaged in [b"".as_slice(), &stored[..9], &wrong] {
            std::fs::write(file, damaged).expect("damage");
            for seen in [Seen::Unknown, Seen::Missing, Seen::Different] {
                assert!(put(b"error page", seen).await.is_err());
            }
            assert_eq!(std::fs::read(file).expect("kept"), damaged);
            assert_eq!(
                put(DATA, Seen::Unknown).await.expect("repair"),
                BlobWrite::Replaced
            );
            assert_eq!(std::fs::read(file).expect("repaired"), stored);
            assert_eq!(blob_files(dir).len(), 1);
        }
        let elsewhere = dir.join("elsewhere");
        std::fs::remove_file(file).expect("remove");
        std::os::unix::fs::symlink(&elsewhere, file).expect("link");
        assert!(put(DATA, Seen::Unknown).await.is_err());
        assert!(!elsewhere.exists());
        std::fs::remove_file(file).expect("remove");
        std::fs::create_dir(file).expect("directory");
        assert!(put(DATA, Seen::Unknown).await.is_err());
        assert!(file.is_dir());
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let target = v1(dir.path(), "v1", json!({})).await;
    check(dir.path(), target).await;
    let dir = tempfile::tempdir().expect("tempdir");
    let target = v016(dir.path()).await;
    check(dir.path(), target).await;
}
