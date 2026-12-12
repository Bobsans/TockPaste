use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui;
use tockpaste_core::{AccessMode, Parameters, Record, Vault, unix_time};
use zeroize::Zeroizing;

use crate::locale::{Locale, Message};
use crate::platform::{Command, Platform};
use crate::preferences::{Preferences, data_directory};
use crate::qr_import::QrImport;
#[cfg(windows)]
use crate::system_unlock::{self, Binding, Ceremony, Enrollment};
use crate::views::RecordFilter;
#[cfg(windows)]
use crate::window::DesktopCopyToast as CopyToast;
use crate::window::{self, NativeFrame};

const COPY_TOAST_DURATION: Duration = Duration::from_millis(1800);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Entries,
    Settings,
}

#[derive(Default)]
pub struct PasswordEntry {
    pub value: Zeroizing<String>,
    pub reveal: bool,
}

pub struct RecordDraft {
    pub service: String,
    pub account: String,
    pub title: String,
    pub parameters: Parameters,
    pub source: ImportSource,
    pub pending_source: Option<ImportSource>,
    pub input: Zeroizing<String>,
    pub preview: Option<Record>,
    pub qr: QrImport,
    pub edit_index: Option<usize>,
    pub advanced: bool,
}

impl RecordDraft {
    pub fn new() -> Self {
        Self {
            service: String::new(),
            account: String::new(),
            title: String::new(),
            parameters: Parameters::default(),
            source: ImportSource::Manual,
            pending_source: None,
            input: Zeroizing::default(),
            preview: None,
            qr: QrImport::default(),
            edit_index: None,
            advanced: false,
        }
    }

    pub fn edit(index: usize, record: &Record) -> Self {
        let mut draft = Self::new();
        draft.load_record(record.clone());
        draft.edit_index = Some(index);
        draft
    }

    pub fn load_record(&mut self, record: Record) {
        self.service = record.service().into();
        self.account = record.account().into();
        self.title = record.title().into();
        self.parameters = record.parameters();
        self.input = Zeroizing::default();
        self.preview = Some(record);
        self.advanced = true;
    }

    pub fn record(&self) -> Result<Record, tockpaste_core::RecordError> {
        if let Some(record) = &self.preview {
            let mut record = record.clone();
            record.update(&self.service, &self.account, &self.title, self.parameters)?;
            Ok(record)
        } else {
            Record::from_base32(
                &self.service,
                &self.account,
                &self.title,
                &self.input,
                self.parameters,
            )
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ImportSource {
    Manual,
    Link,
    Qr,
}

pub enum Dialog {
    Unlock(PasswordEntry),
    Open {
        path: PathBuf,
        password: PasswordEntry,
    },
    Create {
        path: PathBuf,
        password: PasswordEntry,
        repeat: PasswordEntry,
    },
    Record(Box<RecordDraft>),
    Remove(usize),
    Password {
        current: PasswordEntry,
        new: PasswordEntry,
        repeat: PasswordEntry,
        keep_hello: bool,
    },
    #[cfg(windows)]
    EnableHello(PasswordEntry),
}

pub struct Quick {
    pub query: String,
    pub selected: usize,
    pub record_filter: RecordFilter,
    pub password: PasswordEntry,
    pub session: Option<Vault>,
    pub error: Option<Message>,
    pub waiting: Option<WaitForCode>,
    pub focus_field: bool,
    #[cfg(windows)]
    pub try_hello: bool,
    copy_target: Option<Record>,
    focused_once: bool,
    focus_lost_at: Option<Instant>,
}

pub enum MainFocus {
    Hidden,
    Visible,
    Focused { pointer_down: bool },
}

#[derive(Clone, Copy)]
pub struct WaitForCode {
    pub index: usize,
    pub ready_at: u64,
    pub expires_at: Instant,
}

impl Default for Quick {
    fn default() -> Self {
        Self {
            query: String::new(),
            selected: 0,
            record_filter: RecordFilter::default(),
            password: PasswordEntry::default(),
            session: None,
            error: None,
            waiting: None,
            focus_field: true,
            #[cfg(windows)]
            try_hello: true,
            copy_target: None,
            focused_once: false,
            focus_lost_at: None,
        }
    }
}

impl Quick {
    fn vault<'a>(&'a self, main: Option<&'a Vault>) -> Option<&'a Vault> {
        self.session
            .as_ref()
            .or_else(|| main.filter(|vault| vault.access_mode() == AccessMode::Session))
    }

    fn take_requested_index(&mut self, main: Option<&Vault>) -> Option<Result<usize, Message>> {
        let target = self.copy_target.as_ref()?;
        let index = self
            .vault(main)?
            .records()
            .iter()
            .position(|record| record.same_otp(target));
        self.copy_target = None;
        Some(index.ok_or(Message::new("selected_record_changed")))
    }

    pub fn refocus(&mut self) {
        self.focused_once = false;
        self.focus_lost_at = None;
    }

    pub fn dismiss_on_focus_change(
        &mut self,
        focused: bool,
        events: &[egui::Event],
        main: MainFocus,
        now: Instant,
    ) -> (bool, bool) {
        if !self.lost_focus(focused, events) {
            self.focus_lost_at = None;
            return (false, false);
        }
        // A click on the main window's Close button activates that window before releasing it.
        let started = *self.focus_lost_at.get_or_insert(now);
        let elapsed = now.duration_since(started);
        let waiting = match main {
            MainFocus::Hidden => false,
            MainFocus::Visible => elapsed < Duration::from_millis(100),
            MainFocus::Focused { pointer_down } => {
                pointer_down || elapsed < Duration::from_millis(350)
            }
        };
        (!waiting, waiting)
    }

    pub fn lost_focus(&mut self, focused: bool, events: &[egui::Event]) -> bool {
        for event in events {
            match event {
                egui::Event::WindowFocused(true) => self.focused_once = true,
                egui::Event::WindowFocused(false) if self.focused_once => return true,
                _ => {}
            }
        }
        let lost = self.focused_once && !focused;
        self.focused_once |= focused;
        lost
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Unlock,
    Switch,
    Create,
    Password,
    Quick,
    #[cfg(windows)]
    EnableHello,
}

struct Job {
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

#[cfg(not(windows))]
struct CopyToast {
    frame: NativeFrame,
    expires_at: Instant,
}

pub struct TockPaste {
    pub preferences: Preferences,
    locale: Locale,
    pub page: Page,
    pub path: Option<PathBuf>,
    pub vault: Option<Vault>,
    pub query: String,
    pub selected: usize,
    pub record_filter: RecordFilter,
    pub dialog: Option<Dialog>,
    pub dialog_error: Option<Message>,
    pub focus_dialog: bool,
    #[cfg(windows)]
    pub try_dialog_hello: bool,
    pub hotkey_capture_error: Option<Message>,
    pub quick: Option<Quick>,
    pub flash: Option<(Message, bool)>,
    pub platform: Platform,
    pub root_frame: NativeFrame,
    pub dialog_frame: NativeFrame,
    pub quick_frame: NativeFrame,
    pub about_frame: Option<NativeFrame>,
    pub licenses: crate::views::Licenses,
    #[cfg(windows)]
    pub tray_menu: Option<crate::views::tray::TrayMenu>,
    copy_toast: Option<CopyToast>,
    pub copied: Option<(usize, Instant)>,
    job: Option<Job>,
    root_visible: bool,
    exiting: bool,
}

impl TockPaste {
    pub fn new(ctx: &egui::Context, preferences: Preferences) -> Self {
        let locale = Locale::from_code(&preferences.language);
        let path = preferences.last_file.clone().or_else(|| {
            data_directory()
                .map(|directory| directory.join("vault.tockpaste"))
                .filter(|path| path.is_file())
        });
        preferences.appearance.apply(ctx);
        preferences.palette.install(ctx);
        crate::views::configure_localized_style(ctx, locale);
        let platform = Platform::new(ctx, &preferences, locale);
        let dialog = path
            .as_ref()
            .map(|_| Dialog::Unlock(PasswordEntry::default()));
        Self {
            preferences,
            locale,
            page: Page::Entries,
            path,
            vault: None,
            query: String::new(),
            selected: 0,
            record_filter: RecordFilter::default(),
            dialog,
            dialog_error: None,
            focus_dialog: true,
            #[cfg(windows)]
            try_dialog_hello: true,
            hotkey_capture_error: None,
            quick: None,
            flash: None,
            platform,
            root_frame: NativeFrame::default(),
            dialog_frame: NativeFrame::default(),
            quick_frame: NativeFrame::default(),
            about_frame: None,
            licenses: Default::default(),
            #[cfg(windows)]
            tray_menu: None,
            copy_toast: None,
            copied: None,
            job: None,
            root_visible: true,
            exiting: false,
        }
    }

    pub fn locale(&self) -> Locale {
        self.locale
    }

    pub fn set_language(&mut self, ctx: &egui::Context, code: &str) {
        let was_japanese = self.locale.code() == "ja";
        self.preferences.language = code.into();
        self.locale = Locale::from_code(code);
        if was_japanese != (self.locale.code() == "ja") {
            crate::views::icons::configure(ctx, self.locale.code());
        }
        self.platform.set_tray_locale(self.locale);
        self.save_preferences();
        ctx.request_repaint();
        for id in [
            crate::views::quick_id(),
            crate::views::dialog_id(),
            crate::views::about_id(),
        ] {
            ctx.request_repaint_of(id);
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn quick_busy(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| job.kind == JobKind::Quick)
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
        let viewport = if kind == JobKind::Quick {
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
            JobKind::Quick => {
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
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(Message::new("job_interrupted")),
            Err(TryRecvError::Empty) => return,
        };
        let kind = job.kind;
        if self.hello_pending(true) {
            if let Some(quick) = self.quick.as_mut() {
                quick.refocus();
            }
            ctx.send_viewport_cmd_to(crate::views::quick_id(), egui::ViewportCommand::Focus);
        }
        self.job = None;
        match result {
            Err(error) => self.job_error(kind, error),
            #[cfg(windows)]
            Ok(JobResult { warning, .. }) if kind == JobKind::EnableHello => {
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
            Ok(JobResult { vault, .. }) if kind == JobKind::Quick => {
                if let Some(quick) = &mut self.quick {
                    quick.record_filter = RecordFilter::default();
                    if vault.access_mode() == AccessMode::Session {
                        self.vault = Some(vault);
                        self.record_filter = RecordFilter::default();
                    } else {
                        quick.session = Some(vault);
                    }
                    quick.focus_field = true;
                }
            }
            Ok(JobResult { vault, warning }) => {
                self.path = Some(vault.path().into());
                self.vault = Some(vault);
                self.invalidate_record_filters();
                self.dialog = None;
                self.dialog_error = None;
                self.flash = None;
                if kind != JobKind::Password {
                    self.query.clear();
                    self.selected = 0;
                    self.page = Page::Entries;
                    self.preferences.last_file = self.path.clone();
                    self.save_preferences();
                } else {
                    self.flash = Some(match warning {
                        Some(warning) => (
                            Message::new("password_changed_warning").with_detail(warning),
                            true,
                        ),
                        None => (Message::new("password_changed"), false),
                    });
                }
            }
        }
        self.platform.set_tray_unlocked(self.vault.is_some());
        if kind == JobKind::Quick && ctx.viewport_id() != egui::ViewportId::ROOT {
            self.platform.repaint_main(ctx);
        }
    }

    fn cancel_job(&mut self) {
        #[cfg(windows)]
        if let Some(ceremony) = self.job.as_ref().and_then(|job| job.ceremony.as_ref()) {
            ceremony.cancel();
        }
        self.job = None;
    }

    pub fn hello_pending(&self, quick: bool) -> bool {
        #[cfg(windows)]
        return self.job.as_ref().is_some_and(|job| {
            ((quick && job.kind == JobKind::Quick)
                || (!quick && matches!(job.kind, JobKind::Unlock | JobKind::Switch)))
                && job.ceremony.is_some()
        });
        #[cfg(not(windows))]
        {
            let _ = quick;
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
        let ceremony = match Ceremony::new(self.locale()).and_then(|ceremony| {
            let window = window.ok_or(Message::new("hello_window_unavailable"))?;
            Ok((window, ceremony))
        }) {
            Ok(ceremony) => ceremony,
            Err(error) => {
                self.job_error(kind, error);
                return;
            }
        };
        let (window, ceremony) = ceremony;
        let worker_ceremony = ceremony.clone();
        self.start_job(ctx, kind, move || run(window, &worker_ceremony));
        if let Some(job) = self.job.as_mut() {
            job.ceremony = Some(ceremony);
        }
    }

    #[cfg(windows)]
    pub fn hello_unlock(&mut self, ctx: &egui::Context, kind: JobKind, path: PathBuf) {
        let binding = match Binding::for_unlock(&path) {
            Ok(Some(binding)) => binding,
            Ok(None) => return,
            Err(error) => {
                self.job_error(kind, error);
                return;
            }
        };
        let window = if kind == JobKind::Quick {
            if let Some(quick) = self.quick.as_mut() {
                quick.error = None;
                quick.password = PasswordEntry::default();
            }
            self.quick_frame.handle()
        } else {
            self.dialog_error = None;
            self.root_frame.handle()
        }
        .or_else(|| self.root_frame.handle());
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
        self.dialog_error = None;
        self.start_job(ctx, JobKind::Unlock, move || {
            Ok(Vault::open(&path, &password, vault_lock_directory()?)?)
        });
    }

    pub fn switch(&mut self, ctx: &egui::Context, path: PathBuf, password: Zeroizing<String>) {
        self.dialog_error = None;
        self.start_job(ctx, JobKind::Switch, move || {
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

    pub fn set_dialog(&mut self, dialog: Dialog) {
        self.platform.cancel_hotkey_capture();
        self.close_quick();
        #[cfg(windows)]
        {
            self.try_dialog_hello = matches!(&dialog, Dialog::Unlock(_) | Dialog::Open { .. });
        }
        self.dialog = Some(dialog);
        self.dialog_error = None;
        self.focus_dialog = true;
    }

    pub fn pick_open(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title(self.locale().text("open_vault"))
            .add_filter("TockPaste", &["tockpaste"])
            .pick_file()
        {
            self.set_dialog(Dialog::Open {
                path,
                password: PasswordEntry::default(),
            });
        }
    }

    pub fn pick_create(&mut self) {
        let mut picker = rfd::FileDialog::new()
            .set_title(self.locale().text("create_vault"))
            .add_filter("TockPaste", &["tockpaste"])
            .set_file_name("vault.tockpaste");
        if let Some(directory) =
            data_directory().filter(|directory| std::fs::create_dir_all(directory).is_ok())
        {
            picker = picker.set_directory(directory);
        }
        if let Some(path) = picker.save_file() {
            self.set_dialog(Dialog::Create {
                path: vault_extension(path),
                password: PasswordEntry::default(),
                repeat: PasswordEntry::default(),
            });
        }
    }

    pub fn backup(&mut self) {
        let Some(vault) = &self.vault else { return };
        let destination = rfd::FileDialog::new()
            .set_title(self.locale().text("save_backup_title"))
            .add_filter("TockPaste", &["tockpaste"])
            .set_file_name("vault-backup.tockpaste")
            .save_file();
        if let Some(path) = destination {
            self.flash = Some(match vault.save_backup(&vault_extension(path)) {
                Ok(()) => (Message::new("backup_saved"), false),
                Err(error) => (error.into(), true),
            });
        }
    }

    pub fn save_preferences(&mut self) {
        if self.preferences.save().is_err() {
            self.flash = Some((Message::new("preferences_save_error"), true));
        }
    }

    fn invalidate_record_filters(&mut self) {
        self.copied = None;
        self.record_filter = RecordFilter::default();
        if let Some(quick) = &mut self.quick {
            quick.record_filter = RecordFilter::default();
        }
    }

    pub fn save_record(&mut self, draft: &RecordDraft) -> Result<(), Message> {
        let record = draft.record()?;
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        let mut records = vault.records().to_vec();
        let index = if let Some(index) = draft.edit_index {
            *records
                .get_mut(index)
                .ok_or(Message::new("record_unavailable"))? = record;
            index
        } else {
            records.push(record);
            records.len() - 1
        };
        vault.replace_records(records)?;
        self.invalidate_record_filters();
        self.selected = index;
        self.query.clear();
        self.flash = Some((Message::new("record_saved"), false));
        Ok(())
    }

    pub fn save_import(&mut self, imported: &[Record]) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        let mut records = vault.records().to_vec();
        let first = records.len();
        for record in imported {
            if !records.iter().any(|existing| existing.same_otp(record)) {
                records.push(record.clone());
            }
        }
        let added = records.len() - first;
        let duplicates = imported.len() - added;
        let message = if duplicates > 0 {
            Message::new("import_added_with_duplicates")
                .with("added", added)
                .with("duplicates", duplicates)
        } else {
            Message::new("import_added").with("added", added)
        };
        if added > 0 {
            vault.replace_records(records)?;
            self.invalidate_record_filters();
            self.selected = first;
            self.query.clear();
        }
        self.flash = Some((message, false));
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        let mut records = vault.records().to_vec();
        if index >= records.len() {
            return Err(Message::new("record_unavailable"));
        }
        records.remove(index);
        vault.replace_records(records)?;
        self.invalidate_record_filters();
        self.selected = index.saturating_sub(1);
        self.flash = Some((Message::new("record_deleted"), false));
        Ok(())
    }

    pub fn move_record(&mut self, from: usize, to: usize) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("vault_closed"))?;
        if from >= vault.records().len() || to >= vault.records().len() {
            return Err(Message::new("record_unavailable"));
        }
        if from != to {
            let mut records = vault.records().to_vec();
            let moved = records.remove(from);
            records.insert(to, moved);
            vault.replace_records(records)?;
            self.invalidate_record_filters();
            self.close_quick();
            self.flash = None;
        }
        self.selected = to;
        Ok(())
    }

    pub fn open_quick(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            ctx.send_viewport_cmd_to(crate::views::dialog_id(), egui::ViewportCommand::Focus);
            return;
        }
        if self.quick.is_none() {
            self.quick_frame = NativeFrame::at_cursor();
            window::forget_child_position(ctx, crate::views::quick_id());
            self.quick = Some(Quick::default());
        } else {
            ctx.send_viewport_cmd_to(crate::views::quick_id(), egui::ViewportCommand::Focus);
        }
        ctx.request_repaint();
    }

    pub fn close_quick(&mut self) {
        self.quick = None;
        if self.quick_busy() {
            self.cancel_job();
        }
    }

    pub fn quick_vault(&self) -> Option<&Vault> {
        self.quick.as_ref()?.vault(self.vault.as_ref())
    }

    pub fn quick_unlock(&mut self, ctx: &egui::Context) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let Some(quick) = &mut self.quick else { return };
        let password = std::mem::take(&mut quick.password).value;
        quick.error = None;
        self.start_job(ctx, JobKind::Quick, move || {
            Ok(Vault::open(&path, &password, vault_lock_directory()?)?)
        });
    }

    pub fn copy_from_main(&mut self, ctx: &egui::Context, index: usize) {
        self.close_quick();
        self.open_quick(ctx);
        if self.quick_vault().is_some() {
            self.copy_record(ctx, index);
        } else if let Some(quick) = &mut self.quick {
            quick.copy_target = self
                .vault
                .as_ref()
                .and_then(|vault| vault.records().get(index))
                .cloned();
        }
    }

    pub fn copy_requested_record(&mut self, ctx: &egui::Context) -> bool {
        let Some(quick) = &mut self.quick else {
            return false;
        };
        match quick.take_requested_index(self.vault.as_ref()) {
            Some(Ok(index)) => {
                self.copy_record(ctx, index);
                true
            }
            Some(Err(message)) => {
                quick.error = Some(message);
                false
            }
            None => false,
        }
    }

    pub fn copy_record(&mut self, ctx: &egui::Context, index: usize) {
        let result = (|| {
            let now = unix_time()?;
            let record = self
                .quick_vault()
                .and_then(|vault| vault.records().get(index))
                .ok_or(Message::new("record_unavailable"))?;
            let remaining = record.remaining(now);
            if remaining < 3 {
                if let Some(quick) = &mut self.quick {
                    quick.waiting = Some(WaitForCode {
                        index,
                        ready_at: now + remaining,
                        expires_at: Instant::now() + Duration::from_secs(5),
                    });
                }
                return Ok(None);
            }
            let code = record.code_at(now);
            self.platform
                .copy(&code, remaining.saturating_sub(1))
                .map(Some)
        })();
        match result {
            Ok(Some(message)) => {
                self.copied = Some((index, Instant::now() + COPY_TOAST_DURATION));
                self.close_quick();
                #[cfg(windows)]
                {
                    self.copy_toast = None;
                    let visuals = &ctx.style().visuals;
                    self.copy_toast = CopyToast::show(
                        self.locale().text("code_copied"),
                        visuals,
                        self.preferences.palette.colors(visuals.dark_mode).secondary,
                        self.preferences.transparency,
                        COPY_TOAST_DURATION,
                    );
                }
                #[cfg(not(windows))]
                {
                    self.copy_toast = Some(CopyToast {
                        frame: NativeFrame::default(),
                        expires_at: Instant::now() + COPY_TOAST_DURATION,
                    });
                }
                self.flash = (self.copy_toast.is_none() || message != Message::new("code_copied"))
                    .then_some((message, false));
                self.platform.repaint_main(ctx);
            }
            Ok(None) => {}
            Err(error) => {
                if let Some(quick) = &mut self.quick {
                    quick.waiting = None;
                    quick.error = Some(error);
                }
            }
        }
    }

    pub fn lock(&mut self) {
        self.platform.cancel_hotkey_capture();
        self.vault = None;
        self.copied = None;
        self.record_filter = RecordFilter::default();
        self.platform.set_tray_unlocked(false);
        self.query.clear();
        self.dialog = None;
        self.dialog_error = None;
        self.flash = None;
        self.copy_toast = None;
        self.cancel_job();
        self.focus_dialog = true;
        self.page = Page::Entries;
        self.close_quick();
        self.platform.clear_copy();
    }

    pub fn hotkey_label(&self) -> &str {
        #[cfg(target_os = "linux")]
        if let Some(label) = self.platform.portal_binding() {
            return label;
        }
        &self.preferences.hotkey
    }

    pub fn show_root(&mut self, ctx: &egui::Context) {
        self.root_visible = true;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(
            egui::ViewportId::ROOT,
            egui::ViewportCommand::Minimized(false),
        );
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
    }

    pub fn open_about(&mut self, ctx: &egui::Context) {
        let id = crate::views::about_id();
        if self.about_frame.is_some() {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
        } else {
            window::forget_child_position(ctx, id);
            self.licenses = Default::default();
            self.about_frame = Some(NativeFrame::at_cursor());
        }
    }

    pub fn main_focus(&self, ctx: &egui::Context) -> MainFocus {
        if !self.root_visible {
            MainFocus::Hidden
        } else if self.platform.main_is_focused(ctx) {
            MainFocus::Focused {
                pointer_down: ctx
                    .input_for(egui::ViewportId::ROOT, |input| input.pointer.primary_down()),
            }
        } else {
            MainFocus::Visible
        }
    }

    pub fn close_main(&mut self, ctx: &egui::Context) {
        self.platform.cancel_hotkey_capture();
        if !self.platform.can_run_in_background() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        #[cfg(target_os = "linux")]
        if !crate::platform::use_x11() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            return;
        }
        self.root_visible = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        if let Some(quick) = &mut self.quick {
            quick.refocus();
            ctx.send_viewport_cmd_to(crate::views::quick_id(), egui::ViewportCommand::Focus);
        }
    }
}

impl TockPaste {
    fn finish_hotkey_capture(&mut self, ctx: &egui::Context) {
        if self.page != Page::Settings
            || !self.root_visible
            || self.dialog.is_some()
            || !self.platform.main_is_focused(ctx)
        {
            self.platform.cancel_hotkey_capture();
            return;
        }
        match self.platform.take_hotkey_capture() {
            Some(Ok(Some(binding))) => match self.platform.set_hotkey(&binding) {
                Ok(()) if self.preferences.hotkey != binding => {
                    self.preferences.hotkey = binding;
                    self.save_preferences();
                }
                Ok(()) => {}
                Err(error) => self.hotkey_capture_error = Some(error),
            },
            Some(Err(error)) => self.hotkey_capture_error = Some(error),
            _ => {}
        }
    }

    #[cfg(not(windows))]
    fn render_copy_toast(&mut self, ctx: &egui::Context) {
        let locale = self.locale();
        let Some(toast) = &mut self.copy_toast else {
            return;
        };
        let remaining = toast.expires_at.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            self.copy_toast = None;
            return;
        }
        ctx.request_repaint_after(remaining);
        crate::views::show_copy_toast(ctx, &mut toast.frame, locale, self.preferences.transparency);
    }

    fn update_main(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.exiting {
            return;
        }
        self.root_frame.root(frame, ctx.style().visuals.dark_mode);
        #[cfg(windows)]
        self.platform.bind_main_window(frame);
        for command in self.platform.poll() {
            #[cfg(windows)]
            if self.tray_menu.take().is_some() {
                ctx.send_viewport_cmd_to(
                    crate::views::tray::id(),
                    egui::ViewportCommand::Visible(false),
                );
                if matches!(command, Command::TrayMenu(_)) {
                    continue;
                }
            }
            match command {
                #[cfg(windows)]
                Command::TrayMenu(point) => {
                    self.tray_menu = Some(crate::views::tray::TrayMenu::new(point));
                }
                Command::Open => self.show_root(ctx),
                Command::Quick => self.open_quick(ctx),
                Command::Lock => self.lock(),
                Command::About => self.open_about(ctx),
                Command::Exit => {
                    self.lock();
                    self.about_frame = None;
                    self.exiting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    // Closing is processed on the next frame, even when the main window is hidden.
                    self.platform.repaint_main(ctx);
                    return;
                }
            }
        }
        #[cfg(target_os = "linux")]
        if !self.root_visible && !self.platform.can_run_in_background() {
            self.show_root(ctx);
        }
        if !self.quick_busy() {
            self.finish_job(ctx);
        }
        self.finish_hotkey_capture(ctx);
        if ctx.input(|input| input.viewport().close_requested()) {
            if self.dialog.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd_to(crate::views::dialog_id(), egui::ViewportCommand::Focus);
            } else if self.platform.can_run_in_background() {
                self.close_main(ctx);
            }
        }
        if self.root_visible && !ctx.input(|input| input.viewport().minimized.unwrap_or(false)) {
            self.render_main(ctx);
        }
        if self.quick.is_none() {
            self.quick_frame = NativeFrame::default();
            window::forget_child_position(ctx, crate::views::quick_id());
        }
        if self.dialog.is_some() {
            self.render_dialog(ctx);
        } else {
            self.dialog_frame = NativeFrame::default();
            window::forget_child_position(ctx, crate::views::dialog_id());
        }
    }
}

thread_local! {
    // Both eframe viewport callbacks run on the GUI thread. The state owns thread-bound Win32 handles.
    static DESKTOP_APP: RefCell<Weak<RefCell<TockPaste>>> = const { RefCell::new(Weak::new()) };
}

pub struct Desktop(Rc<RefCell<TockPaste>>);

impl Desktop {
    pub fn new(ctx: &egui::Context, preferences: Preferences) -> Self {
        let app = Rc::new(RefCell::new(TockPaste::new(ctx, preferences)));
        DESKTOP_APP.with_borrow_mut(|current| *current = Rc::downgrade(&app));
        Self(app)
    }

    fn show_independent(
        &self,
        ctx: &egui::Context,
        id: egui::ViewportId,
        viewport: Option<(egui::ViewportBuilder, bool)>,
        paint: fn(&mut TockPaste, &egui::Context, egui::ViewportClass) -> bool,
    ) {
        let Some((builder, shown)) = viewport else {
            return;
        };
        if ctx.embed_viewports() {
            paint(&mut self.0.borrow_mut(), ctx, egui::ViewportClass::Embedded);
            return;
        }
        // Paint the hidden native window once before it is shown, then let it repaint on its own.
        if !shown
            && !ctx.show_viewport_immediate(id, builder.clone(), |ctx, class| {
                paint(&mut self.0.borrow_mut(), ctx, class)
            })
        {
            return;
        }
        ctx.show_viewport_deferred(id, builder, move |ctx, class| {
            if let Some(app) = DESKTOP_APP.with_borrow(Weak::upgrade) {
                paint(&mut app.borrow_mut(), ctx, class);
            }
        });
    }
}

impl eframe::App for Desktop {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.0.borrow_mut().update_main(ctx, frame);
        #[cfg(not(windows))]
        self.0.borrow_mut().render_copy_toast(ctx);
        let quick = {
            let app = self.0.borrow();
            app.quick_viewport(ctx)
                .map(|builder| (builder, app.quick_frame.is_shown()))
        };
        self.show_independent(ctx, crate::views::quick_id(), quick, TockPaste::paint_quick);
        let about = self.0.borrow().about_viewport(ctx);
        self.show_independent(ctx, crate::views::about_id(), about, TockPaste::paint_about);
        #[cfg(windows)]
        {
            let menu = self.0.borrow().tray_viewport(ctx);
            self.show_independent(ctx, crate::views::tray::id(), menu, TockPaste::paint_tray);
        }
    }
}

pub fn file_label(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    if let Some(std::path::Component::Prefix(prefix)) = path.components().next() {
        match prefix.kind() {
            std::path::Prefix::VerbatimDisk(_) => {
                if let Some(rest) = text.strip_prefix(r"\\?\") {
                    return rest.into();
                }
            }
            std::path::Prefix::VerbatimUNC(..) => {
                if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
                    return format!(r"\\{rest}");
                }
            }
            _ => {}
        }
    }
    text.into_owned()
}

#[cfg(all(test, windows))]
#[test]
fn displays_disk_and_network_paths_without_verbatim_prefixes() {
    assert_eq!(
        display_path(Path::new(r"\\?\D:\Vaults\vault.tockpaste")),
        r"D:\Vaults\vault.tockpaste"
    );
    assert_eq!(
        display_path(Path::new(r"\\?\UNC\server\vaults\vault.tockpaste")),
        r"\\server\vaults\vault.tockpaste"
    );
    assert_eq!(
        display_path(Path::new(r"C:\vault.tockpaste")),
        r"C:\vault.tockpaste"
    );
}

fn vault_lock_directory() -> Result<PathBuf, Message> {
    data_directory()
        .map(|directory| directory.join("locks"))
        .ok_or_else(|| Message::new("data_directory_unavailable"))
}

fn vault_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.with_extension("tockpaste")
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_copy_request_waits_for_unlock_and_tracks_the_record_after_reordering() {
        let directory = tempfile::tempdir().unwrap();
        let mut vault = Vault::create(
            &directory.path().join("test.tockpaste"),
            "test password",
            directory.path().join("locks"),
        )
        .unwrap();
        let record = |account| {
            Record::from_base32(
                "Example",
                account,
                "",
                "JBSWY3DPEHPK3PXP",
                Parameters::default(),
            )
            .unwrap()
        };
        let first = record("alice@example.test");
        let selected = record("bob@example.test");
        vault.set_access_mode(AccessMode::EveryRequest).unwrap();
        vault
            .replace_records(vec![first.clone(), selected.clone()])
            .unwrap();
        let mut quick = Quick {
            copy_target: Some(selected.clone()),
            ..Quick::default()
        };
        assert_eq!(quick.take_requested_index(Some(&vault)), None);

        vault
            .replace_records(vec![selected.clone(), first.clone()])
            .unwrap();
        quick.session = Some(vault);
        assert_eq!(quick.take_requested_index(None), Some(Ok(0)));
        assert_eq!(quick.take_requested_index(None), None);

        let mut vault = quick.session.take().unwrap();
        vault.replace_records(vec![first]).unwrap();
        quick.session = Some(vault);
        quick.copy_target = Some(selected);
        assert!(matches!(quick.take_requested_index(None), Some(Err(_))));
    }
}
