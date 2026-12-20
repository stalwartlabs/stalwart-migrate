/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::fmt::Write;

use serde_json::Value;
use state::ContentHash;

const LOGIN_PROPERTIES: [&str; 2] = ["authUsername", "authSecret"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionHash {
    hash: String,
    with_login: String,
}

impl DefinitionHash {
    pub fn of(mut definition: Value) -> Self {
        let with_login = hex_hash(&definition);
        remove_login(&mut definition);
        DefinitionHash {
            hash: hex_hash(&definition),
            with_login,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.hash
    }

    pub fn matches(&self, recorded: &str) -> bool {
        recorded == self.hash || recorded == self.with_login
    }
}

fn hex_hash(definition: &Value) -> String {
    ContentHash::of(definition.to_string().as_bytes())
        .as_bytes()
        .iter()
        .fold(String::with_capacity(32), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

fn remove_login(definition: &mut Value) {
    match definition {
        Value::Object(properties) => {
            for name in LOGIN_PROPERTIES {
                properties.remove(name);
            }
            properties.values_mut().for_each(remove_login);
        }
        Value::Array(values) => values.iter_mut().for_each(remove_login),
        _ => {}
    }
}

pub(crate) fn other_definition(what: &str) -> String {
    format!(
        "the {what} store definition differs from the one recorded in the state database; only the user name and password may change, and a state directory written by version 1.1.0 or earlier needs one run with the old ones first"
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn postgres(host: &str, database: &str, user: &str, secret: &str) -> Value {
        let login = json!({"@type": "Value", "secret": secret});
        json!({
            "@type": "PostgreSql",
            "host": host,
            "database": database,
            "authUsername": user,
            "authSecret": login,
            "readReplicas": {"0": {"host": "replica", "authUsername": user, "authSecret": login}},
        })
    }

    // Another login is the same store, another host, database or replica is not
    #[test]
    fn logins_do_not_identify_a_store() {
        let recorded = DefinitionHash::of(postgres("db", "mail", "admin", "a"));
        let read_only = DefinitionHash::of(postgres("db", "mail", "reader", "b"));
        assert!(read_only.matches(recorded.as_str()));
        let mut replica = postgres("db", "mail", "admin", "a");
        replica["readReplicas"]["0"]["host"] = json!("other");
        for other in [
            postgres("db2", "mail", "admin", "a"),
            postgres("db", "mail2", "admin", "a"),
            replica,
        ] {
            assert!(!DefinitionHash::of(other).matches(recorded.as_str()));
        }
    }

    // Version 1.1.0 recorded the hash of the whole definition, which is accepted with the same login only
    #[test]
    fn hashes_of_earlier_versions_are_accepted() {
        let whole = postgres("db", "mail", "admin", "a");
        let recorded = hex_hash(&whole);
        let same = DefinitionHash::of(whole);
        assert!(same.matches(&recorded));
        assert_ne!(same.as_str(), recorded);
        assert!(!DefinitionHash::of(postgres("db", "mail", "reader", "b")).matches(&recorded));

        let rocks = json!({"@type": "RocksDb", "path": "/data"});
        assert_eq!(DefinitionHash::of(rocks.clone()).as_str(), hex_hash(&rocks));
    }
}
