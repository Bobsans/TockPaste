use std::time::{SystemTime, UNIX_EPOCH};

use data_encoding::{BASE32, BASE32_NOPAD};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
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
pub struct Record {
    service: String,
    account: String,
    title: String,
    secret: Vec<u8>,
    #[zeroize(skip)]
    parameters: Parameters,
}

#[derive(Debug, Error)]
pub enum RecordError {
    #[error("Укажите сервис и аккаунт. Максимальная длина каждого поля — 256 байт")]
    Names,
    #[error("Проверьте секрет Base32. Он должен содержать от 10 до 128 байт после декодирования")]
    Secret,
    #[error("Поддерживаются SHA-1, SHA-256 и SHA-512, 6 или 8 цифр и период от 5 до 300 секунд")]
    Parameters,
    #[error("Нужна корректная ссылка otpauth://totp/…")]
    Uri,
    #[error("Системное время задано неверно")]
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
        let (service, account, title) = (service.trim(), account.trim(), title.trim());
        Self::validate_fields(service, account, title, &self.secret, parameters)?;
        self.service = service.into();
        self.account = account.into();
        self.title = title.into();
        self.parameters = parameters;
        Ok(())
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
        let query = query.trim().to_lowercase();
        [&self.service, &self.account, &self.title]
            .into_iter()
            .any(|field| field.to_lowercase().contains(&query))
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
