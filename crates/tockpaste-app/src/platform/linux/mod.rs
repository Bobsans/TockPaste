pub(super) mod desktop;
mod gnome;
mod labwc;
pub(super) mod login;
mod portal;
mod quick;
mod tray;
mod wayland;
mod x11;

pub use desktop::{APP_ID, install_launcher};
pub use quick::forward_launch;
pub use x11::{composited, identify_main, skip_taskbar};

use super::{Command, Locale, Message};
use crate::{palette::Palette, preferences::Preferences};
use eframe::egui;
use std::sync::{OnceLock, mpsc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBackend {
    X11,
    Wayland,
}

fn select_backend(
    x_display: bool,
    x_keyboard: bool,
    wayland: bool,
) -> Result<WindowBackend, &'static str> {
    // Prefer XWayland for tray hiding, but winit panics if it cannot load its
    // X11 keyboard extension. A working DISPLAY alone does not guarantee that.
    match (x_display, x_keyboard, wayland) {
        (true, true, _) => Ok(WindowBackend::X11),
        (_, _, true) => Ok(WindowBackend::Wayland),
        (true, false, false) => Err(
            "X11 requires libxkbcommon-x11.so.0. On Ubuntu or Debian, run sudo apt install libxkbcommon-x11-0 and restart TockPaste.",
        ),
        _ => Err("No display available. Start TockPaste in a Wayland or X11 desktop session."),
    }
}

pub fn window_backend() -> Result<WindowBackend, &'static str> {
    static BACKEND: OnceLock<Result<WindowBackend, &'static str>> = OnceLock::new();
    *BACKEND.get_or_init(|| {
        let configured = |key| std::env::var_os(key).is_some_and(|value| !value.is_empty());
        if xkbcommon_dl::xkbcommon_option().is_none()
            || xkbcommon_dl::xkbcommon_compose_option().is_none()
        {
            return Err(
                "Could not load libxkbcommon.so.0. On Ubuntu or Debian, install libxkbcommon0.",
            );
        }
        let x_display = configured("DISPLAY") && x11rb::connect(None).is_ok();
        select_backend(
            x_display,
            x_display && xkbcommon_dl::x11::xkbcommon_x11_option().is_some(),
            configured("WAYLAND_DISPLAY") || configured("WAYLAND_SOCKET"),
        )
    })
}

fn wayland_session() -> bool {
    match std::env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("wayland") => true,
        Ok("x11") => false,
        _ => {
            std::env::var_os("WAYLAND_DISPLAY").is_some()
                && std::env::var_os("WSL_DISTRO_NAME").is_none()
        }
    }
}

enum Event {
    Command(Command),
    Tray(bool),
    Binding(Option<String>),
    CustomShortcut(gnome::Settings, Option<String>),
    Labwc(labwc::Settings, Option<String>),
    Failed(Message),
    ConfigureFailed,
}

#[derive(Clone)]
struct Events {
    ctx: super::UiContext,
    tx: mpsc::Sender<Event>,
}

impl Events {
    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            self.ctx.wake();
        }
    }
}

pub struct Platform {
    pub(super) clipboard: Option<arboard::Clipboard>,
    events: Events,
    rx: mpsc::Receiver<Event>,
    tray: async_channel::Sender<tray::State>,
    state: tray::State,
    tray_online: Option<bool>,
    hotkey: Option<x11::Hotkey>,
    capture: Option<super::capture::Capture>,
    error: Option<Message>,
    portal: Option<async_channel::Sender<()>>,
    binding: Option<String>,
    custom_shortcut: Option<gnome::Settings>,
    labwc: Option<labwc::Settings>,
    configure_error: Option<Message>,
    launcher: Option<zbus::Connection>,
}

impl Platform {
    pub(super) fn copy_wayland(&self, code: &str) {
        self.events.ctx.get().copy_text(code.to_owned());
    }

    pub fn copy_toast_anchor(ctx: &egui::Context) -> Option<egui::Pos2> {
        let (window, size) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().monitor_size));
        let monitor = window.and_then(|rect| x11::monitor_bounds(rect, ctx.pixels_per_point()));
        monitor
            .or_else(|| size.map(|size| egui::Rect::from_min_size(egui::Pos2::ZERO, size)))
            .map(|rect| {
                // Xfce's floating launcher does not reserve a work area.
                let floating = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|s| {
                    s.split(':').any(|name| {
                        name.eq_ignore_ascii_case("xfce") || name.eq_ignore_ascii_case("labwc")
                    })
                });
                rect.center_bottom() - egui::vec2(0.0, if floating { 40.0 } else { 0.0 })
            })
    }

    pub fn attach(ctx: &egui::Context) {
        if window_backend() == Ok(WindowBackend::Wayland) && !ctx.embed_viewports() {
            ctx.add_plugin(wayland::RestoreWindow::default());
        }
    }

    pub fn new(ctx: &super::UiContext, prefs: &Preferences, locale: Locale) -> Self {
        let (tx, rx) = mpsc::channel();
        let events = Events {
            ctx: ctx.clone(),
            tx,
        };
        let service = quick::start(events.clone());
        let state = tray::State {
            visible: prefs.show_tray_icon,
            locale,
            palette: prefs.palette,
            unlocked: false,
        };
        let tray = tray::start(events.clone(), state);
        let mut platform = Self {
            clipboard: None,
            events,
            rx,
            tray,
            state,
            tray_online: None,
            hotkey: None,
            capture: None,
            error: None,
            portal: None,
            binding: None,
            custom_shortcut: None,
            labwc: None,
            configure_error: None,
            launcher: service,
        };
        if prefs.hotkey.is_empty() {
            platform.error = Some(Message::new("shortcut_unavailable"));
        } else if wayland_session() {
            platform.connect_portal(&prefs.hotkey);
        } else if let Err(error) = platform.set_hotkey(&prefs.hotkey) {
            // Cinnamon and GNOME can keep a Wayland custom binding on X11.
            // A failed grab is expected when the shell owns our shortcut.
            if let Some(settings) = gnome::Settings::detect()
                && settings.active(&prefs.hotkey)
            {
                platform.custom_shortcut = Some(settings);
                platform.binding = Some(prefs.hotkey.clone());
            } else {
                platform.error = Some(error);
            }
        }
        platform
    }

    fn connect_portal(&mut self, preferred: &str) {
        self.error = Some(Message::new("shortcut_unavailable"));
        self.portal = Some(portal::start(
            self.events.clone(),
            self.state.locale,
            preferred.to_owned(),
        ));
    }

    pub fn poll(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        for event in self.rx.try_iter() {
            match event {
                Event::Command(Command::Quick) if self.capture.is_some() => self.capture = None,
                Event::Command(cmd) => commands.push(cmd),
                Event::Tray(online) => self.tray_online = Some(online),
                Event::Labwc(settings, binding) => {
                    self.portal = None;
                    self.labwc = Some(settings);
                    self.binding = binding;
                    self.error = None;
                    self.configure_error = None;
                }
                Event::CustomShortcut(settings, binding) => {
                    self.portal = None;
                    self.custom_shortcut = Some(settings);
                    self.binding = binding;
                    self.error = None;
                    self.configure_error = None;
                }
                Event::Binding(binding) => {
                    self.configure_error = None;
                    self.error = binding
                        .is_none()
                        .then(|| Message::new("shortcut_unavailable"));
                    self.binding = binding;
                }
                Event::Failed(error) => {
                    self.error = Some(error);
                    self.binding = None;
                }
                Event::ConfigureFailed => {
                    self.configure_error = Some(Message::new("shortcut_replace_error"))
                }
            }
        }
        commands
    }

    pub fn can_run_in_background(&self) -> bool {
        if self.state.visible {
            // A missing tray host is different from intentionally hiding the icon.
            self.tray_online == Some(true) && !self.tray.is_closed()
        } else {
            self.launcher.is_some()
                || self.hotkey.as_ref().is_some_and(x11::Hotkey::active)
                || (self.custom_shortcut.is_none() && self.binding.is_some())
        }
    }

    pub fn tray_unavailable(&self) -> bool {
        self.state.visible && (self.tray_online == Some(false) || self.tray.is_closed())
    }

    pub fn set_tray_visible(&mut self, visible: bool) -> bool {
        let next = tray::State {
            visible,
            ..self.state
        };
        if self.tray.try_send(next).is_err() {
            return false;
        }
        self.state = next;
        self.tray_online = None;
        true
    }

    pub fn set_tray_locale(&mut self, locale: Locale) {
        self.state.locale = locale;
        let _ = self.tray.try_send(self.state);
    }

    pub fn set_tray_unlocked(&mut self, unlocked: bool) {
        self.state.unlocked = unlocked;
        let _ = self.tray.try_send(self.state);
    }

    pub fn set_palette(&mut self, palette: Palette) {
        desktop::install_launcher(palette);
        self.state.palette = palette;
        let _ = self.tray.try_send(self.state);
    }

    pub fn portal_binding(&self) -> Option<&str> {
        self.binding.as_deref()
    }

    pub fn needs_shortcut(&self) -> bool {
        (self.custom_shortcut.is_some() || self.labwc.is_some() || self.portal.is_some())
            && self.binding.is_none()
    }

    pub fn hotkey_error(&self) -> Option<&Message> {
        self.configure_error.as_ref().or(self.error.as_ref())
    }

    pub fn start_hotkey_capture(&mut self) -> Result<(), Message> {
        self.configure_error = None;
        if let Some(settings) = &mut self.custom_shortcut
            && let Some(binding) = settings.restore.take()
            && settings.missing_target(&binding)
        {
            return self.set_hotkey(&binding);
        }
        if let Some(portal) = &self.portal {
            if portal.is_closed() {
                self.connect_portal("");
            } else {
                let _ = portal.try_send(());
            }
        } else {
            self.capture = Some(super::capture::Capture::default());
        }
        Ok(())
    }

    pub fn hotkey_capture_text(&self) -> Option<String> {
        self.capture.as_ref().map(|capture| capture.text.clone())
    }

    pub fn take_hotkey_capture(&mut self) -> Option<Result<Option<String>, Message>> {
        let capture = self.capture.as_mut()?;
        let result = self.events.ctx.get().input(|input| capture.update(input))?;
        self.capture = None;
        Some(result)
    }

    pub fn cancel_hotkey_capture(&mut self) {
        self.capture = None;
    }

    pub fn set_hotkey(&mut self, binding: &str) -> Result<(), Message> {
        if let Some(settings) = &self.labwc {
            settings.register(self.binding.as_deref(), binding)?;
            self.binding = Some(binding.to_owned());
            self.error = None;
            return Ok(());
        }
        if let Some(settings) = &self.custom_shortcut {
            settings.register(binding)?;
            self.binding = Some(binding.to_owned());
            self.error = None;
            return Ok(());
        }
        // Keep the previous grab until the new one has succeeded.
        self.hotkey = Some(x11::register(binding, self.events.clone())?);
        self.error = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a Budgie session with XWayland and an isolated GSettings keyfile"]
    fn budgie_session_integration() {
        assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("keyfile"));
        assert!(
            std::env::var("XDG_CONFIG_HOME")
                .unwrap()
                .starts_with("/tmp/")
        );
        wayland::restore_xwayland_display();
        assert_eq!(window_backend(), Ok(WindowBackend::X11));
        let _clipboard = arboard::Clipboard::new().unwrap();
        let settings = gnome::Settings::detect().unwrap();
        settings.register("Ctrl+Alt+Y").unwrap();
        assert!(settings.active("Ctrl+Alt+Y"));
        settings.register("Ctrl+Alt+O").unwrap();
        assert!(settings.active("Ctrl+Alt+O"));
        assert!(!settings.active("Ctrl+Alt+Y"));
    }

    #[test]
    fn wayland_does_not_require_the_x11_keyboard_library() {
        assert_eq!(
            select_backend(true, false, true),
            Ok(WindowBackend::Wayland)
        );
        assert_eq!(
            select_backend(false, false, true),
            Ok(WindowBackend::Wayland)
        );
        assert_eq!(select_backend(true, true, true), Ok(WindowBackend::X11));
    }

    #[test]
    fn x11_only_reports_a_missing_dependency_before_winit_starts() {
        assert_eq!(select_backend(true, true, false), Ok(WindowBackend::X11));
        assert!(
            select_backend(true, false, false)
                .unwrap_err()
                .contains("libxkbcommon-x11-0")
        );
        assert!(
            select_backend(false, false, false)
                .unwrap_err()
                .contains("No display")
        );
    }
}
