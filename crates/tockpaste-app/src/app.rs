use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Instant;

use eframe::egui;
use tockpaste_core::Vault;
use zeroize::Zeroizing;

use crate::locale::{Locale, Message};
use crate::platform::{Command, Platform};
use crate::preferences::{Preferences, data_directory};
use crate::views::RecordFilter;
use crate::window::{self, NativeFrame};

mod jobs;
mod quick;
mod records;
#[cfg(all(test, windows, feature = "store-tools"))]
#[path = "../../../tools/windows/store_screenshots.rs"]
mod store_screenshots;

use jobs::Job;
pub use jobs::UnlockTarget;
use quick::CopyToast;
pub use quick::{MainFocus, Quick, WaitForCode};
pub use records::{ImportSource, RecordDraft};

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

pub enum Dialog {
    Unlock(PasswordEntry),
    ConfirmSession(PasswordEntry),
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

pub struct TockPaste {
    pub preferences: Preferences,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub autostart: Option<Result<bool, ()>>,
    #[cfg(target_os = "linux")]
    pub autostart_replacement: Option<Vec<u8>>,
    locale: Locale,
    pub page: Page,
    pub path: Option<PathBuf>,
    pub vault: Option<Vault>,
    pub query: String,
    pub selected: usize,
    pub revealed_code: Option<quick::CodeReveal>,
    pub record_filter: RecordFilter,
    pub dialog: Option<Dialog>,
    pub dialog_error: Option<Message>,
    pub focus_dialog: bool,
    #[cfg(windows)]
    pub try_dialog_hello: bool,
    #[cfg(windows)]
    pub hello_availability: crate::system_unlock::AvailabilityCheck,
    pub hotkey_capture_error: Option<Message>,
    pub quick: Option<Quick>,
    pub flash: Option<(Message, bool)>,
    pub password_notice: Option<(Message, bool)>,
    pub platform: Platform,
    pub root_frame: NativeFrame,
    pub dialog_frame: NativeFrame,
    pub quick_frame: NativeFrame,
    pub settings_section: crate::views::SettingsSection,
    pub licenses: crate::views::Licenses,
    pub updates: Option<crate::updates::Checker>,
    #[cfg(windows)]
    pub tray_menu: Option<crate::views::tray::TrayMenu>,
    copy_toast: Option<CopyToast>,
    pub pending_copy: Option<WaitForCode>,
    pub copied: Option<(usize, Instant)>,
    job: Option<Job>,
    record_save: Option<records::RecordSave>,
    startup_commands: Vec<Command>,
    waiting_for_main: bool,
    root_visible: bool,
    exiting: bool,
}

impl TockPaste {
    #[cfg(test)]
    pub fn new(ctx: &egui::Context, preferences: Preferences) -> Self {
        Self::with_startup(ctx, preferences, None)
    }

    fn with_startup(
        ctx: &egui::Context,
        preferences: Preferences,
        startup: Option<(Platform, Vec<Command>)>,
    ) -> Self {
        let locale = Locale::from_code(&preferences.language);
        let path = preferences.last_file.clone().or_else(|| {
            if preferences.warning().is_some() {
                return None;
            }
            data_directory()
                .map(|directory| directory.join("vault.tockpaste"))
                .filter(|path| path.is_file())
        });
        preferences.appearance.apply(ctx);
        preferences.palette.install(ctx);
        crate::views::configure_localized_style(ctx, locale);
        #[cfg(target_os = "linux")]
        Platform::attach(ctx);
        let background = startup.is_some();
        let (platform, startup_commands) = startup.unwrap_or_else(|| {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            let ctx = &crate::platform::UiContext::from(ctx);
            (Platform::new(ctx, &preferences, locale), Vec::new())
        });
        let dialog =
            (!background && path.is_some()).then(|| Dialog::Unlock(PasswordEntry::default()));
        Self {
            preferences,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            autostart: None,
            #[cfg(target_os = "linux")]
            autostart_replacement: None,
            locale,
            page: Page::Entries,
            path,
            vault: None,
            query: String::new(),
            selected: 0,
            revealed_code: None,
            record_filter: RecordFilter::default(),
            dialog,
            dialog_error: None,
            focus_dialog: true,
            #[cfg(windows)]
            try_dialog_hello: !background,
            #[cfg(windows)]
            hello_availability: Default::default(),
            hotkey_capture_error: None,
            quick: None,
            flash: None,
            password_notice: None,
            platform,
            root_frame: NativeFrame::default(),
            dialog_frame: NativeFrame::default(),
            quick_frame: NativeFrame::default(),
            settings_section: Default::default(),
            licenses: Default::default(),
            updates: crate::updates::Checker::portable(),
            #[cfg(windows)]
            tray_menu: None,
            copy_toast: None,
            pending_copy: None,
            copied: None,
            job: None,
            record_save: None,
            startup_commands,
            waiting_for_main: background,
            root_visible: !background,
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
        for id in [crate::views::quick_id(), crate::views::dialog_id()] {
            ctx.request_repaint_of(id);
        }
    }

    pub fn set_dialog(&mut self, dialog: Dialog) {
        if self.saving_records() {
            return;
        }
        self.revealed_code = None;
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
        match self.preferences.save() {
            Ok(true) => self.flash = Some((Message::new("preferences_backup_saved"), false)),
            Ok(false) => {}
            Err(_) => self.flash = Some((Message::new("preferences_save_error"), true)),
        }
    }

    pub fn lock(&mut self) {
        self.platform.cancel_hotkey_capture();
        self.vault = None;
        self.invalidate_record_filters();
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
        if self.platform.needs_shortcut() {
            return "";
        }
        #[cfg(target_os = "linux")]
        if let Some(label) = self.platform.portal_binding() {
            return label;
        }
        &self.preferences.hotkey
    }

    fn open_main(&mut self, ctx: &egui::Context) {
        if self.waiting_for_main
            && self.path.is_some()
            && self.vault.is_none()
            && self.dialog.is_none()
            && !self.busy()
        {
            self.page = Page::Entries;
            self.set_dialog(Dialog::Unlock(PasswordEntry::default()));
        }
        self.show_root(ctx);
    }

    pub fn show_root(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "macos")]
        self.platform.set_dock_visible(true);
        #[cfg(windows)]
        if self.waiting_for_main {
            self.root_frame.cloak(false);
        }
        self.waiting_for_main = false;
        self.root_visible = true;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(
            egui::ViewportId::ROOT,
            egui::ViewportCommand::Minimized(false),
        );
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        self.platform.repaint_main(ctx);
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
        self.hide_main(ctx);
    }

    fn hide_main(&mut self, ctx: &egui::Context) {
        self.revealed_code = None;
        if self.quick.is_none() {
            self.pending_copy = None;
        }
        #[cfg(target_os = "linux")]
        if crate::platform::window_backend() == Ok(crate::platform::WindowBackend::Wayland) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            return;
        }
        self.root_visible = false;
        #[cfg(target_os = "macos")]
        self.platform.set_dock_visible(false);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        if let Some(quick) = &mut self.quick {
            quick.refocus();
            ctx.send_viewport_cmd_to(crate::views::quick_id(), egui::ViewportCommand::Focus);
        }
    }

    #[cfg(target_os = "linux")]
    fn start_quick(&mut self, ctx: &egui::Context) {
        // A cold --quick launch uses the panel's own unlock flow. Never
        // dismiss a dialog in an existing session for an ordinary hotkey.
        if matches!(self.dialog, Some(Dialog::Unlock(_))) {
            self.dialog = None;
        }
        self.hide_main(ctx);
        self.open_quick(ctx);
    }

    pub(crate) fn quit(&mut self, ctx: &egui::Context) {
        self.lock();
        self.exiting = true;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        self.platform.repaint_main(ctx);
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
                #[cfg(target_os = "linux")]
                Ok(()) if self.platform.hotkey_pending() => {}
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

    fn update_main(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.exiting {
            return;
        }
        if let Some(updates) = &mut self.updates {
            updates.tick(ctx, self.preferences.check_for_updates);
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if self.page != Page::Settings
            || ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::WindowFocused(true)))
            })
        {
            self.autostart = None;
            #[cfg(target_os = "linux")]
            {
                self.autostart_replacement = None;
            }
            #[cfg(windows)]
            self.hello_availability.invalidate();
        }
        self.root_frame
            .root(frame, ctx.global_style().visuals.dark_mode);
        #[cfg(windows)]
        self.platform.bind_main_window(frame);
        let mut commands = std::mem::take(&mut self.startup_commands);
        commands.extend(self.platform.poll());
        if !self.root_visible && ctx.cumulative_frame_nr() == 0 {
            // eframe shows the root after its first present, before processing
            // Visible(false). Keep that empty frame off the desktop when the
            // first action after background login opens only a child window.
            #[cfg(windows)]
            self.root_frame.cloak(true);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        for command in commands {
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
                    if crate::platform::direct_repaint() {
                        // Request a native redraw where eframe can create the menu.
                        self.platform.repaint_main(ctx);
                    }
                }
                Command::Open => self.open_main(ctx),
                Command::Settings => self.open_settings(ctx),
                #[cfg(target_os = "linux")]
                Command::StartQuick => self.start_quick(ctx),
                #[cfg(target_os = "linux")]
                Command::ShortcutUpdated => {
                    if let Some(binding) = self.platform.portal_binding()
                        && self.preferences.hotkey != binding
                    {
                        self.preferences.hotkey = binding.to_owned();
                        self.save_preferences();
                    }
                }
                Command::Quick => self.open_quick(ctx),
                Command::Lock => self.lock(),
                Command::Exit => {
                    self.quit(ctx);
                    return;
                }
            }
        }
        #[cfg(target_os = "linux")]
        if !self.root_visible
            && !self.waiting_for_main
            && self.quick.is_none()
            && !self.platform.can_run_in_background()
        {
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
        // An occluded root still runs logic, but skips the entries view.
        if self.quick.is_none() && ctx.input(|i| i.viewport().visible() == Some(false)) {
            self.poll_copy(ctx);
        }
    }

    fn update_children(&mut self, ctx: &egui::Context) {
        if self.quick.is_none() {
            self.quick_frame = NativeFrame::default();
            window::forget_child_position(ctx, crate::views::quick_id());
        }
        if self.dialog.is_some() {
            if !self.dialog_frame.is_shown() && crate::platform::direct_repaint() {
                // ShowMainWindow can restore the root and request an unlock dialog
                // in one command. Wait for the restored root's native redraw.
                ctx.request_repaint();
                return;
            }
            // Map the main Wayland surface first so it cannot cover its unlock dialog.
            #[cfg(target_os = "linux")]
            if ctx.cumulative_frame_nr() == 0
                && crate::platform::window_backend() == Ok(crate::platform::WindowBackend::Wayland)
            {
                ctx.request_repaint();
                return;
            }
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
    pub fn new(
        ctx: &egui::Context,
        preferences: Preferences,
        startup: Option<(Platform, Vec<Command>)>,
    ) -> Self {
        let app = Rc::new(RefCell::new(TockPaste::with_startup(
            ctx,
            preferences,
            startup,
        )));
        DESKTOP_APP.with_borrow_mut(|current| *current = Rc::downgrade(&app));
        Self(app)
    }

    fn show_independent(
        &self,
        ctx: &egui::Context,
        root_ui: Option<&mut egui::Ui>,
        id: egui::ViewportId,
        viewport: Option<(egui::ViewportBuilder, bool)>,
        paint: fn(&mut TockPaste, &mut egui::Ui, egui::ViewportClass) -> bool,
    ) {
        let Some((builder, shown)) = viewport else {
            return;
        };
        if ctx.embed_viewports() {
            let Some(root_ui) = root_ui else { return };
            paint(
                &mut self.0.borrow_mut(),
                root_ui,
                egui::ViewportClass::EmbeddedWindow,
            );
            return;
        }
        // A hidden Windows root can still receive a native redraw from the tray.
        // Paint the menu there, since a deferred window may get no first redraw.
        // During new_events eframe has no window-creation context.
        let visible_root = root_ui.is_some() && self.0.borrow().root_visible;
        #[cfg(windows)]
        let immediate = visible_root || id == crate::views::tray::id();
        #[cfg(not(windows))]
        let immediate = visible_root;
        if !shown
            && immediate
            && !crate::platform::direct_repaint()
            && !ctx.show_viewport_immediate(id, builder.clone(), |ui, class| {
                paint(&mut self.0.borrow_mut(), ui, class)
            })
        {
            return;
        }
        ctx.show_viewport_deferred(id, builder, move |ui, class| {
            if let Some(app) = DESKTOP_APP.with_borrow(Weak::upgrade) {
                paint(&mut app.borrow_mut(), ui, class);
            }
        });
        if !shown {
            ctx.request_repaint_of(id);
        }
    }

    fn show_children(&self, ctx: &egui::Context, root_ui: Option<&mut egui::Ui>) {
        self.0.borrow_mut().update_children(ctx);
        #[cfg(not(windows))]
        self.0.borrow_mut().render_copy_toast(ctx);
        let quick = {
            let app = self.0.borrow();
            app.quick_viewport(ctx)
                .map(|builder| (builder, app.quick_frame.is_shown()))
        };
        #[cfg(windows)]
        let mut root_ui = root_ui;
        #[cfg(windows)]
        let quick_ui = root_ui.as_deref_mut();
        #[cfg(not(windows))]
        let quick_ui = root_ui;
        self.show_independent(
            ctx,
            quick_ui,
            crate::views::quick_id(),
            quick,
            TockPaste::paint_quick,
        );
        #[cfg(windows)]
        {
            let menu = self.0.borrow().tray_viewport(ctx);
            self.show_independent(
                ctx,
                root_ui,
                crate::views::tray::id(),
                menu,
                TockPaste::paint_tray,
            );
        }
    }
}

impl eframe::App for Desktop {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // eframe skips App::ui when the root is minimized or occluded. Keep
        // processing locks, tray events and native child viewports in that case.
        self.0.borrow_mut().update_main(ctx, frame);
        if !ctx.embed_viewports() && ctx.input(|i| i.viewport().visible() == Some(false)) {
            self.show_children(ctx, None);
        }
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = &root_ui.ctx().clone();
        {
            let mut app = self.0.borrow_mut();
            if app.root_visible && !app.exiting {
                app.render_main(root_ui);
            }
        }
        self.show_children(ctx, Some(root_ui));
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

#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
#[test]
fn login_waits_for_explicit_vault_access() {
    let ctx = egui::Context::default();
    let prefs = Preferences {
        last_file: Some("example.tockpaste".into()),
        show_tray_icon: false,
        hotkey: String::new(),
        ..Default::default()
    };
    let platform = Platform::new(
        &crate::platform::UiContext::from(&ctx),
        &prefs,
        Locale::from_code("en"),
    );
    let mut app = TockPaste::with_startup(&ctx, prefs, Some((platform, Vec::new())));
    assert!(!app.root_visible && !app.busy());
    assert!(app.vault.is_none() && app.dialog.is_none() && app.quick.is_none());
    #[cfg(windows)]
    assert!(!app.try_dialog_hello);

    app.open_quick(&ctx);
    assert!(!app.root_visible && app.dialog.is_none());
    assert!(app.quick.is_some() && app.quick_vault().is_none());
    #[cfg(windows)]
    assert!(app.quick.as_ref().unwrap().try_hello);
    app.close_quick();
    assert!(!app.root_visible && app.dialog.is_none());

    app.open_main(&ctx);
    assert!(app.root_visible && matches!(app.dialog, Some(Dialog::Unlock(_))));
    #[cfg(windows)]
    assert!(app.try_dialog_hello);
}

#[cfg(all(test, windows))]
#[test]
fn hidden_root_paints_the_tray_menu_on_its_first_native_redraw() {
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    let prefs = Preferences {
        last_file: Some("example.tockpaste".into()),
        ..Default::default()
    };
    let platform = Platform::detached(&crate::platform::UiContext::from(&ctx));
    let desktop = Desktop::new(&ctx, prefs, Some((platform, Vec::new())));
    desktop.0.borrow_mut().tray_menu = Some(crate::views::tray::TrayMenu::new([400, 400]));

    let painted = Rc::new(std::cell::Cell::new(false));
    let observed = painted.clone();
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        assert_eq!(viewport.ids.this, crate::views::tray::id());
        let mut input = egui::RawInput {
            viewport_id: viewport.ids.this,
            ..Default::default()
        };
        input
            .viewports
            .insert(viewport.ids.this, Default::default());
        let _ = ctx.run_ui(input, |ui| {
            (viewport.viewport_ui_cb)(ui);
            observed.set(true);
        });
    });
    let _ = ctx.run_ui(Default::default(), |_| desktop.show_children(&ctx, None));
    assert!(painted.get());
    let app = desktop.0.borrow();
    assert!(!app.root_visible && app.dialog.is_none());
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

fn vault_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.with_extension("tockpaste")
    } else {
        path
    }
}
