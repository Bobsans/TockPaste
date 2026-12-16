use std::time::{SystemTime, UNIX_EPOCH};

use data_encoding::{BASE32, BASE32_NOPAD};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use totp_rs::TOTP;
use url::Url;
use zeroize::{ZeroizeOnDrop, Zeroizing};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Algorithm {
    #[default]
    Sha1,
    Sha256,
    Sha512,
}

impl Algorithm {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sha1 => "SHA-1",
            Self::Sha256 => "SHA-256",
            Self::Sha512 => "SHA-512",
        }
    }

    fn parse(value: &str) -> Result<Self, RecordError> {
        match value.to_ascii_uppercase().as_str() {
            "SHA1" | "SHA-1" => Ok(Self::Sha1),
            "SHA256" | "SHA-256" => Ok(Self::Sha256),
            "SHA512" | "SHA-512" => Ok(Self::Sha512),
            _ => Err(RecordError::Parameters),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameters {
    pub algorithm: Algorithm,
    pub digits: u8,
    pub period: u64,
}

impl Default for Parameters {
    fn default() -> Self {
        Self {
            algorithm: Algorithm::Sha1,
            digits: 6,
            period: 30,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, ZeroizeOnDrop)]
#[serde(try_from = "StoredRecord")]
pub struct Record {
    service: String,
    account: String,
    title: String,
    secret: Vec<u8>,
    #[zeroize(skip)]
    parameters: Parameters,
}

#[derive(ZeroizeOnDrop)]
pub(crate) struct RecordFields {
    service: Option<String>,
    account: Option<String>,
    title: Option<String>,
    #[zeroize(skip)]
    parameters: Parameters,
}

// This type can hold unchecked file data, but cannot issue a code.
#[derive(Deserialize, ZeroizeOnDrop)]
pub(crate) struct StoredRecord {
    service: String,
    account: String,
    title: String,
    secret: Vec<u8>,
    #[zeroize(skip)]
    parameters: Parameters,
}

impl TryFrom<StoredRecord> for Record {
    type Error = RecordError;

    fn try_from(mut stored: StoredRecord) -> Result<Self, Self::Error> {
        let record = Self {
            service: std::mem::take(&mut stored.service),
            account: std::mem::take(&mut stored.account),
            title: std::mem::take(&mut stored.title),
            secret: std::mem::take(&mut stored.secret),
            parameters: stored.parameters,
        };
        record.validate()?;
        Ok(record)
    }
}

#[derive(Debug, Error)]
pub enum RecordError {
    #[error("Enter a service and account. Each field can contain up to 256 bytes")]
    Names,
    #[error("Check the Base32 secret. It must contain 10 to 128 bytes after decoding")]
    Secret,
    #[error("Use SHA-1, SHA-256, or SHA-512, 6 or 8 digits, and a period of 5 to 300 seconds")]
    Parameters,
    #[error("Enter a valid otpauth://totp/… link")]
    Uri,
    #[error("The system clock is incorrect")]
    Clock,
}

impl Record {
    pub fn from_base32(
        service: &str,
        account: &str,
        title: &str,
        secret: &str,
        parameters: Parameters,
    ) -> Result<Self, RecordError> {
        if secret.len() > 4096 {
            return Err(RecordError::Secret);
        }
        let normalized = Zeroizing::new(
            secret
                .bytes()
                .filter(|byte| !byte.is_ascii_whitespace())
                .map(|byte| byte.to_ascii_uppercase())
                .collect::<Vec<_>>(),
        );
        let encoding = if normalized.contains(&b'=') {
            &BASE32
        } else {
            &BASE32_NOPAD
        };
        let secret = encoding
            .decode(&normalized)
            .map_err(|_| RecordError::Secret)?;
        Self::from_secret(service, account, title, secret, parameters)
    }

    pub(crate) fn from_secret(
        service: &str,
        account: &str,
        title: &str,
        secret: Vec<u8>,
        parameters: Parameters,
    ) -> Result<Self, RecordError> {
        let mut record = Self {
            service: String::new(),
            account: String::new(),
            title: String::new(),
            secret,
            parameters,
        };
        record.update(service, account, title, parameters)?;
        Ok(record)
    }

    pub fn same_otp(&self, other: &Self) -> bool {
        self.service == other.service
            && self.account == other.account
            && self.parameters == other.parameters
            && self.secret == other.secret
    }

    /// Match a pending selection across unlocks without retaining its secret.
    pub fn otp_fingerprint(&self) -> Zeroizing<[u8; 32]> {
        let mut hash = Sha256::new();
        for field in [
            self.service.as_bytes(),
            self.account.as_bytes(),
            self.parameters.algorithm.label().as_bytes(),
        ] {
            hash.update((field.len() as u64).to_le_bytes());
            hash.update(field);
        }
        hash.update([self.parameters.digits]);
        hash.update(self.parameters.period.to_le_bytes());
        hash.update(&self.secret);
        Zeroizing::new(hash.finalize().into())
    }

    pub fn from_uri(uri: &str) -> Result<Self, RecordError> {
        if uri.len() > 8192 {
            return Err(RecordError::Uri);
        }
        let url = Url::parse(uri.trim()).map_err(|_| RecordError::Uri)?;
        if url.scheme() != "otpauth"
            || url.host_str() != Some("totp")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || url.fragment().is_some()
        {
            return Err(RecordError::Uri);
        }
        let label = percent_decode_str(url.path().trim_start_matches('/'))
            .decode_utf8()
            .map_err(|_| RecordError::Uri)?;
        let (prefix, account) = label.split_once(':').unwrap_or(("", &label));
        // query_pairs replaces malformed UTF-8. Validate before that conversion,
        // keeping the form decoder's handling of '+' and escaped delimiters.
        if let Some(query) = url.query().filter(|query| query.contains('%')) {
            let mut decoded = Zeroizing::new(Vec::with_capacity(query.len()));
            decoded.extend(percent_decode_str(query));
            std::str::from_utf8(&decoded).map_err(|_| RecordError::Uri)?;
        }
        let mut issuer = String::new();
        let mut secret = Zeroizing::new(String::new());
        let mut parameters = Parameters::default();
        let mut seen = [false; 5];
        for (key, value) in url.query_pairs() {
            let index = match key.as_ref() {
                "issuer" => 0,
                "secret" => 1,
                "algorithm" => 2,
                "digits" => 3,
                "period" => 4,
                _ => continue,
            };
            if std::mem::replace(&mut seen[index], true) {
                return Err(RecordError::Uri);
            }
            match index {
                0 => issuer = value.into_owned(),
                1 => secret = Zeroizing::new(value.into_owned()),
                2 => parameters.algorithm = Algorithm::parse(&value)?,
                3 => parameters.digits = value.parse().map_err(|_| RecordError::Parameters)?,
                4 => parameters.period = value.parse().map_err(|_| RecordError::Parameters)?,
                _ => unreachable!(),
            }
        }
        if !issuer.is_empty() && !prefix.is_empty() && issuer.trim() != prefix.trim() {
            return Err(RecordError::Uri);
        }
        let service = if !issuer.is_empty() {
            &issuer
        } else if !prefix.is_empty() {
            prefix
        } else {
            account
        };
        Self::from_base32(service, account, "", &secret, parameters)
    }

    pub fn update(
        &mut self,
        service: &str,
        account: &str,
        title: &str,
        parameters: Parameters,
    ) -> Result<(), RecordError> {
        self.replace_fields(service, account, title, parameters)?;
        Ok(())
    }

    pub(crate) fn replace_fields(
        &mut self,
        service: &str,
        account: &str,
        title: &str,
        parameters: Parameters,
    ) -> Result<RecordFields, RecordError> {
        let (service, account, title) = (service.trim(), account.trim(), title.trim());
        Self::validate_fields(service, account, title, &self.secret, parameters)?;
        let mut fields = RecordFields {
            service: (self.service != service).then(|| service.into()),
            account: (self.account != account).then(|| account.into()),
            title: (self.title != title).then(|| title.into()),
            parameters,
        };
        self.swap_fields(&mut fields);
        Ok(fields)
    }

    pub(crate) fn swap_fields(&mut self, fields: &mut RecordFields) {
        for (current, replacement) in [
            (&mut self.service, &mut fields.service),
            (&mut self.account, &mut fields.account),
            (&mut self.title, &mut fields.title),
        ] {
            if let Some(value) = replacement {
                std::mem::swap(current, value);
            }
        }
        std::mem::swap(&mut self.parameters, &mut fields.parameters);
    }

    fn validate_fields(
        service: &str,
        account: &str,
        title: &str,
        secret: &[u8],
        parameters: Parameters,
    ) -> Result<(), RecordError> {
        if service.trim().is_empty()
            || account.trim().is_empty()
            || [service, account, title]
                .iter()
                .any(|value| value.len() > 256 || value.chars().any(char::is_control))
        {
            return Err(RecordError::Names);
        }
        if !(10..=128).contains(&secret.len()) {
            return Err(RecordError::Secret);
        }
        if !matches!(parameters.digits, 6 | 8) || !(5..=300).contains(&parameters.period) {
            return Err(RecordError::Parameters);
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<(), RecordError> {
        Self::validate_fields(
            &self.service,
            &self.account,
            &self.title,
            &self.secret,
            self.parameters,
        )
    }

    pub fn service(&self) -> &str {
        &self.service
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn display_name(&self) -> &str {
        if self.title.is_empty() {
            &self.service
        } else {
            &self.title
        }
    }

    pub fn parameters(&self) -> Parameters {
        self.parameters
    }

    pub fn matches(&self, query: &str) -> bool {
        self.matches_lowercase(&query.trim().to_lowercase())
    }

    pub fn matches_lowercase(&self, query: &str) -> bool {
        [&self.service, &self.account, &self.title]
            .into_iter()
            .any(|field| field.to_lowercase().contains(query))
    }

    pub fn remaining(&self, unix_seconds: u64) -> u64 {
        self.parameters.period - unix_seconds % self.parameters.period
    }

    pub fn code_at(&self, unix_seconds: u64) -> Zeroizing<String> {
        let algorithm = match self.parameters.algorithm {
            Algorithm::Sha1 => totp_rs::Algorithm::SHA1,
            Algorithm::Sha256 => totp_rs::Algorithm::SHA256,
            Algorithm::Sha512 => totp_rs::Algorithm::SHA512,
        };
        let totp = TOTP::new_unchecked(
            algorithm,
            self.parameters.digits.into(),
            0,
            self.parameters.period,
            self.secret.clone(),
        );
        Zeroizing::new(totp.generate(unix_seconds))
    }
}

pub fn unix_time() -> Result<u64, RecordError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|_| RecordError::Clock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserialization_enforces_the_record_invariants_before_use() {
        use serde_json::json;
        let valid = json!({
            "service": "Example", "account": "Demo", "title": "",
            "secret": vec![0; 10],
            "parameters": {"algorithm": "Sha1", "digits": 6, "period": 30}
        });
        for (path, value) in [
            ("/parameters/period", json!(0)),
            ("/parameters/period", json!(4)),
            ("/parameters/period", json!(301)),
            ("/parameters/digits", json!(7)),
            ("/parameters/algorithm", json!("Unknown")),
            ("/service", json!(" ")),
            ("/account", json!("bad\nname")),
            ("/title", json!("x".repeat(257))),
            ("/secret", json!(vec![0; 9])),
            ("/secret", json!(vec![0; 129])),
        ] {
            let mut invalid = valid.clone();
            *invalid.pointer_mut(path).unwrap() = value;
            assert!(serde_json::from_value::<Record>(invalid).is_err(), "{path}");
        }
        for (period, digits, size) in [(5, 6, 10), (300, 8, 128)] {
            let mut data = valid.clone();
            data["parameters"]["period"] = json!(period);
            data["parameters"]["digits"] = json!(digits);
            data["secret"] = json!(vec![0; size]);
            let record: Record = serde_json::from_value(data.clone()).unwrap();
            assert_eq!(record.remaining(0), period);
            assert_eq!(record.code_at(0).len(), digits);
            assert_eq!(serde_json::to_value(&record).unwrap(), data);
        }
    }

    #[test]
    fn matches_rfc_6238_for_each_algorithm_and_keeps_leading_zero() {
        let vectors = [
            (Algorithm::Sha1, 20, "94287082", "07081804"),
            (Algorithm::Sha256, 32, "46119246", "68084774"),
            (Algorithm::Sha512, 64, "90693936", "25091201"),
        ];
        let seed = b"1234567890123456789012345678901234567890123456789012345678901234";
        for (algorithm, length, first, second) in vectors {
            let parameters = Parameters {
                algorithm,
                digits: 8,
                period: 30,
            };
            let record = Record::from_base32(
                "Example",
                "Alice",
                "",
                &BASE32_NOPAD.encode(&seed[..length]),
                parameters,
            )
            .unwrap();
            assert_eq!(record.code_at(59).as_str(), first);
            assert_eq!(record.code_at(1_111_111_109).as_str(), second);
            assert_eq!(record.remaining(59), 1);
            assert_eq!(record.remaining(60), 30);
        }
    }

    #[test]
    fn editing_only_swaps_changed_strings_and_can_restore_them() {
        let mut record = Record::from_base32(
            "Example",
            "Alice",
            "Original",
            "JBSWY3DPEHPK3PXP",
            Parameters::default(),
        )
        .unwrap();
        let allocations = |r: &Record| [r.service.as_ptr(), r.account.as_ptr(), r.title.as_ptr()];
        let original = allocations(&record);
        let params = Parameters {
            digits: 8,
            ..Default::default()
        };
        let mut previous = record
            .replace_fields(" Example ", "Alice", "", params)
            .unwrap();
        assert!(previous.service.is_none() && previous.account.is_none());
        assert_eq!(previous.title.as_deref(), Some("Original"));
        assert_eq!(&allocations(&record)[..2], &original[..2]);
        assert!(record.title().is_empty());
        record.swap_fields(&mut previous);
        assert_eq!(allocations(&record), original);
        assert_eq!(record.title(), "Original");
        assert_eq!(record.parameters().digits, 6);
        record
            .update("Example", "Alice", "Original", params)
            .unwrap();
        assert_eq!(allocations(&record), original);
        assert_eq!(record.parameters().digits, 8);
    }

    #[test]
    fn selection_fingerprint_tracks_otp_identity_but_ignores_titles() {
        let make = |service, account, title, secret, parameters| {
            Record::from_base32(service, account, title, secret, parameters).unwrap()
        };
        let secret = "JBSWY3DPEHPK3PXP";
        let params = Parameters::default();
        let original = make("ab", "c", "", secret, params);
        for other in [
            make("ab", "c", "renamed", secret, params),
            make("a", "bc", "", secret, params),
            make("ab", "c", "", "AAAAAAAAAAAAAAAA", params),
            make(
                "ab",
                "c",
                "",
                secret,
                Parameters {
                    digits: 8,
                    ..params
                },
            ),
            make(
                "ab",
                "c",
                "",
                secret,
                Parameters {
                    period: 60,
                    ..params
                },
            ),
            make(
                "ab",
                "c",
                "",
                secret,
                Parameters {
                    algorithm: Algorithm::Sha256,
                    ..params
                },
            ),
        ] {
            assert_eq!(
                original.otp_fingerprint() == other.otp_fingerprint(),
                original.same_otp(&other)
            );
        }
    }

    #[test]
    fn query_rejects_invalid_utf8_but_preserves_encoded_issuer_text() {
        let parse = |issuer: &str| {
            Record::from_uri(&format!(
                "otpauth://totp/demo?secret=AAAAAAAAAAAAAAAA&issuer={issuer}"
            ))
        };
        for issuer in ["%FF", "%FE", "%C3", "%E2%28%A1"] {
            assert!(matches!(parse(issuer), Err(RecordError::Uri)));
        }
        assert_eq!(parse("%EF%BF%BD").unwrap().service(), "\u{fffd}");
        assert_eq!(parse("%D0%90+%2B+%26").unwrap().service(), "А + &");
        assert!(matches!(parse("one&%69ssuer=two"), Err(RecordError::Uri)));
    }

    #[test]
    fn imports_uri_fields_and_rejects_invalid_parameters() {
        let uri = "otpauth://totp/Example:alice%40example.test?issuer=Example&secret=JBSWY3DPEHPK3PXP&algorithm=SHA256&digits=8&period=45";
        let record = Record::from_uri(uri).unwrap();
        assert_eq!(record.display_name(), "Example");
        assert_eq!(record.account(), "alice@example.test");
        assert_eq!(record.parameters().algorithm.label(), "SHA-256");
        assert!(record.matches("ALICE@"));
        assert!(Record::from_uri(&uri.replace("period=45", "period=0")).is_err());
        assert!(Record::from_uri(&uri.replace("digits=8", "digits=8&digits=6")).is_err());
        assert!(Record::from_uri(&uri.replace("totp/", "hotp/")).is_err());
    }
}
