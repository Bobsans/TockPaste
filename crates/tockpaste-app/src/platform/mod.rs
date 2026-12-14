#[cfg(not(windows))]
use crate::locale::{Locale, Message};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::Platform;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod capture;
#[cfg(target_os = "linux")]
pub use linux::{
    APP_ID, Platform, WindowBackend, composited, forward_launch, identify_main, install_launcher,
    skip_taskbar, window_backend,
};

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub mod autostart;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod event_loop;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_hotkey;
#[cfg(windows)]
mod windows_tray;

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub(crate) use event_loop::direct_repaint;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub use event_loop::{UiContext, run_native};
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub(crate) fn direct_repaint() -> bool {
    false
}
#[cfg(windows)]
pub use windows::{Platform, SingleInstance};

#[cfg(windows)]
pub fn is_packaged() -> std::io::Result<bool> {
    use windows_sys::Win32::{
        Foundation::{APPMODEL_ERROR_NO_PACKAGE, ERROR_INSUFFICIENT_BUFFER},
        Storage::Packaging::Appx::GetCurrentPackageFullName,
    };

    let mut length = 0;
    // SAFETY: A null buffer and zero capacity query only the required length.
    match unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) } {
        APPMODEL_ERROR_NO_PACKAGE => Ok(false),
        ERROR_INSUFFICIENT_BUFFER => Ok(true),
        error => Err(std::io::Error::from_raw_os_error(error as i32)),
    }
}

#[derive(Clone, Copy)]
pub enum Command {
    #[cfg(windows)]
    TrayMenu([i32; 2]),
    Open,
    Settings,
    #[cfg(target_os = "linux")]
    StartQuick,
    #[cfg(target_os = "linux")]
    ShortcutUpdated,
    Quick,
    Lock,
    Exit,
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
static UNAVAILABLE: Message = Message::new("shortcut_unavailable");

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub struct Platform {
    clipboard: Option<arboard::Clipboard>,
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl Platform {
    pub fn new(
        _ctx: &eframe::egui::Context,
        _prefs: &crate::preferences::Preferences,
        _locale: Locale,
    ) -> Self {
        Self { clipboard: None }
    }

    pub fn poll(&mut self) -> Vec<Command> {
        Vec::new()
    }

    pub fn can_run_in_background(&self) -> bool {
        false
    }

    pub fn hotkey_error(&self) -> Option<&Message> {
        Some(&UNAVAILABLE)
    }

    pub fn start_hotkey_capture(&mut self) -> Result<(), Message> {
        Err(Message::new("shortcut_unavailable"))
    }

    pub fn hotkey_capture_text(&self) -> Option<String> {
        None
    }

    pub fn take_hotkey_capture(&mut self) -> Option<Result<Option<String>, Message>> {
        None
    }

    pub fn cancel_hotkey_capture(&mut self) {}

    pub fn set_tray_locale(&mut self, _locale: Locale) {}

    pub fn set_tray_unlocked(&mut self, _unlocked: bool) {}

    pub fn set_hotkey(&mut self, _: &str) -> Result<(), Message> {
        Err(Message::new("shortcut_unavailable"))
    }
}

#[cfg(not(windows))]
impl Platform {
    pub fn copy(&mut self, code: &str, _: u64) -> Result<Message, Message> {
        #[cfg(target_os = "linux")]
        if window_backend() == Ok(WindowBackend::Wayland) {
            // Use the focused winit seat and its input serial. arboard's X11
            // clipboard cannot own a selection in a Wayland-only session.
            self.copy_wayland(code);
            return Ok(Message::new("code_copied_persistent"));
        }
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
