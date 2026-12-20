/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::{borrow::Cow, fmt::Write};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// The name a WebDAV client meant when v0.15 or v0.16 stored `name` as it appeared in the request
/// path, or `None` when `name` is already that name.
///
/// Bytes that are not UTF-8 stay escaped, as in v1.
pub fn decoded_file_name(name: &str) -> Option<String> {
    if !name.bytes().all(|byte| byte.is_ascii_graphic()) {
        return None;
    }
    let Cow::Owned(bytes) = Cow::from(percent_decode_str(name)) else {
        return None;
    };
    let mut decoded = String::with_capacity(name.len());
    for chunk in bytes.utf8_chunks() {
        decoded.push_str(chunk.valid());
        for byte in chunk.invalid() {
            let _ = write!(decoded, "%{byte:02X}");
        }
    }
    (decoded != name
        && !matches!(decoded.as_str(), "." | "..")
        && !decoded.contains(|ch: char| ch == '/' || ch.is_control()))
    .then_some(decoded)
}

/// The form in which v0.16 serves the v1 file `name` under its own name over WebDAV.
///
/// v0.16 takes a stored name that looks percent-encoded for an encoded one, so only such names
/// need another level of encoding.
pub fn encoded_file_name(name: &str) -> Cow<'_, str> {
    if decoded_file_name(name).is_some() {
        utf8_percent_encode(name, UNRESERVED).into()
    } else {
        Cow::Borrowed(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Decodes the names stored as they appeared in a request, and keeps every other name
    #[test]
    fn decodes_file_names() {
        for (stored, expected) in [
            ("My%20File.txt", Some("My File.txt")),
            ("n%C3%B6te.txt", Some("n\u{f6}te.txt")),
            ("100%25.txt", Some("100%.txt")),
            ("a%20{b}", Some("a {b}")),
            ("latin%f6%20x", Some("latin%F6 x")),
            ("n\u{f6}te.txt", None),
            ("100%25 x", None),
            ("100%.txt", None),
            ("plain.txt", None),
            ("latin%F6.txt", None),
            ("a%2Fb", None),
            ("%2E%2E", None),
            ("nul%00", None),
        ] {
            assert_eq!(decoded_file_name(stored).as_deref(), expected, "{stored}");
        }
    }

    // Every v1 name survives being written to v0.16 and read back
    #[test]
    fn encoded_names_decode_to_themselves() {
        for (name, stored) in [
            ("My File.txt", "My File.txt"),
            ("100%.txt", "100%.txt"),
            ("a%20b", "a%2520b"),
            ("a%20{b}", "a%2520%7Bb%7D"),
            ("a%2520b", "a%252520b"),
            ("latin%F6.txt", "latin%F6.txt"),
            ("latin%f6", "latin%25f6"),
            ("a%2Fb", "a%2Fb"),
        ] {
            let encoded = encoded_file_name(name);
            assert_eq!(encoded, stored);
            let read = decoded_file_name(&encoded);
            assert_eq!(read.as_deref().unwrap_or(&encoded), name);
        }
    }
}
