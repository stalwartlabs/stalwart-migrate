/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use crate::BlobStore;
use registry::schema::structs;
use std::{
    fs::Metadata,
    io::{ErrorKind, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::{
    fs::{self, File, OpenOptions},
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::Mutex,
};
use utils::codec::base32_custom::Base32Writer;

pub struct FsStore {
    path: PathBuf,
    hash_levels: usize,
    written: AtomicU64,
    synced: Mutex<u64>,
    devices: std::sync::Mutex<Vec<(u64, PathBuf)>>,
}

impl FsStore {
    pub async fn open(config: structs::FileSystemStore) -> Result<BlobStore, String> {
        let path = PathBuf::from(&config.path);
        if !path.exists() {
            fs::create_dir_all(&path)
                .await
                .map_err(|e| format!("Failed to create directory: {e}"))?;
        }

        Ok(BlobStore::Fs(Arc::new(FsStore {
            path,
            hash_levels: std::cmp::min(config.depth as usize, 5),
            written: AtomicU64::new(1),
            synced: Mutex::new(0),
            devices: std::sync::Mutex::new(Vec::new()),
        })))
    }

    pub(crate) async fn get_blob(
        &self,
        key: &[u8],
        range: Range<usize>,
    ) -> trc::Result<Option<Vec<u8>>> {
        let blob_path = self.build_path(key);
        let blob_size = match fs::metadata(&blob_path).await {
            Ok(m) => m.len() as usize,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(into_error(err)),
        };
        let mut blob = File::open(&blob_path).await.map_err(into_error)?;

        Ok(Some(if range.start != 0 || range.end != usize::MAX {
            let from_offset = if range.start < blob_size {
                range.start
            } else {
                0
            };
            let mut buf = vec![0; (std::cmp::min(range.end, blob_size) - from_offset) as usize];

            if from_offset > 0 {
                blob.seek(SeekFrom::Start(from_offset as u64))
                    .await
                    .map_err(into_error)?;
            }
            blob.read_exact(&mut buf).await.map_err(into_error)?;
            buf
        } else {
            let mut buf = Vec::with_capacity(blob_size as usize);
            blob.read_to_end(&mut buf).await.map_err(into_error)?;
            buf
        }))
    }

    pub(crate) async fn put_blob(&self, key: &[u8], data: &[u8]) -> trc::Result<()> {
        let blob_path = self.build_path(key);

        match fs::metadata(&blob_path).await {
            Ok(m) if m.len() as usize == data.len() => Ok(()),
            _ => self.replace_blob(key, data).await,
        }
    }

    pub(crate) async fn replace_blob(&self, key: &[u8], data: &[u8]) -> trc::Result<()> {
        let (blob_path, original) = resolve(self.build_path(key)).await.map_err(into_error)?;
        let durability = if original.is_some() || !cfg!(unix) {
            Durability::Synced
        } else {
            Durability::Buffered
        };
        write_file(&blob_path, original, data, durability)
            .await
            .map_err(into_error)?;
        if durability == Durability::Buffered {
            self.note_device(&blob_path).await.map_err(into_error)?;
            self.written.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }

    #[cfg(unix)]
    async fn note_device(&self, blob_path: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::MetadataExt;

        let Some(directory) = blob_path.parent() else {
            return Ok(());
        };
        let device = fs::metadata(directory).await?.dev();
        let mut devices = self
            .devices
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !devices.iter().any(|(known, _)| *known == device) {
            devices.push((device, directory.to_path_buf()));
        }
        Ok(())
    }

    #[cfg(not(unix))]
    async fn note_device(&self, _blob_path: &Path) -> std::io::Result<()> {
        Ok(())
    }

    pub(crate) async fn sync(&self) -> trc::Result<()> {
        let needed = self.written.load(Ordering::SeqCst);
        let mut synced = self.synced.lock().await;
        if *synced >= needed {
            return Ok(());
        }
        let written = self.written.load(Ordering::SeqCst);
        let mut directories = vec![self.path.clone()];
        directories.extend(
            self.devices
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .map(|(_, directory)| directory.clone()),
        );
        for directory in directories {
            let directory = File::open(&directory)
                .await
                .map_err(into_error)?
                .into_std()
                .await;
            tokio::task::spawn_blocking(move || sync_file_system(&directory))
                .await
                .map_err(std::io::Error::other)
                .flatten()
                .map_err(into_error)?;
        }
        *synced = written;
        Ok(())
    }

    pub(crate) async fn delete_blob(&self, key: &[u8]) -> trc::Result<bool> {
        let blob_path = self.build_path(key);
        if fs::metadata(&blob_path).await.is_ok() {
            fs::remove_file(&blob_path).await.map_err(into_error)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn build_path(&self, key: &[u8]) -> PathBuf {
        let mut path = self.path.clone();

        for byte in key.iter().take(self.hash_levels) {
            path.push(format!("{:x}", byte));
        }
        path.push(Base32Writer::from_bytes(key).finalize());
        path
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Durability {
    Buffered,
    Synced,
}

async fn resolve(path: PathBuf) -> std::io::Result<(PathBuf, Option<Metadata>)> {
    match fs::canonicalize(&path).await {
        Err(err) if err.kind() == ErrorKind::NotFound => {
            if fs::symlink_metadata(&path).await.is_ok() {
                Err(std::io::Error::other(format!(
                    "{} is a symbolic link to a file that does not exist",
                    path.display()
                )))
            } else {
                Ok((path, None))
            }
        }
        resolved => {
            let path = resolved?;
            let metadata = fs::metadata(&path).await?;
            Ok((path, Some(metadata)))
        }
    }
}

async fn write_file(
    blob_path: &Path,
    original: Option<Metadata>,
    data: &[u8],
    durability: Durability,
) -> std::io::Result<()> {
    let mut tmp_path = blob_path.as_os_str().to_owned();
    tmp_path.push(format!(".{:x}.tmp", rand::random::<u64>()));
    let tmp_path = PathBuf::from(tmp_path);
    let result = async {
        if let Some(directory) = blob_path.parent() {
            fs::create_dir_all(directory).await?;
        }
        let mut blob_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .await?;
        #[cfg(unix)]
        if let Some(original) = original {
            keep_owner_and_mode(&blob_file, &original).await?;
        }
        blob_file.write_all(data).await?;
        blob_file.flush().await?;
        if durability == Durability::Synced {
            blob_file.sync_all().await?;
        }
        if !holds(&mut blob_file, data).await? {
            return Err(std::io::Error::other(
                "the temporary file does not hold the data that was written to it",
            ));
        }
        fs::rename(&tmp_path, blob_path).await?;
        #[cfg(unix)]
        if durability == Durability::Synced
            && let Some(directory) = blob_path.parent()
        {
            sync_directory(directory).await?;
        }
        Ok(())
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path).await;
    }
    result
}

async fn holds(file: &mut File, data: &[u8]) -> std::io::Result<bool> {
    let mut stored = Vec::with_capacity(data.len().saturating_add(1));
    file.rewind().await?;
    file.read_to_end(&mut stored).await?;
    Ok(stored == data)
}

#[cfg(target_os = "linux")]
fn sync_file_system(directory: &std::fs::File) -> std::io::Result<()> {
    rustix::fs::syncfs(directory).map_err(Into::into)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn sync_file_system(_directory: &std::fs::File) -> std::io::Result<()> {
    rustix::fs::sync();
    Ok(())
}

#[cfg(not(unix))]
fn sync_file_system(_directory: &std::fs::File) -> std::io::Result<()> {
    Ok(())
}

#[cfg(unix)]
async fn keep_owner_and_mode(file: &File, original: &Metadata) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, fchown};

    let created = file.metadata().await?;
    if (created.uid(), created.gid()) != (original.uid(), original.gid()) {
        fchown(file, Some(original.uid()), Some(original.gid()))?;
    }
    file.set_permissions(original.permissions()).await
}

#[cfg(unix)]
async fn sync_directory(path: &Path) -> std::io::Result<()> {
    match File::open(path).await?.sync_all().await {
        Err(err) if matches!(err.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => {
            Ok(())
        }
        result => result,
    }
}

fn into_error(err: std::io::Error) -> trc::Error {
    trc::StoreEvent::FilesystemError.reason(err)
}
