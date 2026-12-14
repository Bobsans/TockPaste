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

use crate::record::StoredRecord;
use crate::{Record, RecordError};

const MAGIC: &[u8; 8] = b"TOCKPAST";
const VERSION: u8 = 1;
const SALT_START: usize = MAGIC.len() + 1;
const NONCE_START: usize = SALT_START + 16;
const HEADER_LEN: usize = NONCE_START + 12;
const TAG_LEN: usize = 16;
const MAX_FILE_LEN: usize = 16 * 1024 * 1024;
pub const MAX_RECORDS: usize = 20_000;
const LOCAL_KEY_CONTEXT: &[u8] = b"TockPaste local unlock v1";

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessMode {
    #[default]
    Session,
    EveryRequest,
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("Could not read or write the file: {0}")]
    Io(#[from] io::Error),
    #[error("The file is damaged or uses an unsupported format")]
    Format,
    #[error("Could not open the vault. Check the password and file integrity")]
    Authentication,
    #[error("Enter a master password up to 1024 bytes long")]
    Password,
    #[error("Encryption failed")]
    Encryption,
    #[error("The vault file changed. Reopen it before saving")]
    Changed,
    #[error("The file was written, but the filesystem did not confirm the directory update")]
    SyncUnconfirmed,
    #[error("A file with that name already exists")]
    Exists,
    #[error("The file size or number of records exceeds the limit")]
    TooLarge,
    #[error(transparent)]
    InvalidRecord(#[from] RecordError),
}

#[derive(Deserialize)]
struct Contents<T = Record> {
    records: Vec<T>,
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
    last_write: WriteStatus,
}

#[derive(Debug, PartialEq, Eq)]
enum WriteStatus {
    Complete,
    SyncUnconfirmed,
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
        let last_write = write_atomic(&path, &saved, None, &lock_directory)?;
        Ok(Self {
            path,
            lock_directory,
            contents,
            key,
            salt,
            saved,
            last_write,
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
        let contents = decode_contents(&plaintext)?;
        Ok(Self {
            path,
            lock_directory,
            contents,
            key,
            salt,
            saved,
            last_write: WriteStatus::Complete,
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

    pub fn same_snapshot(&self, other: &Self) -> bool {
        self.path == other.path && self.saved == other.saved
    }

    pub fn sync_unconfirmed(&self) -> bool {
        self.last_write == WriteStatus::SyncUnconfirmed
    }

    fn commit(&mut self, saved: Vec<u8>) -> Result<(), StorageError> {
        self.last_write =
            write_atomic(&self.path, &saved, Some(&self.saved), &self.lock_directory)?;
        self.saved = saved;
        Ok(())
    }

    pub fn replace_records(&mut self, records: Vec<Record>) -> Result<(), StorageError> {
        validate_records(&records)?;
        let saved = encrypt(&self.key, &self.salt, &records, self.contents.access)?;
        self.commit(saved)?;
        self.contents.records = records;
        Ok(())
    }

    pub fn set_access_mode(&mut self, access: AccessMode) -> Result<(), StorageError> {
        if access != self.contents.access {
            let saved = encrypt(&self.key, &self.salt, &self.contents.records, access)?;
            self.commit(saved)?;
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
        self.commit(saved)?;
        self.salt = salt;
        self.key = key;
        Ok(())
    }

    pub fn save_backup(&self, destination: &Path) -> Result<(), StorageError> {
        let destination = absolute_destination(destination)?;
        let bytes = read_file(&self.path)?;
        if bytes != self.saved {
            return Err(StorageError::Changed);
        }
        match write_atomic(&destination, &bytes, None, &self.lock_directory)? {
            WriteStatus::Complete => Ok(()),
            WriteStatus::SyncUnconfirmed => Err(StorageError::SyncUnconfirmed),
        }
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

fn decode_contents(plaintext: &[u8]) -> Result<Contents, StorageError> {
    // Keep malformed JSON distinct from a well-formed record with invalid fields.
    let stored: Contents<StoredRecord> =
        serde_json::from_slice(plaintext).map_err(|_| StorageError::Format)?;
    if stored.records.len() > MAX_RECORDS {
        return Err(StorageError::TooLarge);
    }
    Ok(Contents {
        records: stored
            .records
            .into_iter()
            .map(Record::try_from)
            .collect::<Result<_, _>>()?,
        access: stored.access,
    })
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
) -> Result<WriteStatus, StorageError> {
    let parent = path.parent().ok_or(StorageError::Format)?;
    #[cfg(unix)]
    let directory = File::open(parent)?;
    std::fs::create_dir_all(lock_directory)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(write_lock_path(lock_directory, path))?;
    // Keep the profile lock for compatibility with earlier releases.
    lock_exclusive(&lock)?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    if let Some(expected) = expected {
        replace_snapshot(path, expected, temporary)?;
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
    // sync_all on the temporary file covers the data, not the published name.
    // A failed directory sync is a warning after commit: the new password and
    // encrypted snapshot are already in effect and must not be rolled back.
    #[cfg(unix)]
    if directory.sync_all().is_err() {
        return Ok(WriteStatus::SyncUnconfirmed);
    }
    Ok(WriteStatus::Complete)
}

fn lock_exclusive(file: &File) -> Result<(), StorageError> {
    file.try_lock().map_err(|error| match error {
        std::fs::TryLockError::WouldBlock => StorageError::Changed,
        std::fs::TryLockError::Error(error) => StorageError::Io(error),
    })
}

#[cfg(windows)]
fn lock_destination(path: &Path) -> Result<File, StorageError> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    // MoveFileExW cannot replace an open destination on all supported volumes.
    // Create a sibling exclusively. Windows releases it even on process exit.
    let mut name = path.as_os_str().to_os_string();
    name.push(".write-lock");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .attributes(FILE_ATTRIBUTE_TEMPORARY)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(name)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists
                || error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
            {
                StorageError::Changed
            } else {
                StorageError::Io(error)
            }
        })
}

#[cfg(not(windows))]
fn lock_destination(path: &Path) -> Result<File, StorageError> {
    let file = File::open(path)?;
    lock_exclusive(&file)?;
    Ok(file)
}

fn replace_snapshot(
    path: &Path,
    expected: &[u8],
    temporary: NamedTempFile,
) -> Result<(), StorageError> {
    // All profiles contend on the destination, not just their own lock directory.
    // Read by name after locking: another writer might have replaced the old inode.
    let _guard = lock_destination(path)?;
    if read_file(path)? != expected {
        return Err(StorageError::Changed);
    }
    let current = std::fs::symlink_metadata(path)?;
    if !current.is_file() {
        return Err(StorageError::Changed);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let locked = _guard.metadata()?;
        if (locked.dev(), locked.ino()) != (current.dev(), current.ino()) {
            return Err(StorageError::Changed);
        }
    }
    temporary.persist(path).map_err(|error| error.error)?;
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
    fn invalid_record_and_malformed_file_keep_distinct_errors() {
        let data = serde_json::json!({
            "access":"Session", "records":[{
                "service":"Example", "account":"Demo", "title":"", "secret":vec![0; 10],
                "parameters":{"algorithm":"Sha1", "digits":6, "period":0}
            }]
        });
        assert!(matches!(
            decode_contents(&serde_json::to_vec(&data).unwrap()),
            Err(StorageError::InvalidRecord(RecordError::Parameters))
        ));
        assert!(matches!(decode_contents(b"{}"), Err(StorageError::Format)));
    }

    #[test]
    fn other_profiles_cannot_commit_while_the_destination_is_locked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.tockpaste");
        let first = dir.path().join("profile-one");
        let second = dir.path().join("profile-two");
        write_atomic(&path, b"before", None, &first).unwrap();
        let guard = lock_destination(&path).unwrap();
        assert!(matches!(
            write_atomic(&path, b"other", Some(b"before"), &second),
            Err(StorageError::Changed)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"before");
        drop(guard);
        write_atomic(&path, b"after", Some(b"before"), &second).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"after");
        assert!(!dir.path().join("shared.tockpaste.write-lock").exists());
    }

    #[cfg(windows)]
    #[test]
    fn existing_write_lock_is_never_reused_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.tockpaste");
        let sibling = dir.path().join("shared.tockpaste.write-lock");
        std::fs::write(&sibling, b"unrelated").unwrap();
        assert!(matches!(
            lock_destination(&path),
            Err(StorageError::Changed)
        ));
        assert_eq!(std::fs::read(sibling).unwrap(), b"unrelated");
    }

    #[test]
    fn external_change_during_staging_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.tockpaste");
        std::fs::write(&path, b"before").unwrap();
        let mut staged = NamedTempFile::new_in(dir.path()).unwrap();
        staged.write_all(b"candidate").unwrap();
        staged.as_file().sync_all().unwrap();
        std::fs::write(&path, b"external").unwrap();
        assert!(matches!(
            replace_snapshot(&path, b"before", staged),
            Err(StorageError::Changed)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"external");
    }

    #[test]
    fn concurrent_profiles_have_one_winner_for_a_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shared.tockpaste");
        std::fs::write(&path, b"before").unwrap();
        let barrier = std::sync::Barrier::new(2);
        let write = |name: &str| {
            barrier.wait();
            write_atomic(
                &path,
                name.as_bytes(),
                Some(b"before"),
                &dir.path().join(name),
            )
        };
        std::thread::scope(|scope| {
            let a = scope.spawn(|| write("one"));
            let b = scope.spawn(|| write("two"));
            let winner = match (a.join().unwrap(), b.join().unwrap()) {
                (Ok(WriteStatus::Complete), Err(StorageError::Changed)) => "one",
                (Err(StorageError::Changed), Ok(WriteStatus::Complete)) => "two",
                other => panic!("unexpected write outcomes: {other:?}"),
            };
            assert_eq!(std::fs::read_to_string(path.as_path()).unwrap(), winner);
        });
    }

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
