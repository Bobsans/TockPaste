use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;
use tockpaste_core::{AccessMode, PasswordChange, Vault};
use zeroize::Zeroizing;

use super::{Dialog, Page, PasswordEntry, TockPaste};
use crate::locale::Message;
use crate::preferences::data_directory;
#[cfg(windows)]
use crate::system_unlock::{self, Binding, Ceremony, Enrollment, PendingEnable};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UnlockTarget {
    Dialog,
    Quick,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Open(UnlockTarget),
    Create,
    Password,
    ConfirmSession,
    #[cfg(windows)]
    EnableHello,
}

impl JobKind {
    fn is_quick(self) -> bool {
        self == Self::Open(UnlockTarget::Quick)
    }
}

pub(super) struct Job {
    kind: JobKind,
    receiver: Receiver<Result<JobResult, Message>>,
    #[cfg(windows)]
    ceremony: Option<Ceremony>,
}

struct JobResult {
    vault: Vault,
    #[cfg(windows)]
    enable: Option<PendingEnable>,
    rotation: Option<Rotation>,
}

struct Rotation {
    change: PasswordChange,
    #[cfg(windows)]
    enrollment: Option<Enrollment>,
}

impl Rotation {
    fn commit(self, vault: &mut Vault) -> Result<Option<Message>, Message> {
        #[cfg(windows)]
        let previous = vault.key_version();
        vault.apply_password_change(self.change)?;
        #[cfg(windows)]
        {
            if let Some(enrollment) = self.enrollment {
                enrollment.commit();
            }
            Ok(system_unlock::forget(vault.path(), previous).err())
        }
        #[cfg(not(windows))]
        Ok(None)
    }
}

impl From<Vault> for JobResult {
    fn from(vault: Vault) -> Self {
        Self {
            vault,
            #[cfg(windows)]
            enable: None,
            rotation: None,
        }
    }
}

pub(super) fn spawn_worker<T: Send + 'static>(
    ctx: &egui::Context,
    viewport: egui::ViewportId,
    run: impl FnOnce() -> Result<T, Message> + Send + 'static,
) -> Result<Receiver<Result<T, Message>>, Message> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let repaint = ctx.clone();
    std::thread::Builder::new()
        .name("vault".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                .unwrap_or(Err(Message::new("job_interrupted")));
            let _ = sender.send(result);
            repaint.request_repaint_of(viewport);
        })
        .map_err(|_| Message::new("job_start_error"))?;
    Ok(receiver)
}

impl TockPaste {
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.saving_records()
    }

    pub fn quick_busy(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.kind.is_quick())
    }

    fn start_job<T: Into<JobResult>>(
        &mut self,
        ctx: &egui::Context,
        kind: JobKind,
        run: impl FnOnce() -> Result<T, Message> + Send + 'static,
    ) {
        if self.busy() {
            return;
        }
        let viewport = if kind.is_quick() {
            ctx.viewport_id()
        } else {
            egui::ViewportId::ROOT
        };
        match spawn_worker(ctx, viewport, move || run().map(Into::into)) {
            Ok(receiver) => {
                self.job = Some(Job {
                    kind,
                    receiver,
                    #[cfg(windows)]
                    ceremony: None,
                })
            }
            Err(error) => self.job_error(kind, error),
        }
    }

    fn job_error(&mut self, kind: JobKind, error: Message) {
        match kind {
            JobKind::Open(UnlockTarget::Quick) => {
                if let Some(quick) = &mut self.quick {
                    quick.error = Some(error);
                    quick.focus_field = true;
                }
            }
            _ => {
                self.dialog_error = Some(error);
                self.focus_dialog = true;
            }
        }
    }

    pub fn finish_job(&mut self, ctx: &egui::Context) {
        if self.saving_records() {
            self.finish_record_save(ctx);
            return;
        }
        let Some(job) = &self.job else { return };
        let Some(result) = job.poll() else { return };
        let kind = job.kind;
        if self.hello_pending(UnlockTarget::Quick) {
            if let Some(quick) = self.quick.as_mut() {
                quick.refocus();
            }
            ctx.send_viewport_cmd_to(crate::views::quick_id(), egui::ViewportCommand::Focus);
        }
        self.job = None;
        match result {
            Err(error) => self.job_error(kind, error),
            Ok(result) => self.apply_job_result(kind, result),
        }
        self.platform.set_tray_unlocked(self.vault.is_some());
        if kind.is_quick() && ctx.viewport_id() != egui::ViewportId::ROOT {
            self.platform.repaint_main(ctx);
        }
    }

    fn apply_job_result(&mut self, kind: JobKind, result: JobResult) {
        let JobResult {
            vault, rotation, ..
        } = result;
        match kind {
            JobKind::Open(UnlockTarget::Quick) => self.accept_quick_vault(vault),
            JobKind::ConfirmSession => {
                // Only commit on the UI thread, while the requesting dialog is still active.
                if !matches!(self.dialog, Some(Dialog::ConfirmSession(_))) {
                    return;
                }
                let Some(current) = self.vault.as_mut().filter(|v| {
                    v.access_mode() == AccessMode::EveryRequest && v.same_snapshot(&vault)
                }) else {
                    self.job_error(kind, Message::new("storage_changed"));
                    return;
                };
                match current.set_access_mode(AccessMode::Session) {
                    Ok(()) => {
                        self.dialog = None;
                        self.dialog_error = None;
                    }
                    Err(error) => self.job_error(kind, error.into()),
                }
            }
            JobKind::Open(UnlockTarget::Dialog) | JobKind::Create => {
                self.replace_vault(vault);
                self.flash = None;
                self.query.clear();
                self.selected = 0;
                self.page = Page::Entries;
                if self.restrict_code_display() || self.preferences.last_file != self.path {
                    self.preferences.last_file = self.path.clone();
                    self.save_preferences();
                }
            }
            JobKind::Password => {
                // Lock and commit run on the same thread. A detached worker can
                // only prepare a change, never publish it after cancellation.
                if !matches!(self.dialog, Some(Dialog::Password { .. })) {
                    return;
                }
                let Some(current) = self.vault.as_mut().filter(|v| v.same_snapshot(&vault)) else {
                    self.job_error(kind, Message::new("storage_changed"));
                    return;
                };
                let Some(rotation) = rotation else {
                    self.job_error(kind, Message::new("job_interrupted"));
                    return;
                };
                let warning = match rotation.commit(current) {
                    Ok(warning) => warning,
                    Err(error) => {
                        self.job_error(kind, error);
                        return;
                    }
                };
                self.dialog = None;
                self.dialog_error = None;
                self.password_notice = Some(match warning {
                    Some(warning) => (
                        Message::new("password_changed_warning").with_detail(warning),
                        true,
                    ),
                    None => (Message::new("password_changed"), false),
                });
            }
            #[cfg(windows)]
            JobKind::EnableHello => {
                // Only this thread can publish a binding or lock the vault.
                if !matches!(self.dialog, Some(Dialog::EnableHello(_))) {
                    return;
                }
                let Some(current) = self.vault.as_ref().filter(|v| v.same_snapshot(&vault)) else {
                    self.job_error(kind, Message::new("storage_changed"));
                    return;
                };
                let warning = match result.enable {
                    Some(pending) => match pending.commit(current) {
                        Ok(warning) => warning,
                        Err(error) => {
                            self.job_error(kind, error);
                            return;
                        }
                    },
                    None => None,
                };
                self.dialog = None;
                self.dialog_error = None;
                self.flash = Some(match warning {
                    Some(warning) => (
                        Message::new("hello_enabled_warning").with_detail(warning),
                        true,
                    ),
                    None => (Message::new("hello_enabled"), false),
                });
            }
        }
    }

    fn replace_vault(&mut self, vault: Vault) {
        self.path = Some(vault.path().into());
        self.vault = Some(vault);
        self.invalidate_record_filters();
        self.dialog = None;
        self.dialog_error = None;
    }

    pub(super) fn cancel_job(&mut self) {
        self.cancel_record_save();
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.kind == JobKind::Password)
        {
            self.password_notice = Some((Message::new("password_change_cancelled"), false));
        }
        #[cfg(windows)]
        if let Some(ceremony) = self.job.as_ref().and_then(|job| job.ceremony.as_ref()) {
            ceremony.cancel();
        }
        self.job = None;
    }

    pub fn hello_pending(&self, target: UnlockTarget) -> bool {
        #[cfg(windows)]
        return self
            .job
            .as_ref()
            .is_some_and(|job| job.kind == JobKind::Open(target) && job.ceremony.is_some());
        #[cfg(not(windows))]
        {
            let _ = target;
            false
        }
    }

    pub fn hello_configured(&self, path: Option<&Path>) -> bool {
        #[cfg(windows)]
        return path.is_some_and(system_unlock::configured);
        #[cfg(not(windows))]
        {
            let _ = path;
            false
        }
    }

    #[cfg(windows)]
    fn start_hello_job<T: Into<JobResult>>(
        &mut self,
        ctx: &egui::Context,
        kind: JobKind,
        window: Option<isize>,
        run: impl FnOnce(isize, &Ceremony) -> Result<T, Message> + Send + 'static,
    ) {
        if self.busy() {
            return;
        }
        let Some(window) = window else {
            self.job_error(kind, Message::new("hello_window_unavailable"));
            return;
        };
        let ceremony = Ceremony::new(self.locale());
        let worker_ceremony = ceremony.clone();
        self.start_job(ctx, kind, move || run(window, &worker_ceremony));
        if let Some(job) = self.job.as_mut() {
            job.ceremony = Some(ceremony);
        }
    }

    #[cfg(windows)]
    pub fn hello_unlock(&mut self, ctx: &egui::Context, target: UnlockTarget, path: PathBuf) {
        let kind = JobKind::Open(target);
        let binding = match Binding::for_unlock(&path) {
            Ok(Some(binding)) => binding,
            Ok(None) => return,
            Err(error) => {
                self.job_error(kind, error);
                return;
            }
        };
        let window = if target == UnlockTarget::Quick {
            if let Some(quick) = self.quick.as_mut() {
                quick.error = None;
                quick.password = PasswordEntry::default();
            }
            self.quick_frame
                .handle()
                .or_else(|| self.root_frame.handle())
        } else {
            self.dialog_error = None;
            self.root_frame.handle()
        };
        self.start_hello_job(ctx, kind, window, move |window, ceremony| {
            let locks = vault_lock_directory()?;
            binding.open(&path, locks, window, ceremony)
        });
    }

    #[cfg(windows)]
    pub fn enable_hello(&mut self, ctx: &egui::Context, password: Zeroizing<String>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.dialog_error = None;
        let window = self
            .dialog_frame
            .handle()
            .or_else(|| self.root_frame.handle());
        self.start_hello_job(
            ctx,
            JobKind::EnableHello,
            window,
            move |window, ceremony| {
                let locks = vault_lock_directory()?;
                let vault = Vault::open(&path, &password, locks)?;
                drop(password);
                let enable = Enrollment::prepare_enable(&vault, window, ceremony)?;
                Ok(JobResult {
                    vault,
                    enable,
                    rotation: None,
                })
            },
        );
    }

    #[cfg(windows)]
    pub fn disable_hello(&mut self) {
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        self.flash = Some(
            match system_unlock::forget(vault.path(), vault.key_version()) {
                Ok(()) => (Message::new("hello_disabled"), false),
                Err(error) => (error, true),
            },
        );
    }

    fn restrict_code_display(&mut self) -> bool {
        let Some(vault) = self.vault.as_ref() else {
            return false;
        };
        let mode = self
            .preferences
            .code_display
            .for_access(vault.access_mode());
        let changed = self.preferences.code_display != mode;
        self.preferences.code_display = mode;
        changed
    }

    pub fn toggle_per_code(&mut self) {
        let Some(vault) = self.vault.as_mut() else {
            return;
        };
        if vault.access_mode() == AccessMode::EveryRequest {
            self.set_dialog(Dialog::ConfirmSession(PasswordEntry::default()));
        } else {
            match vault.set_access_mode(AccessMode::EveryRequest) {
                Ok(()) => {
                    self.close_quick();
                    self.revealed_code = None;
                    if self.restrict_code_display() {
                        self.save_preferences();
                    }
                }
                Err(error) => self.flash = Some((error.into(), true)),
            }
        }
    }

    pub fn confirm_session(&mut self, ctx: &egui::Context, password: Zeroizing<String>) {
        let Some(vault) = &self.vault else { return };
        let path = vault.path().to_owned();
        self.dialog_error = None;
        self.start_job(ctx, JobKind::ConfirmSession, move || {
            Ok(Vault::open(&path, &password, vault_lock_directory()?)?)
        });
    }

    pub fn unlock(&mut self, ctx: &egui::Context, password: Zeroizing<String>) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.switch(ctx, path, password);
    }

    pub fn switch(&mut self, ctx: &egui::Context, path: PathBuf, password: Zeroizing<String>) {
        self.dialog_error = None;
        self.open_with_password(ctx, UnlockTarget::Dialog, path, password);
    }

    pub fn quick_unlock(&mut self, ctx: &egui::Context) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let Some(quick) = &mut self.quick else { return };
        let password = std::mem::take(&mut quick.password).value;
        quick.error = None;
        self.open_with_password(ctx, UnlockTarget::Quick, path, password);
    }

    fn open_with_password(
        &mut self,
        ctx: &egui::Context,
        target: UnlockTarget,
        path: PathBuf,
        password: Zeroizing<String>,
    ) {
        self.start_job(ctx, JobKind::Open(target), move || {
            Ok(Vault::open(&path, &password, vault_lock_directory()?)?)
        });
    }

    pub fn create(&mut self, ctx: &egui::Context, path: PathBuf, password: Zeroizing<String>) {
        self.dialog_error = None;
        self.start_job(ctx, JobKind::Create, move || {
            Ok(Vault::create(&path, &password, vault_lock_directory()?)?)
        });
    }

    pub fn rotate_password(
        &mut self,
        ctx: &egui::Context,
        current: Zeroizing<String>,
        new: Zeroizing<String>,
        keep_hello: bool,
    ) {
        let Some(path) = self.path.clone() else {
            return;
        };
        self.password_notice = None;
        self.dialog_error = None;
        #[cfg(windows)]
        if keep_hello {
            let window = self
                .dialog_frame
                .handle()
                .or_else(|| self.root_frame.handle());
            self.start_hello_job(ctx, JobKind::Password, window, move |window, ceremony| {
                let locks = vault_lock_directory()?;
                let vault = Vault::open(&path, &current, locks)?;
                drop(current);
                let change = Vault::prepare_password_change(&new)?;
                drop(new);
                let enrollment = Enrollment::stage(vault.path(), window, ceremony, |key| {
                    change.seal_local_key(key)
                })?;
                ceremony.check()?;
                Ok(JobResult {
                    vault,
                    enable: None,
                    rotation: Some(Rotation {
                        change,
                        enrollment: Some(enrollment),
                    }),
                })
            });
            return;
        }
        #[cfg(not(windows))]
        let _ = keep_hello;
        self.start_job(ctx, JobKind::Password, move || {
            let vault = Vault::open(&path, &current, vault_lock_directory()?)?;
            drop(current);
            let change = Vault::prepare_password_change(&new)?;
            Ok(JobResult {
                vault,
                #[cfg(windows)]
                enable: None,
                rotation: Some(Rotation {
                    change,
                    #[cfg(windows)]
                    enrollment: None,
                }),
            })
        });
    }
}

impl Job {
    fn poll(&self) -> Option<Result<JobResult, Message>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Disconnected) => Some(Err(Message::new("job_interrupted"))),
            Err(TryRecvError::Empty) => None,
        }
    }
}

fn vault_lock_directory() -> Result<PathBuf, Message> {
    data_directory()
        .map(|directory| directory.join("locks"))
        .ok_or_else(|| Message::new("data_directory_unavailable"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Quick;
    use crate::preferences::Preferences;
    use tockpaste_core::AccessMode;

    fn app_with_panel(ctx: &egui::Context) -> TockPaste {
        let mut app = TockPaste::new(
            ctx,
            Preferences {
                last_file: Some("example.tockpaste".into()),
                hotkey: String::new(),
                show_tray_icon: false,
                ..Default::default()
            },
        );
        app.dialog = None;
        app.quick = Some(Quick::default());
        app
    }

    fn pending_job(
        app: &mut TockPaste,
        kind: JobKind,
    ) -> mpsc::SyncSender<Result<JobResult, Message>> {
        let (sender, receiver) = mpsc::sync_channel(1);
        app.job = Some(Job {
            kind,
            receiver,
            #[cfg(windows)]
            ceremony: None,
        });
        sender
    }

    #[test]
    fn closing_panel_cancels_only_its_own_unlock() {
        let ctx = egui::Context::default();
        let mut app = app_with_panel(&ctx);
        let sender = pending_job(&mut app, JobKind::Open(UnlockTarget::Quick));
        app.finish_job(&ctx);
        assert!(app.quick_busy());
        app.close_quick();
        assert!(!app.busy());
        assert!(sender.send(Err(Message::new("job_interrupted"))).is_err());

        app.quick = Some(Quick::default());
        let sender = pending_job(&mut app, JobKind::Open(UnlockTarget::Dialog));
        app.close_quick();
        assert!(app.busy());
        drop(sender);
        app.finish_job(&ctx);
        assert_eq!(app.dialog_error, Some(Message::new("job_interrupted")));
        assert!(!app.busy());
    }

    #[test]
    fn interrupted_panel_unlock_keeps_the_error_in_the_panel() {
        let ctx = egui::Context::default();
        let mut app = app_with_panel(&ctx);
        app.quick.as_mut().unwrap().focus_field = false;
        drop(pending_job(&mut app, JobKind::Open(UnlockTarget::Quick)));
        app.finish_job(&ctx);
        assert!(!app.busy());
        assert!(app.dialog_error.is_none());
        let quick = app.quick.as_ref().unwrap();
        assert_eq!(quick.error, Some(Message::new("job_interrupted")));
        assert!(quick.focus_field);
    }

    #[cfg(windows)]
    #[test]
    fn lock_prevents_publication_of_a_pending_hello_binding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.tockpaste");
        let destination = dir.path().join("binding");
        let locks = dir.path().join("locks");
        let ctx = egui::Context::default();
        let mut app = app_with_panel(&ctx);
        app.vault = Some(Vault::create(&path, "test", locks.clone()).unwrap());
        for cancel in [true, false] {
            app.set_dialog(Dialog::EnableHello(PasswordEntry::default()));
            let sender = pending_job(&mut app, JobKind::EnableHello);
            let mut result = JobResult::from(Vault::open(&path, "test", locks.clone()).unwrap());
            let file = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
            let temp_path = file.path().to_owned();
            result.enable = Some(PendingEnable::simulated(file, destination.clone()));
            assert!(sender.send(Ok(result)).is_ok());
            assert!(!destination.exists());
            if cancel {
                app.lock();
            }
            app.finish_job(&ctx);
            assert!(!temp_path.exists());
            assert_eq!(destination.exists(), !cancel);
            if cancel {
                app.vault = Some(Vault::open(&path, "test", locks.clone()).unwrap());
            } else {
                app.lock();
                assert!(destination.exists());
            }
        }
    }

    #[test]
    fn lock_discards_prepared_rotation_and_preserves_a_committed_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.tockpaste");
        let locks = dir.path().join("locks");
        let vault = Vault::create(&path, "original", locks.clone()).unwrap();
        let original = std::fs::read(&path).unwrap();
        let ctx = egui::Context::default();
        let mut app = app_with_panel(&ctx);
        app.vault = Some(vault);
        for cancel in [true, false] {
            app.set_dialog(Dialog::Password {
                current: PasswordEntry::default(),
                new: PasswordEntry::default(),
                repeat: PasswordEntry::default(),
                keep_hello: false,
            });
            let sender = pending_job(&mut app, JobKind::Password);
            let mut result =
                JobResult::from(Vault::open(&path, "original", locks.clone()).unwrap());
            result.rotation = Some(Rotation {
                change: Vault::prepare_password_change("replacement").unwrap(),
                #[cfg(windows)]
                enrollment: None,
            });
            assert!(sender.send(Ok(result)).is_ok());
            if cancel {
                app.lock();
                app.finish_job(&ctx);
                assert!(app.vault.is_none() && !app.busy());
                assert_eq!(std::fs::read(&path).unwrap(), original);
                assert_eq!(
                    app.password_notice,
                    Some((Message::new("password_change_cancelled"), false))
                );
                app.vault = Some(Vault::open(&path, "original", locks.clone()).unwrap());
            } else {
                app.finish_job(&ctx);
                app.lock();
                assert!(app.vault.is_none());
                assert_eq!(
                    app.password_notice,
                    Some((Message::new("password_changed"), false))
                );
                assert!(Vault::open(&path, "replacement", locks.clone()).is_ok());
            }
        }
    }

    #[test]
    fn session_mode_requires_confirmation_for_the_current_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.tockpaste");
        let locks = dir.path().join("locks");
        let mut vault = Vault::create(&path, "test password", locks.clone()).unwrap();
        vault.set_access_mode(AccessMode::EveryRequest).unwrap();
        let ctx = egui::Context::default();
        let mut app = app_with_panel(&ctx);
        app.path = Some(vault.path().into());
        app.vault = Some(vault);
        let original = std::fs::read(&path).unwrap();
        app.toggle_per_code();
        assert!(app.quick.is_none());
        assert!(matches!(app.dialog, Some(Dialog::ConfirmSession(_))));
        assert_eq!(std::fs::read(&path).unwrap(), original);

        let verified = Vault::open(&path, "test password", locks.clone()).unwrap();
        app.dialog = None;
        app.apply_job_result(JobKind::ConfirmSession, verified.into());
        assert_eq!(std::fs::read(&path).unwrap(), original);

        app.toggle_per_code();
        let mut changed = Vault::open(&path, "test password", locks.clone()).unwrap();
        changed.replace_records(vec![]).unwrap();
        let updated = std::fs::read(&path).unwrap();
        app.apply_job_result(JobKind::ConfirmSession, changed.into());
        assert_eq!(app.dialog_error, Some(Message::new("storage_changed")));
        assert_eq!(std::fs::read(&path).unwrap(), updated);
        assert!(app.vault.as_ref().unwrap().access_mode() == AccessMode::EveryRequest);

        app.vault = Some(Vault::open(&path, "test password", locks.clone()).unwrap());
        app.toggle_per_code();
        for password in ["wrong password", "test password"] {
            app.confirm_session(&ctx, Zeroizing::new(password.into()));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while app.busy() {
                assert!(std::time::Instant::now() < deadline);
                app.finish_job(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            if password == "wrong password" {
                assert_eq!(
                    app.dialog_error,
                    Some(Message::new("storage_authentication"))
                );
                assert!(matches!(app.dialog, Some(Dialog::ConfirmSession(_))));
                assert_eq!(std::fs::read(&path).unwrap(), updated);
            }
        }
        assert!(app.dialog.is_none() && app.dialog_error.is_none());
        assert!(
            Vault::open(&path, "test password", locks)
                .unwrap()
                .access_mode()
                == AccessMode::Session
        );
    }

    #[test]
    fn revealing_a_protected_code_consumes_one_unlock_without_copying() {
        use crate::preferences::{CodeDisplay, Profile};
        use tockpaste_core::{Parameters, Record};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.tockpaste");
        let locks = directory.path().join("locks");
        let mut vault = Vault::create(&path, "test password", locks.clone()).unwrap();
        let record = Record::from_base32(
            "Example",
            "test@example.com",
            "",
            "JBSWY3DPEHPK3PXP",
            Parameters::default(),
        )
        .unwrap();
        vault.replace_records(vec![record.clone()]).unwrap();
        let ctx = egui::Context::default();
        let mut app = app_with_panel(&ctx);
        app.close_quick();
        app.path = Some(path.clone());
        app.vault = Some(vault);
        app.preferences.profile = Profile::Unreadable; // Never write the user's profile.
        app.preferences.code_display = CodeDisplay::OnDemand;
        app.toggle_code(&ctx);
        assert!(app.revealed_code.as_ref().unwrap().valid_for(
            0,
            &record,
            AccessMode::Session,
            Some(0)
        ));
        app.toggle_code(&ctx);
        assert!(app.revealed_code.is_none());
        app.preferences.code_display = CodeDisplay::Always;
        app.toggle_per_code();
        assert!(app.preferences.code_display == CodeDisplay::OnDemand);
        assert!(app.vault.as_ref().unwrap().access_mode() == AccessMode::EveryRequest);

        app.toggle_code(&ctx);
        assert!(!app.finish_code_request(&ctx));
        app.close_quick();
        assert!(app.revealed_code.is_none());
        app.toggle_code(&ctx);
        let kind = JobKind::Open(UnlockTarget::Quick);
        let error = Vault::open(&path, "wrong", locks.clone()).err().unwrap();
        app.job_error(kind, error.into());
        assert!(!app.finish_code_request(&ctx));
        assert!(app.revealed_code.is_none());
        let unlocked = Vault::open(&path, "test password", locks).unwrap();
        app.apply_job_result(kind, unlocked.into());
        let now = tockpaste_core::unix_time().unwrap();
        assert!(app.finish_code_request(&ctx));
        assert!(app.quick.is_none() && app.copied.is_none() && app.pending_copy.is_none());
        let grant = app.revealed_code.as_ref().unwrap();
        let matches =
            |index, time| grant.valid_for(index, &record, AccessMode::EveryRequest, Some(time));
        let now = if matches(0, now) {
            now
        } else {
            tockpaste_core::unix_time().unwrap()
        };
        assert!(matches(0, now));
        assert!(!matches(1, now));
        assert!(!matches(0, now + record.remaining(now)));
        app.lock();
        assert!(app.revealed_code.is_none());
    }

    #[test]
    fn only_session_unlock_survives_closing_the_panel() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.tockpaste");
        let vault = Vault::create(&path, "test password", directory.path().join("locks")).unwrap();
        let ctx = egui::Context::default();
        let mut app = app_with_panel(&ctx);
        let kind = JobKind::Open(UnlockTarget::Quick);
        app.apply_job_result(kind, vault.into());
        assert!(app.quick_vault().is_some());
        app.close_quick();
        let mut vault = app.vault.take().unwrap();
        vault.set_access_mode(AccessMode::EveryRequest).unwrap();
        app.quick = Some(Quick::default());
        app.apply_job_result(kind, vault.into());
        assert!(app.quick_vault().is_some());
        assert!(app.vault.is_none());
        app.close_quick();
        app.quick = Some(Quick::default());
        assert!(app.quick_vault().is_none());
    }
}
