/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs LLC <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use store::Store;

const SYSTEM_PREFIX: u8 = 0xFF;

fn probe_error(err: trc::Error) -> model::Error {
    model::Error::fatal(format!(
        "cannot list the key prefixes of the FoundationDB cluster: {err}"
    ))
}

pub(crate) async fn foreign_prefix(
    store: &Store,
    is_store_prefix: impl Fn(u8) -> bool,
) -> model::Result<Option<Box<str>>> {
    let Store::FoundationDb(store) = store else {
        return Ok(None);
    };
    let mut from = Vec::with_capacity(1);
    loop {
        let Some(key) = store
            .first_key(&from, &[SYSTEM_PREFIX])
            .await
            .map_err(probe_error)?
        else {
            return Ok(None);
        };
        let Some(&prefix) = key.first() else {
            return Ok(Some("the empty key".into()));
        };
        if !is_store_prefix(prefix) {
            return Ok(Some(format!("keys under the prefix {prefix:#04x}").into()));
        }
        let Some(next) = prefix.checked_add(1).filter(|next| *next < SYSTEM_PREFIX) else {
            return Ok(None);
        };
        from.clear();
        from.push(next);
    }
}
