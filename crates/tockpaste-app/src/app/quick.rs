use std::time::{Duration, Instant};

use eframe::egui;
use tockpaste_core::{AccessMode, Record, Vault, unix_time};
use zeroize::Zeroizing;

use crate::locale::Message;
#[cfg(target_os = "linux")]
use crate::platform::Platform;
use crate::preferences::CodeDisplay;
use crate::views::RecordFilter;
#[cfg(windows)]
pub(super) use crate::window::DesktopCopyToast as CopyToast;
use crate::window::{self, NativeFrame};

use super::{PasswordEntry, TockPaste};

const COPY_TOAST_DURATION: Duration = Duration::from_millis(1800);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CodeAction {
    Copy,
    Reveal,
}

pub struct CodeReveal {
    index: usize,
    // Per-request authorization covers a single TOTP time step.
    step: Option<u64>,
}

impl CodeReveal {
    pub fn valid_for(
        &self,
        index: usize,
        record: &Record,
        access: AccessMode,
        now: Option<u64>,
    ) -> bool {
        self.index == index
            && match (access, self.step, now) {
                (AccessMode::Session, None, Some(_)) => true,
                (AccessMode::EveryRequest, Some(step), Some(now)) => {
                    step == now / record.parameters().period
                }
                _ => false,
            }
    }
}

pub struct Quick {
    pub query: String,
    pub selected: usize,
    pub record_filter: RecordFilter,
    pub password: PasswordEntry,
    pub session: QuickSession,
    pub error: Option<Message>,
    pub focus_field: bool,
    #[cfg(windows)]
    pub try_hello: bool,
    request: Option<(CodeAction, Zeroizing<[u8; 32]>)>,
    focused_once: bool,
    focus_lost_at: Option<Instant>,
}

#[derive(Clone, Copy)]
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

impl WaitForCode {
    pub fn new(index: usize, ready_at: u64) -> Self {
        Self {
            index,
            ready_at,
            expires_at: Instant::now() + Duration::from_secs(5),
        }
    }

    pub fn seconds_left(self, now: Option<u64>) -> u64 {
        // The last frame is painted before the copy is dispatched.
        self.ready_at
            .saturating_sub(now.unwrap_or(self.ready_at))
            .clamp(1, 2)
    }
}

impl Default for Quick {
    fn default() -> Self {
        Self {
            query: String::new(),
            selected: 0,
            record_filter: RecordFilter::default(),
            password: PasswordEntry::default(),
            session: QuickSession::default(),
            error: None,
            focus_field: true,
            #[cfg(windows)]
            try_hello: true,
            request: None,
            focused_once: false,
            focus_lost_at: None,
        }
    }
}

#[derive(Default)]
pub struct QuickSession {
    temporary: Option<Vault>,
}

impl QuickSession {
    fn main_index(&self, main: &[Record], index: usize) -> Option<usize> {
        let Some(temporary) = &self.temporary else {
            return (index < main.len()).then_some(index);
        };
        let copied = temporary.records().get(index)?;
        // A per-request unlock may have read a newer order. Do not mark an
        // arbitrary row if multiple records have the same OTP identity.
        let mut matches = main
            .iter()
            .enumerate()
            .filter(|(_, row)| row.same_otp(copied));
        let (position, _) = matches.next()?;
        matches.next().is_none().then_some(position)
    }

    pub fn vault<'a>(&'a self, main: Option<&'a Vault>) -> Option<&'a Vault> {
        self.temporary
            .as_ref()
            .or_else(|| main.filter(|vault| vault.access_mode() == AccessMode::Session))
    }
}

impl Quick {
    fn take_code_request(
        &mut self,
        main: Option<&Vault>,
        selected: Option<&Record>,
    ) -> Option<Result<CodeAction, Message>> {
        let unlocked = self.session.vault(main)?;
        let (action, target) = self.request.take()?;
        // Hash just the current selection. The freshly opened file may have a different order.
        let matches = selected.is_some_and(|record| {
            record.otp_fingerprint() == target
                && unlocked.records().iter().any(|row| row.same_otp(record))
        });
        Some(if matches {
            Ok(action)
        } else {
            Err(Message::new("selected_record_changed"))
        })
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

#[cfg(not(windows))]
pub(super) struct CopyToast {
    result: Result<Message, Message>,
    shown: std::sync::Arc<std::sync::atomic::AtomicBool>,
    anchor: Option<egui::Pos2>,
    expires_at: Instant,
}

impl TockPaste {
    pub(super) fn accept_quick_vault(&mut self, vault: Vault) {
        let Some(quick) = &mut self.quick else { return };
        quick.record_filter = RecordFilter::default();
        quick.focus_field = true;
        if quick.request.is_some() {
            quick.session.temporary = Some(vault);
            return;
        }
        match vault.access_mode() {
            AccessMode::Session => {
                self.revealed_code = None;
                self.vault = Some(vault);
                self.record_filter = RecordFilter::default();
            }
            AccessMode::EveryRequest => quick.session.temporary = Some(vault),
        }
    }

    pub fn open_quick(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            ctx.send_viewport_cmd_to(crate::views::dialog_id(), egui::ViewportCommand::Focus);
            return;
        }
        if self.saving_records() {
            return;
        }
        if self.quick.is_none() {
            self.pending_copy = None;
            self.quick_frame = NativeFrame::at_cursor();
            window::forget_child_position(ctx, crate::views::quick_id());
            self.quick = Some(Quick::default());
        } else {
            ctx.send_viewport_cmd_to(crate::views::quick_id(), egui::ViewportCommand::Focus);
        }
        ctx.request_repaint();
    }

    pub fn close_quick(&mut self) {
        self.pending_copy = None;
        self.quick = None;
        if self.quick_busy() {
            self.cancel_job();
        }
    }

    pub fn quick_vault(&self) -> Option<&Vault> {
        self.quick.as_ref()?.session.vault(self.vault.as_ref())
    }

    pub fn copy_from_main(&mut self, ctx: &egui::Context, index: usize) {
        if self.quick.is_none() && self.pending_copy.is_some_and(|wait| wait.index == index) {
            return;
        }
        self.close_quick();
        if self
            .vault
            .as_ref()
            .is_some_and(|vault| vault.access_mode() == AccessMode::Session)
        {
            self.copy_authorized(ctx, index);
            return;
        }
        self.request_code(ctx, index, CodeAction::Copy);
    }

    pub fn toggle_code(&mut self, ctx: &egui::Context) {
        if self.revealed_code.take().is_none()
            && let Some(vault) = self.vault.as_ref()
            && self
                .preferences
                .code_display
                .for_access(vault.access_mode())
                == CodeDisplay::OnDemand
        {
            match vault.access_mode() {
                AccessMode::Session => {
                    self.revealed_code = Some(CodeReveal {
                        index: self.selected,
                        step: None,
                    })
                }
                AccessMode::EveryRequest => {
                    self.close_quick();
                    self.request_code(ctx, self.selected, CodeAction::Reveal);
                }
            }
        }
        ctx.request_repaint();
    }

    fn request_code(&mut self, ctx: &egui::Context, index: usize, action: CodeAction) {
        let Some(record) = self.vault.as_ref().and_then(|v| v.records().get(index)) else {
            return;
        };
        let target = record.otp_fingerprint();
        self.open_quick(ctx);
        if let Some(quick) = &mut self.quick {
            quick.request = Some((action, target));
        }
    }

    pub fn finish_code_request(&mut self, ctx: &egui::Context) -> bool {
        let Some(quick) = &mut self.quick else {
            return false;
        };
        let selected = self
            .vault
            .as_ref()
            .and_then(|vault| vault.records().get(self.selected));
        match quick.take_code_request(self.vault.as_ref(), selected) {
            Some(Ok(CodeAction::Copy)) => {
                self.close_quick();
                self.copy_authorized(ctx, self.selected);
                true
            }
            Some(Ok(CodeAction::Reveal)) => {
                if self.root_visible
                    && self.page == super::Page::Entries
                    && let (Some(record), Ok(now)) = (selected, unix_time())
                {
                    self.revealed_code = Some(CodeReveal {
                        index: self.selected,
                        step: Some(now / record.parameters().period),
                    });
                }
                self.close_quick();
                self.platform.repaint_main(ctx);
                true
            }
            Some(Err(message)) => {
                quick.error = Some(message);
                false
            }
            None => false,
        }
    }

    pub fn copy_from_quick(&mut self, ctx: &egui::Context, index: usize) {
        if self.quick.is_none() || self.pending_copy.is_some_and(|wait| wait.index == index) {
            return;
        }
        self.pending_copy = None;
        self.copy_authorized(ctx, index);
    }

    pub fn poll_copy(&mut self, ctx: &egui::Context) {
        if let Some(wait) = self.pending_copy {
            self.copy_authorized(ctx, wait.index);
        }
    }

    fn copy_authorized(&mut self, ctx: &egui::Context, index: usize) {
        let result = (|| {
            let now = unix_time()?;
            if let Some(wait) = self.pending_copy {
                if Instant::now() >= wait.expires_at {
                    return Err(Message::new("fresh_code_timeout"));
                }
                if now < wait.ready_at {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return Ok(None);
                }
            }
            let vault = match &self.quick {
                Some(quick) => quick.session.vault(self.vault.as_ref()),
                None => self.vault.as_ref(),
            };
            let record = vault
                .and_then(|vault| vault.records().get(index))
                .ok_or(Message::new("record_unavailable"))?;
            let remaining = record.remaining(now);
            if remaining < 3 {
                self.copied = None;
                let wait = self
                    .pending_copy
                    .get_or_insert_with(|| WaitForCode::new(index, now + remaining));
                wait.ready_at = now + remaining;
                ctx.request_repaint();
                return Ok(None);
            }
            let code = record.code_at(now);
            self.platform
                .copy(&code, remaining.saturating_sub(1))
                .map(Some)
        })();
        match result {
            Ok(Some(message)) => self.finish_copy(ctx, index, Ok(message)),
            Ok(None) => {}
            Err(error) => self.finish_copy(ctx, index, Err(error)),
        }
    }

    fn finish_copy(&mut self, ctx: &egui::Context, index: usize, result: Result<Message, Message>) {
        self.pending_copy = None;
        let duration = if result.is_err() {
            self.copied = None;
            Duration::from_secs(3)
        } else {
            self.copied = self.vault.as_ref().and_then(|vault| {
                let main = vault.records();
                let position = match &self.quick {
                    Some(quick) => quick.session.main_index(main, index)?,
                    None => index,
                };
                Some((position, Instant::now() + COPY_TOAST_DURATION))
            });
            self.close_quick();
            COPY_TOAST_DURATION
        };
        #[cfg(windows)]
        {
            self.copy_toast = None;
            let visuals = &ctx.global_style().visuals;
            let failed = result.is_err();
            let message = result.unwrap_or_else(|error| error);
            self.copy_toast = CopyToast::show(
                &message.render(self.locale()),
                visuals,
                self.preferences.palette.colors(visuals.dark_mode).secondary,
                self.preferences.transparency,
                duration,
                failed,
            );
        }
        #[cfg(not(windows))]
        {
            self.copy_toast = Some(CopyToast {
                result,
                shown: Default::default(),
                // Capture the source viewport before returning to the root window.
                #[cfg(target_os = "linux")]
                anchor: Platform::copy_toast_anchor(ctx),
                #[cfg(not(target_os = "linux"))]
                anchor: ctx.input(|i| i.viewport().outer_rect.map(|r| r.center_bottom())),
                expires_at: Instant::now() + duration.max(Duration::from_secs(3)),
            });
        }
        self.platform.repaint_main(ctx);
    }

    #[cfg(not(windows))]
    pub(super) fn render_copy_toast(&mut self, ctx: &egui::Context) {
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
        crate::views::show_copy_toast(
            ctx,
            &toast.shown,
            toast.anchor,
            locale,
            toast.result.as_ref(),
            self.preferences.transparency,
        );
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    use super::super::Dialog;
    use super::*;
    #[cfg(not(windows))]
    use crate::preferences::Preferences;
    use tockpaste_core::Parameters;

    #[cfg(not(windows))]
    #[test]
    fn persistent_copy_shows_only_the_desktop_toast() {
        let ctx = egui::Context::default();
        let mut app = TockPaste::new(
            &ctx,
            Preferences {
                hotkey: String::new(),
                show_tray_icon: false,
                ..Default::default()
            },
        );
        app.dialog = None;
        app.open_quick(&ctx);
        let _ = ctx.run_ui(Default::default(), |root_ui| {
            let ctx = &root_ui.ctx().clone();
            app.finish_copy(ctx, 1, Ok(Message::new("code_copied_persistent")));
        });
        assert!(app.flash.is_none());
        assert!(app.quick.is_none());
        assert!(app.copied.is_none(), "no main vault to mark");
        assert_eq!(
            app.copy_toast.as_ref().unwrap().result,
            Ok(Message::new("code_copied_persistent"))
        );
        let output = ctx.run_ui(Default::default(), |ui| app.render_copy_toast(ui.ctx()));
        let label = app.locale().text("code_copied_persistent");
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == label))
                .count(),
            1
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn clipboard_failure_keeps_the_panel_and_shows_a_temporary_error() {
        let ctx = egui::Context::default();
        let mut app = TockPaste::new(
            &ctx,
            Preferences {
                hotkey: String::new(),
                show_tray_icon: false,
                ..Default::default()
            },
        );
        app.dialog = None;
        app.open_quick(&ctx);
        app.copied = Some((0, Instant::now() + COPY_TOAST_DURATION));
        let _ = ctx.run_ui(Default::default(), |root_ui| {
            let ctx = &root_ui.ctx().clone();
            app.finish_copy(ctx, 0, Err(Message::new("clipboard_unavailable")));
        });
        assert!(app.flash.is_none());
        assert!(app.copied.is_none());
        assert!(app.quick.as_ref().unwrap().error.is_none());
        let toast = app.copy_toast.as_mut().unwrap();
        assert_eq!(toast.result, Err(Message::new("clipboard_unavailable")));
        toast.expires_at = Instant::now();
        app.render_copy_toast(&ctx);
        assert!(app.copy_toast.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn quick_launch_uses_panel_unlock_without_opening_the_vault() {
        let ctx = egui::Context::default();
        let mut app = TockPaste::new(
            &ctx,
            Preferences {
                last_file: Some("example.tockpaste".into()),
                hotkey: String::new(),
                show_tray_icon: false,
                ..Default::default()
            },
        );
        assert!(matches!(app.dialog, Some(Dialog::Unlock(_))));
        app.open_quick(&ctx);
        assert!(app.quick.is_none(), "a normal request preserves the dialog");
        app.start_quick(&ctx);
        assert!(app.dialog.is_none());
        assert!(app.quick.is_some());
        assert!(app.path.is_some() && app.quick_vault().is_none());
        app.close_quick();
        assert!(app.vault.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hiding_the_main_window_does_not_end_an_unlocked_session() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("session.tockpaste");
        let vault = Vault::create(&path, "test password", directory.path().join("locks")).unwrap();
        let ctx = egui::Context::default();
        let mut app = TockPaste::new(
            &ctx,
            Preferences {
                last_file: Some(path),
                hotkey: String::new(),
                show_tray_icon: false,
                ..Default::default()
            },
        );
        app.dialog = None;
        app.vault = Some(vault);
        app.hide_main(&ctx);
        app.open_quick(&ctx);
        assert!(app.quick_vault().is_some());
        app.quit(&ctx);
        assert!(app.exiting && app.vault.is_none() && app.quick.is_none());
    }

    #[test]
    fn copy_marker_tracks_the_main_snapshot_and_skips_ambiguous_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = Vault::create(
            &dir.path().join("test.tockpaste"),
            "test password",
            dir.path().join("locks"),
        )
        .unwrap();
        let record = |name| {
            Record::from_base32(
                "Example",
                name,
                "",
                "AAAAAAAAAAAAAAAA",
                Parameters::default(),
            )
            .unwrap()
        };
        let a = record("first");
        let b = record("second");
        let main = [a.clone(), b.clone()];
        assert_eq!(QuickSession::default().main_index(&main, 1), Some(1));
        vault.set_access_mode(AccessMode::EveryRequest).unwrap();
        vault.replace_records(vec![b.clone(), a.clone()]).unwrap();
        let session = QuickSession {
            temporary: Some(vault),
        };
        assert_eq!(session.main_index(&main, 0), Some(1));
        assert_eq!(session.main_index(&main, 1), Some(0));
        assert_eq!(session.main_index(&[a], 0), None);
        assert_eq!(session.main_index(&[b.clone(), b], 0), None);
        assert_eq!(session.main_index(&main, 2), None);
        #[cfg(not(windows))]
        {
            let ctx = egui::Context::default();
            let mut app = TockPaste::new(
                &ctx,
                Preferences {
                    hotkey: String::new(),
                    show_tray_icon: false,
                    ..Default::default()
                },
            );
            let mut main_vault = Vault::create(
                &dir.path().join("main.tockpaste"),
                "test password",
                dir.path().join("locks"),
            )
            .unwrap();
            main_vault.replace_records(main.into()).unwrap();
            app.vault = Some(main_vault);
            app.quick = Some(Quick {
                session,
                ..Quick::default()
            });
            let _ = ctx.run_ui(Default::default(), |root_ui| {
                let ctx = &root_ui.ctx().clone();
                if app.quick.is_some() {
                    app.finish_copy(ctx, 0, Ok(Message::new("code_copied_persistent")));
                }
            });
            assert!(app.quick.is_none());
            assert_eq!(app.copied.unwrap().0, 1);
        }
    }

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
            request: Some((CodeAction::Copy, selected.otp_fingerprint())),
            ..Quick::default()
        };
        assert_eq!(quick.take_code_request(Some(&vault), Some(&selected)), None);

        vault
            .replace_records(vec![selected.clone(), first.clone()])
            .unwrap();
        quick.session.temporary = Some(vault);
        assert_eq!(
            quick.take_code_request(None, Some(&selected)),
            Some(Ok(CodeAction::Copy))
        );
        assert_eq!(quick.take_code_request(None, Some(&selected)), None);
        quick.request = Some((CodeAction::Reveal, selected.otp_fingerprint()));
        assert!(matches!(
            quick.take_code_request(None, Some(&first)),
            Some(Err(_))
        ));

        quick
            .session
            .temporary
            .as_mut()
            .unwrap()
            .replace_records(vec![first])
            .unwrap();
        quick.request = Some((CodeAction::Copy, selected.otp_fingerprint()));
        assert!(matches!(
            quick.take_code_request(None, Some(&selected)),
            Some(Err(_))
        ));
    }
}
