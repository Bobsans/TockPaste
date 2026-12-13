use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;
use tockpaste_core::Vault;
use zeroize::Zeroizing;

#[cfg(windows)]
use super::PasswordEntry;
use super::{Page, TockPaste};
use crate::locale::Message;
use crate::preferences::data_directory;
#[cfg(windows)]
use crate::system_unlock::{self, Binding, Ceremony, Enrollment};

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
    warning: Option<Message>,
}

impl From<Vault> for JobResult {
    fn from(vault: Vault) -> Self {
        Self {
            vault,
            warning: None,
        }
    }
}

impl TockPaste {
    pub fn busy(&self) -> bool {
        self.job.is_some()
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
        let (sender, receiver) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
        let viewport = if kind.is_quick() {
            ctx.viewport_id()
        } else {
            egui::ViewportId::ROOT
        };
        match std::thread::Builder::new()
            .name("vault".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run().map(Into::into)
                }))
                .unwrap_or(Err(Message::new("job_interrupted")));
                let _ = sender.send(result);
                repaint.request_repaint_of(viewport);
            }) {
            Ok(_) => {
                self.job = Some(Job {
                    kind,
                    receiver,
                    #[cfg(windows)]
                    ceremony: None,
                })
            }
            Err(_) => self.job_error(kind, Message::new("job_start_error")),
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

    fn apply_job_result(&mut self, kind: JobKind, JobResult { vault, warning }: JobResult) {
        match kind {
            JobKind::Open(UnlockTarget::Quick) => self.accept_quick_vault(vault),
            JobKind::Open(UnlockTarget::Dialog) | JobKind::Create => {
                self.replace_vault(vault);
                self.flash = None;
                self.query.clear();
                self.selected = 0;
                self.page = Page::Entries;
                self.preferences.last_file = self.path.clone();
                self.save_preferences();
            }
            JobKind::Password => {
                self.replace_vault(vault);
                self.flash = Some(match warning {
                    Some(warning) => (
                        Message::new("password_changed_warning").with_detail(warning),
                        true,
                    ),
                    None => (Message::new("password_changed"), false),
                });
            }
            #[cfg(windows)]
            JobKind::EnableHello => {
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
        let (window, ceremony) = match Ceremony::new(self.locale()).and_then(|ceremony| {
            let window = window.ok_or(Message::new("hello_window_unavailable"))?;
            Ok((window, ceremony))
        }) {
            Ok(ceremony) => ceremony,
            Err(error) => {
                self.job_error(kind, error);
                return;
            }
        };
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
                let warning = Enrollment::enable(&vault, window, ceremony)?;
                Ok(JobResult { vault, warning })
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
        self.dialog_error = None;
        #[cfg(windows)]
        if keep_hello {
            let window = self
                .dialog_frame
                .handle()
                .or_else(|| self.root_frame.handle());
            self.start_hello_job(ctx, JobKind::Password, window, move |window, ceremony| {
                let locks = vault_lock_directory()?;
                let mut vault = Vault::open(&path, &current, locks)?;
                drop(current);
                let previous = vault.key_version();
                let change = Vault::prepare_password_change(&new)?;
                drop(new);
                let enrollment = Enrollment::stage(vault.path(), window, ceremony, |key| {
                    change.seal_local_key(key)
                })?;
                ceremony.check()?;
                vault.apply_password_change(change)?;
                enrollment.commit();
                let warning = system_unlock::forget(vault.path(), previous).err();
                Ok(JobResult { vault, warning })
            });
            return;
        }
        #[cfg(not(windows))]
        let _ = keep_hello;
        self.start_job(ctx, JobKind::Password, move || {
            let mut vault = Vault::open(&path, &current, vault_lock_directory()?)?;
            #[cfg(windows)]
            let previous = vault.key_version();
            vault.change_password(&new)?;
            #[cfg(windows)]
            let warning = system_unlock::forget(vault.path(), previous).err();
            #[cfg(not(windows))]
            let warning = None;
            Ok(JobResult { vault, warning })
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
