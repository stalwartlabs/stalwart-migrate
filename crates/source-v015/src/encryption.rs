/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::str::from_utf8;

use base64::{Engine, engine::general_purpose::STANDARD};
use registry::{
    schema::structs::{EncryptionAtRest, EncryptionSettings, PublicKey},
    types::{datetime::UTCDateTime, map::Map},
};
use store::rkyv;
use types::id::Id;

const TRAIN_SPAM_FILTER: u64 = 1;
const METHOD_SMIME: u64 = 1 << 1;
const ALGORITHM_AES256: u64 = 1 << 3;
const PEM_LINE: usize = 64;
const DER_SEQUENCE: u8 = 0x30;
const DER_LONG_FORM: u8 = 0x80;

#[derive(Debug, Clone, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
#[rkyv(crate = rkyv)]
pub(crate) struct EncryptionParams {
    pub(crate) certs: Box<[Box<[u8]>]>,
    pub(crate) flags: u64,
}

impl EncryptionParams {
    fn key_text(&self) -> Option<String> {
        let mut text = String::new();
        for cert in &self.certs {
            if self.flags & METHOD_SMIME != 0 {
                let encoded = STANDARD.encode(der_value(cert));
                text.push_str("-----BEGIN CERTIFICATE-----\n");
                for line in encoded.as_bytes().chunks(PEM_LINE) {
                    text.push_str(from_utf8(line).ok()?);
                    text.push('\n');
                }
                text.push_str("-----END CERTIFICATE-----\n");
            } else {
                let cert = from_utf8(cert)
                    .ok()
                    .filter(|cert| cert.trim_start().starts_with("-----BEGIN PGP "))?;
                text.push_str(cert.trim());
                text.push('\n');
            }
        }
        (!text.is_empty()).then_some(text)
    }

    pub(crate) fn convert(&self, account_id: u32) -> Option<(PublicKey, EncryptionAtRest)> {
        let key = PublicKey {
            account_id: Id::from(account_id),
            key: self.key_text()?,
            description: "Encryption at rest".into(),
            created_at: UTCDateTime::from_timestamp(0),
            expires_at: None,
            email_addresses: Map::new(Vec::new()),
        };
        let settings = EncryptionSettings {
            public_key: Id::from(account_id),
            encrypt_on_append: false,
            allow_spam_training: self.flags & TRAIN_SPAM_FILTER != 0,
        };
        let encryption = if self.flags & ALGORITHM_AES256 != 0 {
            EncryptionAtRest::Aes256(settings)
        } else {
            EncryptionAtRest::Aes128(settings)
        };
        Some((key, encryption))
    }
}

fn der_value(data: &[u8]) -> &[u8] {
    der_len(data)
        .and_then(|len| data.get(..len))
        .unwrap_or(data)
}

fn der_len(data: &[u8]) -> Option<usize> {
    let (&tag, rest) = data.split_first()?;
    let (&first, rest) = rest.split_first()?;
    if tag != DER_SEQUENCE {
        return None;
    }
    if first < DER_LONG_FORM {
        return Some(2 + usize::from(first));
    }
    let digits = rest.get(..usize::from(first ^ DER_LONG_FORM))?;
    if digits.is_empty() || digits.len() > size_of::<u32>() {
        return None;
    }
    digits
        .iter()
        .try_fold(0usize, |len, digit| {
            len.checked_mul(256)?.checked_add(usize::from(*digit))
        })?
        .checked_add(2 + digits.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    // v0.15 keeps stray bytes after a certificate, which v1 refuses
    #[test]
    fn certificates_end_at_their_declared_length() {
        let long: Vec<u8> = [&[0x30, 0x82, 0x01, 0x00][..], &[7; 256]].concat();
        let padded = [&long[..], &[1, 2, 3, 4, 5, 6, 7, 8, 9]].concat();
        assert_eq!(der_value(&padded), long);
        assert_eq!(der_value(&long), long);
        assert_eq!(der_value(&[0x30, 2, 1, 2, 9]), [0x30, 2, 1, 2]);
        for kept in [
            &[][..],
            &[0x30],
            &[0x30, 0x80, 1],
            &[0x30, 5, 1],
            &[0x31, 1, 1, 1],
            &[0x30, 0x85, 1, 1, 1, 1, 1],
        ] {
            assert_eq!(der_value(kept), kept);
        }
    }
}
