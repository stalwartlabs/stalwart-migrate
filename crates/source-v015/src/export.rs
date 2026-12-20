/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::{fmt, path::Path};

use registry::schema::structs::BlobStore;
use rustc_hash::FxHashMap;
use serde_json::{Deserializer, Map, Value};
use utils::sanitize_domain;

const KIND: &str = "@type";
const OBJECT: &str = "object";
const VALUE: &str = "value";
const DOMAIN_ID: &str = "domainId";
const TENANT_ID: &str = "memberTenantId";

/// What a `migrate_v016.py convert` export contributes to a v0.15 migration.
#[derive(Debug, Default, Clone)]
pub struct Export {
    pub blob_store: Option<BlobStore>,
    pub hostname: Option<Box<str>>,
    pub(crate) dkim: Vec<DkimKey>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DkimKey {
    pub(crate) domain: Box<str>,
    pub(crate) selector: Box<str>,
    pub(crate) json: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportError(pub Box<str>);

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExportError {}

pub(crate) fn error(message: impl Into<Box<str>>) -> ExportError {
    ExportError(message.into())
}

pub(crate) const NO_BLOB_STORE: &str = "a v0.15 store does not record where its blobs are; pass --v015-export with the output of `migrate_v016.py convert`, or --v015-blob-store with a file that defines the blob store ({\"@type\": \"Default\"} when the blobs are in the data store)";

impl Export {
    pub fn from_file(path: &Path) -> Result<Self, ExportError> {
        let contents = std::fs::read(path)
            .map_err(|err| error(format!("cannot read {}: {err}", path.display())))?;
        let operations = read_operations(&contents)
            .map_err(|err| error(format!("cannot parse {}: {err}", path.display())))?;
        Self::parse(operations)
            .map_err(|err| error(format!("cannot use {}: {err}", path.display())))
    }

    pub(crate) fn blob_store_from_file(path: &Path) -> Result<BlobStore, ExportError> {
        let contents = std::fs::read(path)
            .map_err(|err| error(format!("cannot read {}: {err}", path.display())))?;
        serde_json::from_slice(&contents)
            .map_err(|err| error(format!("cannot parse {}: {err}", path.display())))
    }

    pub fn dkim_keys(&self) -> usize {
        self.dkim.len()
    }

    fn parse(operations: Vec<Value>) -> Result<Self, ExportError> {
        if operations.is_empty() {
            return Err(error(
                "it does not contain the operations that migrate_v016.py convert writes",
            ));
        }
        let mut export = Export::default();
        let mut domains: FxHashMap<String, Box<str>> = FxHashMap::default();
        let mut signatures = Vec::new();
        for mut operation in operations {
            let value = operation.get_mut(VALUE).map(Value::take);
            let object = operation
                .get(OBJECT)
                .and_then(Value::as_str)
                .unwrap_or_default();
            let Some(value) = value else {
                return Err(error("an operation has no value"));
            };
            hashify::fnc_map!(object.as_bytes(),
                "Domain" => {
                    for (reference, domain) in records(value)? {
                        let name = domain
                            .get("name")
                            .and_then(Value::as_str)
                            .and_then(sanitize_domain);
                        if let Some(name) = name {
                            domains.insert(format!("#{reference}"), name.into_boxed_str());
                        }
                    }
                },
                "DkimSignature" => { signatures.extend(records(value)?); },
                "BlobStore" => {
                    let blob_store = serde_json::from_value(value)
                        .map_err(|err| error(format!("invalid blob store: {err}")))?;
                    export.blob_store = Some(blob_store);
                },
                "SystemSettings" => {
                    export.hostname = value
                        .get("defaultHostname")
                        .and_then(Value::as_str)
                        .filter(|hostname| !hostname.is_empty())
                        .map(Box::from);
                },
                _ => {}
            );
        }
        for (reference, signature) in signatures {
            let Value::Object(mut json) = signature else {
                return Err(error(format!(
                    "DKIM signature {reference} is not an object"
                )));
            };
            json.remove(TENANT_ID);
            let domain = json
                .remove(DOMAIN_ID)
                .as_ref()
                .and_then(Value::as_str)
                .and_then(|id| domains.get(id))
                .cloned()
                .ok_or_else(|| {
                    error(format!(
                        "DKIM signature {reference} names a domain that the export does not contain"
                    ))
                })?;
            let selector = json
                .get("selector")
                .and_then(Value::as_str)
                .map(Box::from)
                .ok_or_else(|| error(format!("DKIM signature {reference} has no selector")))?;
            if !json.contains_key(KIND) {
                return Err(error(format!(
                    "DKIM signature {reference} has no algorithm"
                )));
            }
            export.dkim.push(DkimKey {
                domain,
                selector,
                json,
            });
        }
        Ok(export)
    }
}

fn read_operations(contents: &[u8]) -> serde_json::Result<Vec<Value>> {
    let mut operations = Vec::new();
    for value in Deserializer::from_slice(contents).into_iter() {
        match value? {
            Value::Array(list) => operations.extend(list),
            operation => operations.push(operation),
        }
    }
    Ok(operations)
}

fn records(value: Value) -> Result<Map<String, Value>, ExportError> {
    match value {
        Value::Object(records) => Ok(records),
        _ => Err(error("a create operation does not hold a set of records")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn signature(domain: &str) -> Value {
        json!({"@type": "create", "object": "DkimSignature", "value": {
            "dkim-0": {"@type": "Dkim1Ed25519Sha256", "domainId": domain, "memberTenantId": "#tenant-0",
                       "selector": "s1", "privateKey": {"@type": "Text", "secret": "x"}}
        }})
    }

    // Both forms of the export (an array, or one operation per line) give the blob store, the host name and DKIM keys bound to domain names
    #[test]
    fn reads_a_settings_export() {
        let operations = json!([
            {"@type": "create", "object": "Domain", "value": {"domain-0": {"name": "Example.org"}}},
            {"@type": "update", "object": "BlobStore", "value": {"@type": "Default"}},
            {"@type": "update", "object": "SystemSettings", "value": {"defaultHostname": "mx.example.org"}},
            {"@type": "create", "object": "Account", "value": {"account-0": {"name": "ignored"}}},
            signature("#domain-0"),
        ]);
        let lines: String = operations
            .as_array()
            .into_iter()
            .flatten()
            .map(|operation| format!("{operation}\n"))
            .collect();
        for contents in [operations.to_string(), lines] {
            let operations = read_operations(contents.as_bytes()).expect("operations");
            assert_settings(&Export::parse(operations).expect("export"));
        }
    }

    fn assert_settings(export: &Export) {
        assert_eq!(export.blob_store, Some(BlobStore::Default));
        assert_eq!(export.hostname.as_deref(), Some("mx.example.org"));
        let [key] = export.dkim.as_slice() else {
            panic!("{:?}", export.dkim);
        };
        assert_eq!((&*key.domain, &*key.selector), ("example.org", "s1"));
        assert!(!key.json.contains_key(DOMAIN_ID) && !key.json.contains_key(TENANT_ID));
    }

    // A file that is not an export, or whose keys cannot be placed, is refused
    #[test]
    fn refuses_unusable_exports() {
        for value in [
            json!([]),
            json!({"@type": "Default"}),
            json!([{"object": "Domain"}]),
            json!([signature("#domain-9")]),
            json!([{"object": "BlobStore", "value": {"@type": "Nothing"}}]),
        ] {
            let operations = read_operations(value.to_string().as_bytes()).expect("operations");
            assert!(Export::parse(operations).is_err(), "{value}");
        }
    }
}
