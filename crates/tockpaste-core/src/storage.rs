use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use thiserror::Error;
use zeroize::Zeroizing;

use crate::{Record, RecordError};

const MAGIC: &[u8; 8] = b"TOCKPAST";
const VERSION: u8 = 1;
const SALT_START: usize = MAGIC.len() + 1;
const NONCE_START: usize = SALT_START + 16;
const HEADER_LEN: usize = NONCE_START + 12;
const TAG_LEN: usize = 16;
const MAX_FILE_LEN: usize = 16 * 1024 * 1024;
const MAX_RECORDS: usize = 20_000;
const LOCAL_KEY_CONTEXT: &[u8] = b"TockPaste local unlock v1";

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessMode {
    #[default]
    Session,
    EveryRequest,
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("Не удалось прочитать или записать файл: {0}")]
    Io(#[from] io::Error),
    #[error("Файл повреждён или имеет неподдерживаемый формат")]
    Format,
    #[error("Не удалось открыть хранилище. Проверьте пароль и целостность файла")]
    Authentication,
    #[error("Введите мастер-пароль длиной до 1024 байт")]
    Password,
    #[error("Не удалось выполнить шифрование")]
    Encryption,
    #[error("Файл хранилища изменился. Откройте его заново перед сохранением")]
    Changed,
    #[error("Файл с таким именем уже существует")]
    Exists,
    #[error("Файл или число записей превышает допустимый размер")]
    TooLarge,
    #[error(transparent)]
    InvalidRecord(#[from] RecordError),
}

#[derive(Deserialize)]
struct Contents {
    records: Vec<Record>,
    access: AccessMode,
}

#[derive(Serialize)]
struct ContentsRef<'a> {
    records: &'a [Record],
    access: AccessMode,
}

#[derive(Serialize, Deserialize)]
pub struct LocalKey {
    salt: [u8; 16],
    nonce: [u8; 12],
    ciphertext: Vec<u8>,
}

impl LocalKey {
    pub fn key_version(&self) -> [u8; 16] {
        self.salt
    }

    fn seal(key: &[u8; 32], salt: [u8; 16], wrapping_key: &[u8; 32]) -> Result<Self, StorageError> {
        let nonce = random()?;
        let ciphertext = Aes256Gcm::new(wrapping_key.into())
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: key,
                    aad: &Self::associated_data(&salt),
                },
            )
            .map_err(|_| StorageError::Encryption)?;
        Ok(Self {
            salt,
            nonce,
            ciphertext,
        })
    }

    fn associated_data(salt: &[u8; 16]) -> Vec<u8> {
        [LOCAL_KEY_CONTEXT, salt.as_slice()].concat()
    }
}

pub struct PasswordChange {
    salt: [u8; 16],
    key: Zeroizing<[u8; 32]>,
}

impl PasswordChange {
    pub fn seal_local_key(&self, wrapping_key: &[u8; 32]) -> Result<LocalKey, StorageError> {
        LocalKey::seal(&self.key, self.salt, wrapping_key)
    }
}

pub struct Vault {
    path: PathBuf,
    lock_directory: PathBuf,
    contents: Contents,
    key: Zeroizing<[u8; 32]>,
    salt: [u8; 16],
    saved: Vec<u8>,
}

impl Vault {
    pub fn create(
        path: &Path,
        password: &str,
        lock_directory: PathBuf,
    ) -> Result<Self, StorageError> {
        let salt = random()?;
        let key = derive(password, &salt)?;
        let path = absolute_destination(path)?;
        let contents = Contents {
            records: Vec::new(),
            access: AccessMode::Session,
        };
        let saved = encrypt(&key, &salt, &contents.records, contents.access)?;
        write_atomic(&path, &saved, None, &lock_directory)?;
        Ok(Self {
            path,
            lock_directory,
            contents,
            key,
            salt,
            saved,
        })
    }

    pub fn open(
        path: &Path,
        password: &str,
        lock_directory: PathBuf,
    ) -> Result<Self, StorageError> {
        let path = path.canonicalize()?;
        let saved = read_file(&path)?;
        if saved.len() < HEADER_LEN + TAG_LEN {
            return Err(StorageError::Format);
        }
        let salt = file_salt(&saved)?;
        let key = derive(password, &salt)?;
        Self::decrypt(path, lock_directory, saved, salt, key)
    }

    pub fn seal_local_key(&self, wrapping_key: &[u8; 32]) -> Result<LocalKey, StorageError> {
        LocalKey::seal(&self.key, self.salt, wrapping_key)
    }

    pub fn file_key_version(path: &Path) -> Result<[u8; 16], StorageError> {
        let mut header = [0; HEADER_LEN];
        File::open(path)?.read_exact(&mut header)?;
        file_salt(&header)
    }

    pub fn open_with_local_key(
        path: &Path,
        local_key: &LocalKey,
        wrapping_key: &[u8; 32],
        lock_directory: PathBuf,
    ) -> Result<Self, StorageError> {
        let path = path.canonicalize()?;
        let saved = read_file(&path)?;
        let salt = file_salt(&saved)?;
        if salt != local_key.salt || local_key.ciphertext.len() != 32 + TAG_LEN {
            return Err(StorageError::Authentication);
        }
        let unsealed = Zeroizing::new(
            Aes256Gcm::new(wrapping_key.into())
                .decrypt(
                    Nonce::from_slice(&local_key.nonce),
                    Payload {
                        msg: &local_key.ciphertext,
                        aad: &LocalKey::associated_data(&salt),
                    },
                )
                .map_err(|_| StorageError::Authentication)?,
        );
        let mut key = Zeroizing::new([0; 32]);
        key.copy_from_slice(&unsealed);
        Self::decrypt(path, lock_directory, saved, salt, key)
    }

    fn decrypt(
        path: PathBuf,
        lock_directory: PathBuf,
        saved: Vec<u8>,
        salt: [u8; 16],
        key: Zeroizing<[u8; 32]>,
    ) -> Result<Self, StorageError> {
        if saved.len() < HEADER_LEN + TAG_LEN {
            return Err(StorageError::Format);
        }
        let cipher = Aes256Gcm::new((&*key).into());
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    Nonce::from_slice(&saved[NONCE_START..HEADER_LEN]),
                    Payload {
                        msg: &saved[HEADER_LEN..],
                        aad: &saved[..HEADER_LEN],
                    },
                )
                .map_err(|_| StorageError::Authentication)?,
        );
        let contents: Contents =
            serde_json::from_slice(&plaintext).map_err(|_| StorageError::Format)?;
        validate_records(&contents.records)?;
        Ok(Self {
            path,
            lock_directory,
            contents,
            key,
            salt,
            saved,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn key_version(&self) -> [u8; 16] {
        self.salt
    }

    pub fn records(&self) -> &[Record] {
        &self.contents.records
    }

    pub fn access_mode(&self) -> AccessMode {
        self.contents.access
    }

    pub fn replace_records(&mut self, records: Vec<Record>) -> Result<(), StorageError> {
        validate_records(&records)?;
        let saved = encrypt(&self.key, &self.salt, &records, self.contents.access)?;
        write_atomic(&self.path, &saved, Some(&self.saved), &self.lock_directory)?;
        self.saved = saved;
        self.contents.records = records;
        Ok(())
    }

    pub fn set_access_mode(&mut self, access: AccessMode) -> Result<(), StorageError> {
        if access != self.contents.access {
            let saved = encrypt(&self.key, &self.salt, &self.contents.records, access)?;
            write_atomic(&self.path, &saved, Some(&self.saved), &self.lock_directory)?;
            self.saved = saved;
            self.contents.access = access;
        }
        Ok(())
    }

    pub fn change_password(&mut self, new_password: &str) -> Result<(), StorageError> {
        self.apply_password_change(Self::prepare_password_change(new_password)?)
    }

    pub fn prepare_password_change(new_password: &str) -> Result<PasswordChange, StorageError> {
        let salt = random()?;
        let key = derive(new_password, &salt)?;
        Ok(PasswordChange { salt, key })
    }

    pub fn apply_password_change(&mut self, change: PasswordChange) -> Result<(), StorageError> {
        let PasswordChange { salt, key } = change;
        let saved = encrypt(&key, &salt, &self.contents.records, self.contents.access)?;
        write_atomic(&self.path, &saved, Some(&self.saved), &self.lock_directory)?;
        self.salt = salt;
        self.key = key;
        self.saved = saved;
        Ok(())
    }

    pub fn save_backup(&self, destination: &Path) -> Result<(), StorageError> {
        let destination = absolute_destination(destination)?;
        let bytes = read_file(&self.path)?;
        if bytes != self.saved {
            return Err(StorageError::Changed);
        }
        write_atomic(&destination, &bytes, None, &self.lock_directory)
    }
}

fn file_salt(header: &[u8]) -> Result<[u8; 16], StorageError> {
    if header.len() < HEADER_LEN
        || header.get(..MAGIC.len()) != Some(MAGIC)
        || header[MAGIC.len()] != VERSION
    {
        return Err(StorageError::Format);
    }
    Ok(header[SALT_START..NONCE_START]
        .try_into()
        .expect("fixed header"))
}

fn validate_records(records: &[Record]) -> Result<(), StorageError> {
    if records.len() > MAX_RECORDS {
        return Err(StorageError::TooLarge);
    }
    for record in records {
        record.validate()?;
    }
    Ok(())
}

fn read_file(path: &Path) -> Result<Vec<u8>, StorageError> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(StorageError::Format);
    }
    let mut contents = Vec::new();
    file.take((MAX_FILE_LEN + 1) as u64)
        .read_to_end(&mut contents)?;
    if contents.len() > MAX_FILE_LEN {
        return Err(StorageError::TooLarge);
    }
    Ok(contents)
}

fn random<const N: usize>() -> Result<[u8; N], StorageError> {
    let mut buffer = [0; N];
    getrandom::fill(&mut buffer).map_err(|_| StorageError::Encryption)?;
    Ok(buffer)
}

fn derive(password: &str, salt: &[u8; 16]) -> Result<Zeroizing<[u8; 32]>, StorageError> {
    if password.is_empty() || password.len() > 1024 {
        return Err(StorageError::Password);
    }
    // Version 1 has fixed KDF parameters, so file headers cannot alter resource usage.
    let params = Params::new(65_536, 3, 4, Some(32)).map_err(|_| StorageError::Encryption)?;
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|_| StorageError::Encryption)?;
    Ok(key)
}

fn encrypt(
    key: &[u8; 32],
    salt: &[u8; 16],
    records: &[Record],
    access: AccessMode,
) -> Result<Vec<u8>, StorageError> {
    let plaintext = Zeroizing::new(
        serde_json::to_vec(&ContentsRef { records, access })
            .map_err(|_| StorageError::Encryption)?,
    );
    if plaintext.len() > MAX_FILE_LEN - HEADER_LEN - TAG_LEN {
        return Err(StorageError::TooLarge);
    }
    let nonce = random::<12>()?;
    let mut bytes = Vec::with_capacity(HEADER_LEN + plaintext.len() + TAG_LEN);
    bytes.extend_from_slice(MAGIC);
    bytes.push(VERSION);
    bytes.extend_from_slice(salt);
    bytes.extend_from_slice(&nonce);
    let ciphertext = Aes256Gcm::new(key.into())
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &plaintext,
                aad: &bytes,
            },
        )
        .map_err(|_| StorageError::Encryption)?;
    bytes.extend_from_slice(&ciphertext);
    Ok(bytes)
}

fn absolute_destination(path: &Path) -> Result<PathBuf, StorageError> {
    let filename = path.file_name().ok_or(StorageError::Format)?;
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(directory.canonicalize()?.join(filename))
}

fn write_atomic(
    path: &Path,
    bytes: &[u8],
    expected: Option<&[u8]>,
    lock_directory: &Path,
) -> Result<(), StorageError> {
    let parent = path.parent().ok_or(StorageError::Format)?;
    std::fs::create_dir_all(lock_directory)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(write_lock_path(lock_directory, path))?;
    lock.try_lock().map_err(|error| {
        let error = io::Error::from(error);
        if error.kind() == io::ErrorKind::WouldBlock {
            StorageError::Changed
        } else {
            error.into()
        }
    })?;
    if let Some(expected) = expected
        && read_file(path)? != expected
    {
        return Err(StorageError::Changed);
    }
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    if expected.is_some() {
        temporary.persist(path).map_err(|error| error.error)?;
    } else {
        temporary.persist_noclobber(path).map_err(|error| {
            if error.error.kind() == io::ErrorKind::AlreadyExists {
                StorageError::Exists
            } else {
                StorageError::Io(error.error)
            }
        })?;
    }
    remove_empty_legacy_lock(path);
    Ok(())
}

fn write_lock_path(directory: &Path, path: &Path) -> PathBuf {
    #[cfg(windows)]
    let hash = Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes());
    #[cfg(not(windows))]
    let hash = Sha256::digest(path.as_os_str().as_encoded_bytes());
    directory.join(format!("{}.lock", data_encoding::HEXLOWER.encode(&hash)))
}

fn remove_empty_legacy_lock(path: &Path) {
    let mut legacy = path.as_os_str().to_os_string();
    legacy.push(".lock");
    let Ok(meta) = std::fs::symlink_metadata(&legacy) else {
        return;
    };
    if !meta.is_file() || meta.len() != 0 {
        return;
    }
    let Ok(old_lock) = OpenOptions::new().read(true).write(true).open(&legacy) else {
        return;
    };
    if old_lock.try_lock().is_ok() && old_lock.metadata().is_ok_and(|meta| meta.len() == 0) {
        let _ = std::fs::remove_file(legacy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Parameters;

    #[test]
    fn vault_round_trip_rotation_backup_and_corruption() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.tockpaste");
        let backup = directory.path().join("backup.tockpaste");
        let locks = directory.path().join("app-data").join("locks");
        let adjacent_lock = directory.path().join("vault.tockpaste.lock");
        let mut vault = Vault::create(&path, "длинная парольная фраза", locks.clone()).unwrap();
        assert!(write_lock_path(&locks, vault.path()).is_file());
        assert!(!adjacent_lock.exists());
        std::fs::write(&adjacent_lock, b"").unwrap();
        let record = Record::from_base32(
            "Example",
            "Alice",
            "",
            "JBSWY3DPEHPK3PXP",
            Parameters::default(),
        )
        .unwrap();
        vault.replace_records(vec![record]).unwrap();
        assert!(!adjacent_lock.exists());
        vault.set_access_mode(AccessMode::EveryRequest).unwrap();
        vault.save_backup(&backup).unwrap();
        let before = vault.saved.clone();
        let mut competing = Vault::open(&path, "длинная парольная фраза", locks.clone()).unwrap();
        vault.change_password("новая парольная фраза").unwrap();
        assert_ne!(before, vault.saved);
        assert!(matches!(
            competing.replace_records(vec![]),
            Err(StorageError::Changed)
        ));
        assert_eq!(competing.records().len(), 1);
        assert!(matches!(
            Vault::open(&path, "длинная парольная фраза", locks.clone()),
            Err(StorageError::Authentication)
        ));
        let reopened = Vault::open(&path, "новая парольная фраза", locks.clone()).unwrap();
        assert_eq!(reopened.records()[0].account(), "Alice");
        assert!(reopened.access_mode() == AccessMode::EveryRequest);
        assert_eq!(
            Vault::open(&backup, "длинная парольная фраза", locks.clone())
                .unwrap()
                .records()
                .len(),
            1
        );
        assert!(matches!(
            vault.save_backup(&backup),
            Err(StorageError::Exists)
        ));
        let mut broken = std::fs::read(&path).unwrap();
        *broken.last_mut().unwrap() ^= 1;
        std::fs::write(&path, broken).unwrap();
        assert!(matches!(
            Vault::open(&path, "новая парольная фраза", locks),
            Err(StorageError::Authentication)
        ));
    }

    #[test]
    fn local_key_rotation_matches_the_committed_password() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("vault.tockpaste");
        let other_path = directory.path().join("other.tockpaste");
        let locks = directory.path().join("locks");
        let mut vault = Vault::create(&path, "original password", locks.clone()).unwrap();
        Vault::create(&other_path, "original password", locks.clone()).unwrap();
        let old_wrapping = [1; 32];
        let new_wrapping = [2; 32];
        let old_key = vault.seal_local_key(&old_wrapping).unwrap();
        let rotation = Vault::prepare_password_change("replacement password").unwrap();
        let new_key = rotation.seal_local_key(&new_wrapping).unwrap();

        assert_eq!(
            Vault::file_key_version(&path).unwrap(),
            old_key.key_version()
        );
        assert_ne!(old_key.key_version(), new_key.key_version());
        assert!(
            Vault::open_with_local_key(&other_path, &old_key, &old_wrapping, locks.clone())
                .is_err()
        );
        assert!(Vault::open_with_local_key(&path, &old_key, &new_wrapping, locks.clone()).is_err());
        assert!(Vault::open_with_local_key(&path, &new_key, &new_wrapping, locks.clone()).is_err());
        assert!(Vault::open_with_local_key(&path, &old_key, &old_wrapping, locks.clone()).is_ok());

        vault.apply_password_change(rotation).unwrap();
        assert_eq!(
            Vault::file_key_version(&path).unwrap(),
            new_key.key_version()
        );
        assert!(Vault::open_with_local_key(&path, &old_key, &old_wrapping, locks.clone()).is_err());
        assert!(Vault::open_with_local_key(&path, &new_key, &old_wrapping, locks.clone()).is_err());
        assert!(Vault::open_with_local_key(&path, &new_key, &new_wrapping, locks.clone()).is_ok());
        assert!(Vault::open(&path, "replacement password", locks).is_ok());
    }
}
