use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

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

#[cfg(all(test, feature = "store-tools"))]
pub fn available() -> bool {
    profile::availability() == Availability::Available
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Available,
    NotConfigured,
    Unavailable,
    Failed,
}

#[derive(Default)]
pub struct AvailabilityCheck {
    cached: Option<Availability>,
    pending: Option<mpsc::Receiver<Availability>>,
    stale: bool,
}

impl AvailabilityCheck {
    pub fn invalidate(&mut self) {
        self.cached = None;
        self.stale = self.pending.is_some();
    }

    pub fn poll(&mut self, ctx: &eframe::egui::Context) -> Option<Availability> {
        self.poll_with(|| {
            let (send, receive) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::Builder::new()
                .name("hello-availability".into())
                .spawn(move || {
                    let status = std::panic::catch_unwind(profile::availability)
                        .unwrap_or(Availability::Failed);
                    if send.send(status).is_ok() {
                        ctx.request_repaint_of(eframe::egui::ViewportId::ROOT);
                    }
                })
                .ok()?;
            Some(receive)
        })
    }

    fn poll_with(
        &mut self,
        start: impl FnOnce() -> Option<mpsc::Receiver<Availability>>,
    ) -> Option<Availability> {
        if let Some(rx) = &self.pending {
            let status = match rx.try_recv() {
                Ok(status) => status,
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => Availability::Failed,
            };
            self.pending = None;
            if !std::mem::take(&mut self.stale) {
                self.cached = Some(status);
            }
        }
        if self.cached.is_none() {
            self.pending = start();
            if self.pending.is_none() {
                self.cached = Some(Availability::Failed);
            }
        }
        self.cached
    }
}

#[derive(Clone)]
pub struct Ceremony(Arc<CeremonyState>);

struct CeremonyState {
    consent: profile::ActiveConsent,
    cancelled: AtomicBool,
    locale: Locale,
}

impl Ceremony {
    pub fn new(locale: Locale) -> Self {
        // Only a live verification result can authorize an operation. The
        // settings availability indicator is advisory and may be out of date.
        Self(Arc::new(CeremonyState {
            consent: Default::default(),
            cancelled: AtomicBool::new(false),
            locale,
        }))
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

// Unlike password rotation, enabling Hello uses the current key version.
// The final name would make this binding immediately usable.
pub struct PendingEnable {
    file: tempfile::NamedTempFile,
    destination: PathBuf,
    previous: Option<Credential>,
}

impl PendingEnable {
    pub fn commit(self, vault: &Vault) -> Result<Option<Message>, Message> {
        if Vault::file_key_version(vault.path()).ok() != Some(vault.key_version()) {
            return Err(tockpaste_core::StorageError::Changed.into());
        }
        if let Some(previous) = self.previous {
            self.file.persist(self.destination).map_err(|_| IO_ERROR)?;
            if !previous.retire() {
                return Ok(Some(Message::new("hello_remove_key_error")));
            }
        } else {
            self.file
                .persist_noclobber(self.destination)
                .map_err(|_| IO_ERROR)?;
        }
        Ok(None)
    }

    #[cfg(test)]
    pub(crate) fn simulated(file: tempfile::NamedTempFile, destination: PathBuf) -> Self {
        Self {
            file,
            destination,
            previous: None,
        }
    }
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

    pub fn prepare_enable(
        vault: &Vault,
        window: isize,
        ceremony: &Ceremony,
    ) -> Result<Option<PendingEnable>, Message> {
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
        Ok(Some(PendingEnable {
            file,
            destination,
            previous: previous.map(|binding| binding.credential),
        }))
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
    fn pending_setup_rechecks_the_vault_and_preserves_a_competing_binding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.tockpaste");
        let vault = Vault::create(&path, "test", dir.path().join("locks")).unwrap();
        let prepare = |name| {
            PendingEnable::simulated(
                tempfile::NamedTempFile::new_in(dir.path()).unwrap(),
                dir.path().join(name),
            )
        };
        let competing = prepare("binding");
        fs::write(&competing.destination, b"other").unwrap();
        assert_eq!(competing.commit(&vault), Err(IO_ERROR));
        assert_eq!(fs::read(dir.path().join("binding")).unwrap(), b"other");

        let stale = prepare("stale");
        fs::write(&path, b"external change").unwrap();
        assert_eq!(stale.commit(&vault), Err(Message::new("storage_changed")));
        assert!(!dir.path().join("stale").exists());
    }

    #[test]
    #[ignore = "requests Windows Hello consent for a temporary synthetic vault"]
    fn interactive_hello_unlock() {
        use eframe::egui;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        assert_eq!(profile::availability(), Availability::Available);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.tockpaste");
        let locks = directory.path().join("locks");
        let vault = Vault::create(&path, "temporary local test", locks.clone()).unwrap();
        let mut key = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *key).unwrap();
        let binding = Binding {
            credential: Credential::Profile {
                protected_key: profile::protect(&mut key).unwrap(),
            },
            local_key: vault.seal_local_key(&key).unwrap(),
        };
        drop(key);
        drop(vault);
        let ceremony = Ceremony::new(Locale::from_code("ru"));
        let consent = ceremony.clone();
        let (send, receive) = std::sync::mpsc::channel();
        struct Check {
            start: Option<Box<dyn FnOnce(isize)>>,
            done: Arc<AtomicBool>,
        }
        impl eframe::App for Check {
            fn ui(&mut self, root_ui: &mut egui::Ui, frame: &mut eframe::Frame) {
                let ctx = &root_ui.ctx().clone();
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
                    ui.heading("TockPaste · Windows Hello");
                    ui.label("Verify access to a temporary test vault");
                });
                if self.done.load(Ordering::Acquire) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else if ctx.cumulative_frame_nr() > 0
                    && let Some(start) = self.start.take()
                {
                    let RawWindowHandle::Win32(handle) = frame.window_handle().unwrap().as_raw()
                    else {
                        unreachable!()
                    };
                    start(handle.hwnd.get());
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        let done = Arc::new(AtomicBool::new(false));
        let finished = done.clone();
        let start = Box::new(move |window| {
            std::thread::spawn(move || {
                let _directory = directory;
                let result = binding.open(&path, locks, window, &consent).map(|_| ());
                let _ = send.send(result);
                finished.store(true, Ordering::Release);
            });
        });
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([410., 110.]),
            event_loop_builder: Some(Box::new(|builder| {
                use winit::platform::windows::EventLoopBuilderExtWindows;
                builder.with_any_thread(true);
            })),
            ..Default::default()
        };
        eframe::run_native(
            "TockPaste · Windows Hello test",
            options,
            Box::new(move |_| {
                Ok(Box::new(Check {
                    start: Some(start),
                    done,
                }))
            }),
        )
        .unwrap();
        ceremony.cancel();
        receive
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap();
    }

    #[test]
    fn availability_refreshes_without_overlapping_or_reusing_stale_checks() {
        let mut check = AvailabilityCheck::default();
        let (first, rx) = mpsc::channel();
        assert_eq!(check.poll_with(|| Some(rx)), None);
        assert_eq!(check.poll_with(|| panic!("duplicate request")), None);
        first.send(Availability::NotConfigured).unwrap();
        assert_eq!(
            check.poll_with(|| panic!()),
            Some(Availability::NotConfigured)
        );
        assert_eq!(
            check.poll_with(|| panic!()),
            Some(Availability::NotConfigured)
        );
        for state in [
            Availability::Available,
            Availability::Unavailable,
            Availability::Failed,
            Availability::Available,
        ] {
            check.invalidate();
            let (send, rx) = mpsc::channel();
            assert_eq!(check.poll_with(|| Some(rx)), None);
            send.send(state).unwrap();
            assert_eq!(check.poll_with(|| panic!()), Some(state));
        }
        check.invalidate();
        let (old, rx) = mpsc::channel();
        assert_eq!(check.poll_with(|| Some(rx)), None);
        check.invalidate();
        assert_eq!(
            check.poll_with(|| panic!("old check still in flight")),
            None
        );
        old.send(Availability::NotConfigured).unwrap();
        let (fresh, rx) = mpsc::channel();
        assert_eq!(check.poll_with(|| Some(rx)), None);
        fresh.send(Availability::Available).unwrap();
        assert_eq!(check.poll_with(|| panic!()), Some(Availability::Available));
    }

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
