#[cfg(not(windows))]
use crate::locale::{Locale, Message};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{Platform, forward_quick_request, use_x11};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_event_loop;
#[cfg(windows)]
mod windows_hotkey;
#[cfg(windows)]
mod windows_tray;

#[cfg(not(windows))]
pub use eframe::run_native;
#[cfg(windows)]
pub use windows::{Platform, SingleInstance};
#[cfg(windows)]
pub use windows_event_loop::run_native;

#[derive(Clone, Copy)]
pub enum Command {
    #[cfg(windows)]
    TrayMenu([i32; 2]),
    Open,
    Quick,
    Lock,
    About,
    Exit,
}

#[cfg(not(any(windows, target_os = "linux")))]
static WINDOWS_ONLY: Message = Message::new("shortcut_windows_only");

#[cfg(not(any(windows, target_os = "linux")))]
pub struct Platform {
    clipboard: Option<arboard::Clipboard>,
}

#[cfg(not(any(windows, target_os = "linux")))]
impl Platform {
    pub fn new(_: &eframe::egui::Context, _: &crate::preferences::Preferences, _: Locale) -> Self {
        Self { clipboard: None }
    }

    pub fn poll(&mut self) -> Vec<Command> {
        Vec::new()
    }

    pub fn can_run_in_background(&self) -> bool {
        false
    }

    pub fn hotkey_error(&self) -> Option<&Message> {
        Some(&WINDOWS_ONLY)
    }

    pub fn start_hotkey_capture(&mut self) -> Result<(), Message> {
        Err(Message::new("shortcut_windows_only"))
    }

    pub fn hotkey_capture_text(&self) -> Option<String> {
        None
    }

    pub fn take_hotkey_capture(&mut self) -> Option<Result<Option<String>, Message>> {
        None
    }

    pub fn cancel_hotkey_capture(&mut self) {}

    pub fn set_tray_locale(&self, _: Locale) {}

    pub fn set_tray_unlocked(&self, _: bool) {}

    pub fn set_hotkey(&mut self, _: &str) -> Result<(), Message> {
        Err(Message::new("shortcut_windows_only"))
    }
}

#[cfg(not(windows))]
impl Platform {
    pub fn copy(&mut self, code: &str, _: u64) -> Result<Message, Message> {
        if self.clipboard.is_none() {
            self.clipboard =
                Some(arboard::Clipboard::new().map_err(|_| Message::new("clipboard_unavailable"))?);
        }
        self.clipboard
            .as_mut()
            .expect("clipboard initialized")
            .set_text(code)
            .map_err(|_| Message::new("clipboard_copy_error"))?;
        Ok(Message::new("code_copied_persistent"))
    }

    pub fn clear_copy(&mut self) {}

    pub fn main_is_focused(&self, ctx: &eframe::egui::Context) -> bool {
        ctx.input(|input| {
            input
                .raw
                .viewports
                .get(&eframe::egui::ViewportId::ROOT)
                .and_then(|viewport| viewport.focused)
                .unwrap_or_default()
        })
    }

    pub fn repaint_main(&self, ctx: &eframe::egui::Context) {
        ctx.request_repaint_of(eframe::egui::ViewportId::ROOT);
    }
}
