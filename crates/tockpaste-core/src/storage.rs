use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{AeadInPlace, Aes256Gcm, KeyInit, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use thiserror::Error;
use zeroize::Zeroizing;

use crate::record::StoredRecord;
use crate::{Parameters, Record, RecordError};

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

#[derive(Clone, Deserialize)]
struct Contents<T = Record> {
    records: Vec<T>,
    access: AccessMode,
}

#[derive(Serialize)]
struct ContentsRef<'a, T> {
    records: &'a [T],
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
    contents: Arc<Contents>,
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

/// One operation against the records visible when the user requested a save.
pub enum RecordChange {
    Append(Vec<Record>),
    Replace(usize, Record),
    Remove(usize),
    Move { from: usize, to: usize },
}

/// Read-only input for the worker. No file publication is possible through it.
pub struct RecordSnapshot {
    contents: Arc<Contents>,
    path: PathBuf,
    key: Zeroizing<[u8; 32]>,
    salt: [u8; 16],
}

/// Dropping an uncommitted save discards the encrypted temporary file.
pub struct PreparedRecords {
    source: Weak<Contents>,
    salt: [u8; 16],
    change: RecordChange,
    saved: Vec<u8>,
    temporary: NamedTempFile,
}

impl RecordSnapshot {
    pub fn records(&self) -> &[Record] {
        &self.contents.records
    }

    pub fn prepare(self, change: RecordChange) -> Result<PreparedRecords, StorageError> {
        // Build the proposed order with references, without copying unchanged secrets.
        let mut rows: Vec<_> = self.records().iter().collect();
        match &change {
            RecordChange::Append(new) => {
                if new.len() > MAX_RECORDS - rows.len() {
                    return Err(StorageError::TooLarge);
                }
                rows.extend(new);
            }
            RecordChange::Replace(i, record) => {
                *rows.get_mut(*i).ok_or(StorageError::Changed)? = record;
            }
            RecordChange::Remove(i) if *i < rows.len() => {
                rows.remove(*i);
            }
            RecordChange::Move { from, to } if *from < rows.len() && *to < rows.len() => {
                let moved = rows.remove(*from);
                rows.insert(*to, moved);
            }
            _ => return Err(StorageError::Changed),
        }
        let saved = encrypt(&self.key, &self.salt, &rows, self.contents.access)?;
        // A slow flush or a queued result must not keep the key and all records
        // alive after lock. A weak identity also avoids a copy on the next edit.
        let source = Arc::downgrade(&self.contents);
        drop(rows);
        drop(self.contents);
        drop(self.key);
        let temporary = stage_file(&self.path, &saved)?;
        Ok(PreparedRecords {
            source,
            salt: self.salt,
            change,
            saved,
            temporary,
        })
    }
}

impl Vault {
    pub fn record_snapshot(&self) -> RecordSnapshot {
        RecordSnapshot {
            contents: Arc::clone(&self.contents),
            path: self.path.clone(),
            key: self.key.clone(),
            salt: self.salt,
        }
    }

    pub fn commit_records(&mut self, prepared: PreparedRecords) -> Result<(), StorageError> {
        let PreparedRecords {
            source,
            salt,
            change,
            saved,
            temporary,
        } = prepared;
        if !Weak::ptr_eq(&source, &Arc::downgrade(&self.contents)) || salt != self.salt {
            return Err(StorageError::Changed);
        }
        drop(source);
        // Index checks ran against this exact snapshot. Reserve before publication
        // so the remaining operations cannot fail after the file has been replaced.
        let rows = &mut Arc::make_mut(&mut self.contents).records;
        if let RecordChange::Append(new) = &change {
            rows.reserve(new.len());
        }
        self.last_write = publish_file(
            &self.path,
            temporary,
            Some(&self.saved),
            &self.lock_directory,
        )?;
        self.saved = saved;
        match change {
            RecordChange::Append(new) => rows.extend(new),
            RecordChange::Replace(i, record) => rows[i] = record,
            RecordChange::Remove(i) => {
                rows.remove(i);
            }
            RecordChange::Move { from, to } => {
                let moved = rows.remove(from);
                rows.insert(to, moved);
            }
        }
        Ok(())
    }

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
            contents: Arc::new(contents),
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
            contents: Arc::new(contents),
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
        self.contents = Arc::new(Contents {
            records,
            access: self.contents.access,
        });
        Ok(())
    }

    fn save_records(&mut self) -> Result<(), StorageError> {
        let saved = encrypt(
            &self.key,
            &self.salt,
            &self.contents.records,
            self.contents.access,
        )?;
        self.commit(saved)
    }

    /// Consume the candidate on success, returning it to the caller on failure.
    pub fn add_record(&mut self, candidate: &mut Option<Record>) -> Result<(), StorageError> {
        if self.contents.records.len() >= MAX_RECORDS {
            return Err(StorageError::TooLarge);
        }
        Arc::make_mut(&mut self.contents)
            .records
            .push(candidate.take().ok_or(StorageError::Changed)?);
        if let Err(error) = self.save_records() {
            *candidate = Arc::make_mut(&mut self.contents).records.pop();
            return Err(error);
        }
        Ok(())
    }

    pub fn edit_record(
        &mut self,
        index: usize,
        service: &str,
        account: &str,
        title: &str,
        parameters: Parameters,
    ) -> Result<(), StorageError> {
        let record = Arc::make_mut(&mut self.contents)
            .records
            .get_mut(index)
            .ok_or(StorageError::Changed)?;
        let mut previous = record.replace_fields(service, account, title, parameters)?;
        if let Err(error) = self.save_records() {
            Arc::make_mut(&mut self.contents).records[index].swap_fields(&mut previous);
            return Err(error);
        }
        Ok(())
    }

    pub fn remove_record(&mut self, index: usize) -> Result<(), StorageError> {
        if index >= self.contents.records.len() {
            return Err(StorageError::Changed);
        }
        let removed = Arc::make_mut(&mut self.contents).records.remove(index);
        if let Err(error) = self.save_records() {
            Arc::make_mut(&mut self.contents)
                .records
                .insert(index, removed);
            return Err(error);
        }
        Ok(())
    }

    pub fn move_record(&mut self, from: usize, to: usize) -> Result<(), StorageError> {
        let records = &mut Arc::make_mut(&mut self.contents).records;
        if from >= records.len() || to >= records.len() {
            return Err(StorageError::Changed);
        }
        if from == to {
            return Ok(());
        }
        let moved = records.remove(from);
        records.insert(to, moved);
        if let Err(error) = self.save_records() {
            let records = &mut Arc::make_mut(&mut self.contents).records;
            let moved = records.remove(to);
            records.insert(from, moved);
            return Err(error);
        }
        Ok(())
    }

    /// Append ordered, distinct positions. Leave the entire draft intact on failure.
    pub fn append_selected(
        &mut self,
        draft: &mut Vec<Record>,
        indices: &[usize],
    ) -> Result<(), StorageError> {
        if indices.is_empty() {
            return Ok(());
        }
        let access = self.contents.access;
        let records = &mut Arc::make_mut(&mut self.contents).records;
        if indices.len() > MAX_RECORDS - records.len() {
            return Err(StorageError::TooLarge);
        }
        if indices.last().is_some_and(|&i| i >= draft.len()) || !indices.is_sorted_by(|a, b| a < b)
        {
            return Err(StorageError::Changed);
        }
        records.reserve(indices.len());
        let staged: Vec<_> = records
            .iter()
            .chain(indices.iter().map(|&i| &draft[i]))
            .collect();
        let saved = encrypt(&self.key, &self.salt, &staged, access)?;
        self.commit(saved)?;
        let mut selected = indices.iter().copied().peekable();
        let records = &mut Arc::make_mut(&mut self.contents).records;
        for (i, record) in draft.drain(..).enumerate() {
            if selected.next_if_eq(&i).is_some() {
                records.push(record);
            }
        }
        Ok(())
    }

    pub fn set_access_mode(&mut self, access: AccessMode) -> Result<(), StorageError> {
        if access != self.contents.access {
            let saved = encrypt(&self.key, &self.salt, &self.contents.records, access)?;
            self.commit(saved)?;
            Arc::make_mut(&mut self.contents).access = access;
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
        verify_snapshot(&self.path, &self.saved)?;
        match write_atomic(&destination, &self.saved, None, &self.lock_directory)? {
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

fn open_vault_file(path: &Path) -> Result<File, StorageError> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(StorageError::Format);
    }
    if metadata.len() > MAX_FILE_LEN as u64 {
        return Err(StorageError::TooLarge);
    }
    Ok(file)
}

fn verify_snapshot(path: &Path, mut expected: &[u8]) -> Result<(), StorageError> {
    let mut reader = BufReader::with_capacity(64 * 1024, open_vault_file(path)?);
    loop {
        let chunk = match reader.fill_buf() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if chunk.is_empty() {
            return if expected.is_empty() {
                Ok(())
            } else {
                Err(StorageError::Changed)
            };
        }
        expected = expected.strip_prefix(chunk).ok_or(StorageError::Changed)?;
        let len = chunk.len();
        reader.consume(len);
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>, StorageError> {
    let file = open_vault_file(path)?;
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

// Count the exact JSON size without retaining any plaintext. A growing Vec can
// release an old allocation before its Zeroizing guard can wipe it.
#[derive(Default)]
struct JsonSize(usize);

impl Write for JsonSize {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(data.len());
        if self.0 > MAX_FILE_LEN - HEADER_LEN - TAG_LEN {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encrypt<T: Serialize>(
    key: &[u8; 32],
    salt: &[u8; 16],
    records: &[T],
    access: AccessMode,
) -> Result<Vec<u8>, StorageError> {
    let contents = ContentsRef { records, access };
    let mut size = JsonSize::default();
    serde_json::to_writer(&mut size, &contents).map_err(|error| {
        if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
            StorageError::TooLarge
        } else {
            StorageError::Encryption
        }
    })?;
    let nonce = random::<12>()?;
    let mut bytes = Zeroizing::new(vec![0u8; HEADER_LEN + size.0 + TAG_LEN]);
    let (header, body) = bytes.split_at_mut(HEADER_LEN);
    header[..MAGIC.len()].copy_from_slice(MAGIC);
    header[MAGIC.len()] = VERSION;
    header[SALT_START..NONCE_START].copy_from_slice(salt);
    header[NONCE_START..].copy_from_slice(&nonce);
    let (plaintext, tag_out) = body.split_at_mut(size.0);
    // A slice cannot grow even if a serializer changes its output between passes.
    let mut remaining = &mut *plaintext;
    serde_json::to_writer(&mut remaining, &contents).map_err(|_| StorageError::Encryption)?;
    if !remaining.is_empty() {
        return Err(StorageError::Encryption);
    }
    let tag = Aes256Gcm::new(key.into())
        .encrypt_in_place_detached(Nonce::from_slice(&nonce), header, plaintext)
        .map_err(|_| StorageError::Encryption)?;
    tag_out.copy_from_slice(&tag);
    // Transfer only ciphertext out of the guard. On any failure it wipes the buffer.
    Ok(std::mem::take(&mut *bytes))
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
    let temporary = stage_file(path, bytes)?;
    publish_file(path, temporary, expected, lock_directory)
}

fn stage_file(path: &Path, bytes: &[u8]) -> Result<NamedTempFile, StorageError> {
    let parent = path.parent().ok_or(StorageError::Format)?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    Ok(temporary)
}

fn publish_file(
    path: &Path,
    temporary: NamedTempFile,
    expected: Option<&[u8]>,
    lock_directory: &Path,
) -> Result<WriteStatus, StorageError> {
    #[cfg(unix)]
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
    verify_snapshot(path, expected)?;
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
    fn snapshot_comparison_checks_every_chunk_and_both_ends() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("snapshot");
        let mut data = vec![42; 2 * 64 * 1024 + 3];
        std::fs::write(&path, &data).unwrap();
        verify_snapshot(&path, &data).unwrap();
        for i in [0, 65535, 65536, data.len() - 1] {
            data[i] ^= 1;
            assert!(matches!(
                verify_snapshot(&path, &data),
                Err(StorageError::Changed)
            ));
            data[i] ^= 1;
        }
        assert!(matches!(
            verify_snapshot(&path, &data[..65536]),
            Err(StorageError::Changed)
        ));
        data.push(0);
        assert!(matches!(
            verify_snapshot(&path, &data),
            Err(StorageError::Changed)
        ));
        File::create(&path)
            .unwrap()
            .set_len(MAX_FILE_LEN as u64 + 1)
            .unwrap();
        assert!(matches!(
            verify_snapshot(&path, &data),
            Err(StorageError::TooLarge)
        ));
    }

    #[test]
    fn fixed_buffer_accounts_for_escaped_json_and_rejects_excess_data() {
        let records = [Record::from_base32(
            "Example",
            "Alice",
            r#"Quote " and backslash \ and 日本語"#,
            "JBSWY3DPEHPK3PXP",
            Parameters::default(),
        )
        .unwrap()];
        let access = AccessMode::EveryRequest;
        let expected = Zeroizing::new(
            serde_json::to_vec(&ContentsRef {
                records: &records,
                access,
            })
            .unwrap(),
        );
        let key = [5; 32];
        let encrypted = encrypt(&key, &[3; 16], &records, access).unwrap();
        assert_eq!(encrypted.len(), HEADER_LEN + expected.len() + TAG_LEN);
        let decrypted = Zeroizing::new(
            Aes256Gcm::new((&key).into())
                .decrypt(
                    Nonce::from_slice(&encrypted[NONCE_START..HEADER_LEN]),
                    Payload {
                        msg: &encrypted[HEADER_LEN..],
                        aad: &encrypted[..HEADER_LEN],
                    },
                )
                .unwrap(),
        );
        assert!(decrypted.as_slice() == expected.as_slice());
        let mut size = JsonSize(MAX_FILE_LEN - HEADER_LEN - TAG_LEN - 1);
        size.write_all(b"x").unwrap();
        assert_eq!(
            size.write_all(b"x").unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
        let block = "x".repeat(4096);
        let oversized = vec![block.as_str(); MAX_FILE_LEN / block.len()];
        assert!(matches!(
            encrypt(&key, &[3; 16], &oversized, access),
            Err(StorageError::TooLarge)
        ));
    }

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
    fn prepared_saves_are_bound_to_the_source_snapshot_and_drop_without_publishing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prepared.tockpaste");
        let locks = dir.path().join("locks");
        let mut vault = Vault::create(&path, "test", locks.clone()).unwrap();
        let record = |name| {
            Record::from_base32(
                "Service",
                name,
                "",
                "AAAAAAAAAAAAAAAA",
                Parameters::default(),
            )
            .unwrap()
        };
        let original = std::fs::read(&path).unwrap();
        let prepare = |v: &Vault, name| {
            v.record_snapshot()
                .prepare(RecordChange::Append(vec![record(name)]))
                .unwrap()
        };
        let cancelled = prepare(&vault, "cancelled");
        assert_eq!(Arc::strong_count(&vault.contents), 1);
        let temp = cancelled.temporary.path().to_owned();
        assert!(temp.is_file());
        drop(cancelled);
        assert!(!temp.exists());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(vault.records().is_empty());

        let late = prepare(&vault, "late");
        let first = prepare(&vault, "first");
        assert_eq!(Arc::strong_count(&vault.contents), 1);
        vault.commit_records(first).unwrap();
        let committed = std::fs::read(&path).unwrap();
        assert!(matches!(
            vault.commit_records(late),
            Err(StorageError::Changed)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), committed);
        assert_eq!(vault.records().len(), 1);
        assert_eq!(vault.records()[0].account(), "first");

        let pending = prepare(&vault, "second");
        std::fs::write(&path, b"external").unwrap();
        assert!(matches!(
            vault.commit_records(pending),
            Err(StorageError::Changed)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"external");
        assert_eq!(vault.records().len(), 1);
        std::fs::write(&path, committed).unwrap();

        let before_rotation = prepare(&vault, "stale key");
        vault.change_password("changed").unwrap();
        assert!(matches!(
            vault.commit_records(before_rotation),
            Err(StorageError::Changed)
        ));
        let reopened = Vault::open(&path, "changed", locks).unwrap();
        assert_eq!(reopened.records().len(), 1);
        assert_eq!(reopened.records()[0].account(), "first");
    }

    #[test]
    fn prepared_operations_preserve_order_and_reject_bad_indices() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("order.tockpaste");
        let locks = dir.path().join("locks");
        let mut vault = Vault::create(&path, "test", locks.clone()).unwrap();
        let record = |name| {
            Record::from_base32(
                "Service",
                name,
                "",
                "AAAAAAAAAAAAAAAA",
                Parameters::default(),
            )
            .unwrap()
        };
        for change in [
            RecordChange::Append(vec![record("a"), record("b"), record("c")]),
            RecordChange::Move { from: 0, to: 2 },
            RecordChange::Replace(0, record("B")),
            RecordChange::Remove(1),
        ] {
            let snapshot = vault.record_snapshot();
            assert!(std::ptr::eq(snapshot.records(), vault.records()));
            let write = snapshot.prepare(change).unwrap();
            vault.commit_records(write).unwrap();
        }
        for invalid in [
            RecordChange::Move { from: 2, to: 1 },
            RecordChange::Move { from: 0, to: 2 },
            RecordChange::Replace(2, record("invalid")),
            RecordChange::Remove(usize::MAX),
        ] {
            assert!(matches!(
                vault.record_snapshot().prepare(invalid),
                Err(StorageError::Changed)
            ));
        }
        let reopened = Vault::open(&path, "test", locks).unwrap();
        for v in [&vault, &reopened] {
            assert_eq!(
                v.records().iter().map(Record::account).collect::<Vec<_>>(),
                ["B", "a"]
            );
        }
    }

    #[test]
    fn record_changes_roll_back_on_conflict_and_move_buffers_on_commit() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("changes.tockpaste");
        let locks = directory.path().join("locks");
        let mut vault = Vault::create(&path, "test", locks.clone()).unwrap();
        let record = |name| {
            Record::from_base32(
                "Service",
                name,
                "",
                "JBSWY3DPEHPK3PXP",
                Parameters::default(),
            )
            .unwrap()
        };
        vault
            .replace_records(vec![record("a"), record("b"), record("c")])
            .unwrap();
        let first = vault.records()[0].account().as_ptr();
        let mut incoming = vec![record("skip"), record("d"), record("skip"), record("e")];
        let fourth = incoming[1].account().as_ptr();
        let updated = Parameters {
            digits: 8,
            ..Default::default()
        };
        let guard = lock_destination(&path).unwrap();
        let mut candidate = Some(record("pending"));
        assert!(matches!(
            vault.add_record(&mut candidate),
            Err(StorageError::Changed)
        ));
        assert_eq!(candidate.unwrap().account(), "pending");
        assert!(matches!(
            vault.edit_record(1, "New", "renamed", "Title", updated),
            Err(StorageError::Changed)
        ));
        assert!(matches!(vault.remove_record(1), Err(StorageError::Changed)));
        assert!(matches!(
            vault.move_record(0, 2),
            Err(StorageError::Changed)
        ));
        assert!(matches!(
            vault.move_record(2, 0),
            Err(StorageError::Changed)
        ));
        assert!(matches!(
            vault.append_selected(&mut incoming, &[1, 3]),
            Err(StorageError::Changed)
        ));
        assert_eq!(incoming.len(), 4);
        assert_eq!(incoming[1].account().as_ptr(), fourth);
        assert_eq!(
            vault
                .records()
                .iter()
                .map(Record::account)
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        assert!(vault.records()[1].same_otp(&record("b")));
        assert!(vault.records()[1].title().is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), vault.saved);
        drop(guard);

        assert!(vault.append_selected(&mut incoming, &[1, 1]).is_err());
        assert!(vault.append_selected(&mut incoming, &[4]).is_err());
        vault.append_selected(&mut incoming, &[1, 3]).unwrap();
        assert!(incoming.is_empty());
        assert_eq!(vault.records()[3].account().as_ptr(), fourth);
        vault
            .edit_record(1, "New", "renamed", "Title", updated)
            .unwrap();
        vault.move_record(0, 2).unwrap();
        vault.remove_record(1).unwrap();
        assert_eq!(vault.records()[1].account().as_ptr(), first);
        let reopened = Vault::open(&path, "test", locks).unwrap();
        assert_eq!(
            reopened
                .records()
                .iter()
                .map(Record::account)
                .collect::<Vec<_>>(),
            ["renamed", "a", "d", "e"]
        );
        let edited = &reopened.records()[0];
        assert_eq!(edited.title(), "Title");
        assert_eq!(edited.parameters().digits, 8);
        assert_eq!(edited.code_at(59).len(), 8);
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
