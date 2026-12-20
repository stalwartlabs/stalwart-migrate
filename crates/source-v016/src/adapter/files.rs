/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::{
    borrow::Cow,
    sync::{Arc, PoisonError, RwLock},
};

use model::{
    Changes, Collection, FileNodeRecord, Issue, IssueKind, RecordBatch, RecordPage, Severity,
    Subject, decoded_file_name,
};
use rustc_hash::{FxHashMap, FxHashSet};
use store::Store;

use super::records;

const INDEX_PAGE: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
enum FileName {
    Decoded(Box<str>),
    Taken,
}

#[derive(Debug, Default)]
struct FileNames(FxHashMap<u32, FileName>);

struct StoredName {
    document_id: u32,
    parent_id: Option<u32>,
    name: Box<str>,
}

#[derive(Default)]
pub(super) struct FileNameIndex(RwLock<FxHashMap<u32, Arc<FileNames>>>);

impl FileNames {
    fn resolve(files: &[StoredName]) -> Self {
        let mut taken: FxHashSet<(Option<u32>, Cow<'_, str>)> = files
            .iter()
            .map(|file| (file.parent_id, Cow::Borrowed(&*file.name)))
            .collect();
        FileNames(
            files
                .iter()
                .filter_map(|file| {
                    let decoded = decoded_file_name(&file.name)?;
                    let name = if taken.insert((file.parent_id, Cow::Owned(decoded.clone()))) {
                        FileName::Decoded(decoded.into_boxed_str())
                    } else {
                        FileName::Taken
                    };
                    Some((file.document_id, name))
                })
                .collect(),
        )
    }

    fn apply(&self, files: &mut [FileNodeRecord], issues: &mut Vec<Issue>) {
        for file in files {
            match self.0.get(&file.document_id) {
                Some(FileName::Decoded(name)) => file.name = name.to_string(),
                Some(FileName::Taken) => issues.push(Issue::new(
                    Severity::Warning,
                    IssueKind::Changed,
                    Subject::Document {
                        collection: Collection::FileNode,
                        document_id: file.document_id,
                    },
                    format!(
                        "the file name {:?} stays percent-encoded in v1, because another file in the same folder has the decoded name",
                        file.name
                    ),
                )),
                None => {}
            }
        }
    }
}

impl FileNameIndex {
    pub(super) fn clear(&self) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub(super) async fn decode(
        &self,
        data: &Store,
        account_id: u32,
        page: &mut RecordPage,
    ) -> model::Result<()> {
        let RecordBatch::FileNode(files) = &mut page.batch else {
            return Ok(());
        };
        if files
            .iter()
            .all(|file| decoded_file_name(&file.name).is_none())
        {
            return Ok(());
        }
        let cached = self
            .0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&account_id)
            .cloned();
        let names = match cached {
            Some(names) => names,
            None => self.load(data, account_id).await?,
        };
        names.apply(files, &mut page.issues);
        Ok(())
    }

    pub(super) async fn extend_changes(
        &self,
        data: &Store,
        account_id: u32,
        changes: &mut Changes,
    ) -> model::Result<()> {
        if let Changes::Delta(changes) = changes
            && !(changes.inserted.is_empty()
                && changes.updated.is_empty()
                && changes.deleted.is_empty())
        {
            let names = self.load(data, account_id).await?;
            changes.updated.extend(
                names
                    .0
                    .keys()
                    .copied()
                    .filter(|id| !changes.deleted.contains(*id)),
            );
        }
        Ok(())
    }

    async fn load(&self, data: &Store, account_id: u32) -> model::Result<Arc<FileNames>> {
        let mut files = Vec::new();
        let mut after = None;
        loop {
            let page =
                records::scan(data, account_id, Collection::FileNode, after, INDEX_PAGE).await?;
            if let RecordBatch::FileNode(records) = page.batch {
                files.extend(records.into_iter().map(|record| StoredName {
                    document_id: record.document_id,
                    parent_id: record.parent_id,
                    name: record.name.into_boxed_str(),
                }));
            }
            after = page.last_scanned;
            if after.is_none() {
                break;
            }
        }
        files.sort_unstable_by_key(|file| file.document_id);
        let names = Arc::new(FileNames::resolve(&files));
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(account_id, names.clone());
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A decoded name never equals a stored name or an earlier decoded name of the same folder
    #[test]
    fn colliding_names_stay_encoded() {
        let files: Vec<StoredName> = [
            (1, None, "a%20b"),
            (2, None, "a b"),
            (3, None, "ca%73e"),
            (4, None, "c%61se"),
            (5, Some(9), "a%20b"),
            (6, None, "x%2520y"),
            (7, None, "x%20y"),
        ]
        .into_iter()
        .map(|(document_id, parent_id, name)| StoredName {
            document_id,
            parent_id,
            name: name.into(),
        })
        .collect();
        let names = FileNames::resolve(&files);
        let decoded = |name: &str| Some(FileName::Decoded(name.into()));
        for (id, expected) in [
            (1, Some(FileName::Taken)),
            (2, None),
            (3, decoded("case")),
            (4, Some(FileName::Taken)),
            (5, decoded("a b")),
            (6, Some(FileName::Taken)),
            (7, decoded("x y")),
        ] {
            assert_eq!(names.0.get(&id).cloned(), expected, "{id}");
        }
    }
}
