use data_encoding::{BASE64, BASE64_NOPAD, BASE64URL, BASE64URL_NOPAD};
use percent_encoding::percent_decode_str;
use prost::Message;
use sha2::{Digest, Sha256};
use thiserror::Error;
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::{Algorithm, Parameters, Record, RecordError};

#[derive(Debug, Error)]
pub enum MigrationError {
    #[error("Could not read the Google Authenticator export QR code")]
    Invalid,
    #[error("Google Authenticator export version {0} is unsupported")]
    Version(i32),
}

pub struct MigrationBatch {
    pub id: i32,
    pub index: usize,
    pub size: usize,
    /// Compare repeated parts before merging. Never persist or log this value.
    pub fingerprint: Zeroizing<[u8; 32]>,
    pub records: Vec<Record>,
    pub skipped: Vec<SkippedEntry>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SkippedEntry {
    pub name: String,
    pub reason: SkipReason,
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum SkipReason {
    #[error("HOTP is unsupported")]
    Hotp,
    #[error("Unknown OTP type")]
    Type,
    #[error("Unsupported algorithm")]
    Algorithm,
    #[error("Unsupported number of digits")]
    Digits,
    #[error("Unsupported secret length")]
    Secret,
    #[error("Invalid service or account name")]
    Names,
}

// The field numbers match the Google Authenticator migration payload.
#[derive(Message)]
struct Payload {
    #[prost(message, repeated, tag = "1")]
    entries: Vec<OtpParameters>,
    #[prost(int32, tag = "2")]
    version: i32,
    #[prost(int32, tag = "3")]
    batch_size: i32,
    #[prost(int32, tag = "4")]
    batch_index: i32,
    #[prost(int32, tag = "5")]
    batch_id: i32,
}

#[derive(Message, ZeroizeOnDrop)]
struct OtpParameters {
    #[prost(bytes, tag = "1")]
    secret: Vec<u8>,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(string, tag = "3")]
    issuer: String,
    #[prost(int32, tag = "4")]
    algorithm: i32,
    #[prost(int32, tag = "5")]
    digits: i32,
    #[prost(int32, tag = "6")]
    kind: i32,
}

pub fn parse_google_export(uri: &str) -> Result<MigrationBatch, MigrationError> {
    let uri = uri.trim();
    if uri.len() > 8192 || uri.contains('#') {
        return Err(MigrationError::Invalid);
    }
    let (authority, query) = uri.split_once('?').ok_or(MigrationError::Invalid)?;
    if !matches!(
        authority,
        "otpauth-migration://offline" | "otpauth-migration://offline/"
    ) {
        return Err(MigrationError::Invalid);
    }
    let mut values = query
        .split('&')
        .filter_map(|pair| pair.strip_prefix("data="));
    let data = values.next().ok_or(MigrationError::Invalid)?;
    if values.next().is_some() {
        return Err(MigrationError::Invalid);
    }
    // Form decoding would turn an unescaped Base64 '+' into a space.
    let data = Zeroizing::new(percent_decode_str(data).collect::<Vec<_>>());
    let bytes = [BASE64, BASE64_NOPAD, BASE64URL, BASE64URL_NOPAD]
        .iter()
        .find_map(|encoding| encoding.decode(&data).ok())
        .map(Zeroizing::new)
        .ok_or(MigrationError::Invalid)?;
    let payload = Payload::decode(bytes.as_slice()).map_err(|_| MigrationError::Invalid)?;
    if !matches!(payload.version, 0..=2) {
        return Err(MigrationError::Version(payload.version));
    }
    let size = match payload.batch_size {
        0 => 1,
        1..=20_000 => payload.batch_size,
        _ => return Err(MigrationError::Invalid),
    };
    if !(0..size).contains(&payload.batch_index) || payload.entries.is_empty() {
        return Err(MigrationError::Invalid);
    }
    let mut batch = MigrationBatch {
        id: payload.batch_id,
        index: payload.batch_index as usize,
        size: size as usize,
        fingerprint: Zeroizing::new(Sha256::digest(bytes.as_slice()).into()),
        records: Vec::new(),
        skipped: Vec::new(),
    };
    for mut entry in payload.entries {
        match migration_record(&mut entry) {
            Ok(record) => batch.records.push(record),
            Err(reason) => batch.skipped.push(SkippedEntry {
                name: std::mem::take(&mut entry.name),
                reason,
            }),
        }
    }
    Ok(batch)
}

fn migration_record(entry: &mut OtpParameters) -> Result<Record, SkipReason> {
    match entry.kind {
        0 | 2 => {}
        1 => return Err(SkipReason::Hotp),
        _ => return Err(SkipReason::Type),
    }
    let algorithm = match entry.algorithm {
        0 | 1 => Algorithm::Sha1,
        2 => Algorithm::Sha256,
        3 => Algorithm::Sha512,
        _ => return Err(SkipReason::Algorithm),
    };
    let digits = match entry.digits {
        0 | 1 => 6,
        2 => 8,
        _ => return Err(SkipReason::Digits),
    };
    let parameters = Parameters {
        algorithm,
        digits,
        ..Parameters::default()
    };
    let name = entry.name.trim();
    let issuer = entry.issuer.trim();
    let (service, account) = match name.split_once(':') {
        Some((prefix, account)) if issuer.is_empty() || prefix.trim() == issuer => {
            (prefix.trim(), account.trim())
        }
        _ if issuer.is_empty() => (name, name),
        _ => (issuer, name),
    };
    Record::from_secret(
        service,
        account,
        "",
        std::mem::take(&mut entry.secret),
        parameters,
    )
    .map_err(|error| match error {
        RecordError::Secret => SkipReason::Secret,
        _ => SkipReason::Names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_export_version_without_rejecting_older_qr_codes() {
        let mut payload = Payload {
            entries: vec![OtpParameters {
                secret: b"12345678901234567890".to_vec(),
                name: "alice@example.test".into(),
                issuer: "Example".into(),
                kind: 2,
                ..Default::default()
            }],
            batch_size: 1,
            ..Default::default()
        };
        for version in [0, 1, 2, 3] {
            payload.version = version;
            let data = BASE64URL_NOPAD.encode(&payload.encode_to_vec());
            let parsed = parse_google_export(&format!("otpauth-migration://offline?data={data}"));
            if version == 3 {
                assert!(matches!(parsed, Err(MigrationError::Version(3))));
            } else {
                assert_eq!(parsed.unwrap().records[0].code_at(59).as_str(), "287082");
            }
        }
    }
}
