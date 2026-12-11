use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use data_encoding::HEXLOWER;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tockpaste_core::{LocalKey, Vault};
use windows_sys::Win32::Foundation::NTE_NOT_FOUND;
use windows_sys::Win32::Networking::WindowsWebServices::WebAuthNDeletePlatformCredential;
use zeroize::Zeroizing;

use crate::locale::{Locale, Message};
use crate::preferences::data_directory;

mod profile;

const MAX_CREDENTIAL_ID: usize = 1024;
const MAX_BINDING_BYTES: u64 = 8192;
const UNAVAILABLE: Message = Message::new("hello_unavailable");
const FAILED: Message = Message::new("hello_failed");
const OUTDATED: Message = Message::new("hello_outdated");
const IO_ERROR: Message = Message::new("hello_io_error");
const REPAIR_REQUIRED: Message = Message::new("hello_repair_required");

pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(profile::available)
}

#[derive(Clone)]
pub struct Ceremony(Arc<CeremonyState>);

struct CeremonyState {
    consent: profile::ActiveConsent,
    cancelled: AtomicBool,
    locale: Locale,
}

impl Ceremony {
    pub fn new(locale: Locale) -> Result<Self, Message> {
        if !available() {
            return Err(UNAVAILABLE);
        }
        Ok(Self(Arc::new(CeremonyState {
            consent: Default::default(),
            cancelled: AtomicBool::new(false),
            locale,
        })))
    }

    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
        if let Some(consent) = self.0.consent.lock().expect("consent lock").take() {
            let _ = consent.Cancel();
        }
    }

    pub fn check(&self) -> Result<(), Message> {
        if self.0.cancelled.load(Ordering::Acquire) {
            return Err(FAILED);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
pub struct Binding {
    #[serde(flatten)]
    credential: Credential,
    local_key: LocalKey,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Credential {
    Profile {
        protected_key: Vec<u8>,
    },
    Legacy {
        credential_id: Vec<u8>,
        prf_input: [u8; 32],
    },
}

impl Credential {
    fn valid(&self) -> bool {
        match self {
            Self::Profile { protected_key } => (1..=4096).contains(&protected_key.len()),
            Self::Legacy { credential_id, .. } => valid_credential_id(credential_id.len()),
        }
    }

    fn retire(&self) -> bool {
        match self {
            Self::Legacy { credential_id, .. } if valid_credential_id(credential_id.len()) => {
                delete_credential(credential_id)
            }
            _ => true,
        }
    }
}

fn binding_path(path: &Path, version: [u8; 16]) -> io::Result<PathBuf> {
    let path = path.canonicalize()?;
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update(version);
    let data = data_directory().ok_or_else(|| io::Error::other("No application data directory"))?;
    Ok(data.join("hello").join(HEXLOWER.encode(&hash.finalize())))
}

pub fn configured(path: &Path) -> bool {
    Vault::file_key_version(path)
        .ok()
        .and_then(|version| binding_path(path, version).ok())
        .is_some_and(|path| path.is_file())
}

impl Binding {
    pub fn load(path: &Path) -> Result<Option<Self>, Message> {
        let version = Vault::file_key_version(path)?;
        let path = binding_path(path, version).map_err(|_| IO_ERROR)?;
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(IO_ERROR),
        };
        let mut contents = Vec::new();
        file.take(MAX_BINDING_BYTES + 1)
            .read_to_end(&mut contents)
            .map_err(|_| IO_ERROR)?;
        if contents.len() as u64 > MAX_BINDING_BYTES {
            return Err(OUTDATED);
        }
        let binding: Self = serde_json::from_slice(&contents).map_err(|_| OUTDATED)?;
        if !binding.credential.valid() || binding.local_key.key_version() != version {
            return Err(OUTDATED);
        }
        Ok(Some(binding))
    }

    pub fn needs_upgrade(&self) -> bool {
        matches!(&self.credential, Credential::Legacy { .. })
    }

    pub fn for_unlock(path: &Path) -> Result<Option<Self>, Message> {
        let binding = Self::load(path)?;
        if let Some(binding) = binding.as_ref() {
            binding.protected_key()?;
        }
        Ok(binding)
    }

    fn protected_key(&self) -> Result<&[u8], Message> {
        match &self.credential {
            Credential::Profile { protected_key } => Ok(protected_key),
            Credential::Legacy { .. } => Err(REPAIR_REQUIRED),
        }
    }

    pub fn open(
        &self,
        path: &Path,
        lock_directory: PathBuf,
        window: isize,
        ceremony: &Ceremony,
    ) -> Result<Vault, Message> {
        let protected_key = self.protected_key()?;
        profile::confirm(window, ceremony)?;
        let wrapping_key = profile::unprotect(protected_key)?;
        Vault::open_with_local_key(path, &self.local_key, &wrapping_key, lock_directory)
            .map_err(|_| OUTDATED)
    }
}

pub fn forget(path: &Path, version: [u8; 16]) -> Result<(), Message> {
    let path = binding_path(path, version).map_err(|_| IO_ERROR)?;
    let stored = File::open(&path)
        .ok()
        .and_then(|file| serde_json::from_reader::<_, Binding>(file.take(MAX_BINDING_BYTES)).ok());
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(IO_ERROR),
    }
    if let Some(binding) = stored
        && !binding.credential.retire()
    {
        return Err(Message::new("hello_remove_key_error"));
    }
    Ok(())
}

pub struct Enrollment {
    pending_path: Option<PathBuf>,
}

impl Enrollment {
    pub fn stage(
        path: &Path,
        window: isize,
        ceremony: &Ceremony,
        seal: impl FnOnce(&[u8; 32]) -> Result<LocalKey, tockpaste_core::StorageError>,
    ) -> Result<Self, Message> {
        let binding = Self::confirmed_binding(window, ceremony, seal)?;
        let (file, path) = Self::write(path, &binding).map_err(|_| IO_ERROR)?;
        file.persist_noclobber(&path).map_err(|_| IO_ERROR)?;
        Ok(Self {
            pending_path: Some(path),
        })
    }

    pub fn enable(
        vault: &Vault,
        window: isize,
        ceremony: &Ceremony,
    ) -> Result<Option<Message>, Message> {
        let path = vault.path();
        let previous = Binding::load(path)?;
        if previous
            .as_ref()
            .is_some_and(|binding| !binding.needs_upgrade())
        {
            return Ok(None);
        }
        let binding = Self::confirmed_binding(window, ceremony, |key| vault.seal_local_key(key))?;
        let (file, destination) = Self::write(path, &binding).map_err(|_| IO_ERROR)?;
        ceremony.check()?;
        if Vault::file_key_version(path).ok() != Some(vault.key_version()) {
            return Err(tockpaste_core::StorageError::Changed.into());
        }
        if let Some(previous) = previous {
            file.persist(destination).map_err(|_| IO_ERROR)?;
            if !previous.credential.retire() {
                return Ok(Some(Message::new("hello_remove_key_error")));
            }
        } else {
            file.persist_noclobber(destination).map_err(|_| IO_ERROR)?;
        }
        Ok(None)
    }

    fn confirmed_binding(
        window: isize,
        ceremony: &Ceremony,
        seal: impl FnOnce(&[u8; 32]) -> Result<LocalKey, tockpaste_core::StorageError>,
    ) -> Result<Binding, Message> {
        profile::confirm(window, ceremony)?;
        let mut key = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *key).map_err(|_| Message::new("hello_random_key_error"))?;
        let protected_key = profile::protect(&mut key)?;
        let local_key = seal(&key)?;
        Ok(Binding {
            credential: Credential::Profile { protected_key },
            local_key,
        })
    }

    fn write(path: &Path, binding: &Binding) -> io::Result<(tempfile::NamedTempFile, PathBuf)> {
        let path = binding_path(path, binding.local_key.key_version())?;
        let directory = path.parent().expect("binding within data directory");
        fs::create_dir_all(directory)?;
        let mut temp = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut temp, binding)?;
        temp.flush()?;
        temp.as_file().sync_all()?;
        Ok((temp, path))
    }

    pub fn commit(mut self) {
        self.pending_path = None;
    }
}

impl Drop for Enrollment {
    fn drop(&mut self) {
        if let Some(path) = self.pending_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn delete_credential(id: &[u8]) -> bool {
    // SAFETY: The input describes the credential ID bytes for the duration of the call.
    let status = unsafe { WebAuthNDeletePlatformCredential(id.len() as u32, id.as_ptr()) };
    // Windows returns NTE_NOT_FOUND if the user has already deleted the passkey.
    status == 0 || status == NTE_NOT_FOUND
}

fn valid_credential_id(len: usize) -> bool {
    (1..=MAX_CREDENTIAL_ID).contains(&len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn existing_passkey_binding_can_be_replaced_by_a_profile_binding() {
        let local_key = json!({
            "salt": vec![0; 16],
            "nonce": vec![0; 12],
            "ciphertext": vec![0; 48],
        });
        let legacy = serde_json::from_value::<Binding>(json!({
            "credential_id": vec![3; 32],
            "prf_input": vec![4; 32],
            "local_key": local_key,
        }))
        .unwrap();
        assert!(legacy.needs_upgrade());
        assert!(legacy.credential.valid());
        assert_eq!(legacy.protected_key().unwrap_err(), REPAIR_REQUIRED);

        let replacement = Binding {
            credential: Credential::Profile {
                protected_key: vec![5; 64],
            },
            local_key: legacy.local_key,
        };
        let reopened: Binding =
            serde_json::from_slice(&serde_json::to_vec(&replacement).unwrap()).unwrap();
        assert!(!reopened.needs_upgrade());
        assert!(reopened.credential.valid());
        assert_eq!(reopened.protected_key().unwrap(), &[5; 64]);
        assert_eq!(reopened.local_key.key_version(), [0; 16]);
    }
}
