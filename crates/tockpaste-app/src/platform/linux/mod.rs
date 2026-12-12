mod portal;
mod quick;
mod tray;
mod x11;

pub use quick::forward_quick_request;

use super::{Command, Locale, Message};
use crate::{palette::Palette, preferences::Preferences};
use eframe::egui;
use std::sync::{OnceLock, mpsc};

pub fn use_x11() -> bool {
    static X11: OnceLock<bool> = OnceLock::new();
    *X11.get_or_init(|| std::env::var_os("DISPLAY").is_some() && x11rb::connect(None).is_ok())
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
    Failed(Message),
    ConfigureFailed,
}

#[derive(Clone)]
struct Events {
    ctx: egui::Context,
    tx: mpsc::Sender<Event>,
}

impl Events {
    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            self.ctx.request_repaint_of(egui::ViewportId::ROOT);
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
    capture: Option<x11::Capture>,
    error: Option<Message>,
    portal: Option<async_channel::Sender<()>>,
    binding: Option<String>,
    configure_error: Option<Message>,
    _quick_service: async_channel::Sender<()>,
}

impl Platform {
    pub fn new(ctx: &egui::Context, prefs: &Preferences, locale: Locale) -> Self {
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
            configure_error: None,
            _quick_service: service,
        };
        if prefs.hotkey.is_empty() {
            platform.error = Some(Message::new("shortcut_unavailable"));
        } else if wayland_session() {
            platform.connect_portal();
        } else if let Err(error) = platform.set_hotkey(&prefs.hotkey) {
            platform.error = Some(error);
        }
        platform
    }

    fn connect_portal(&mut self) {
        self.error = Some(Message::new("shortcut_unavailable"));
        self.portal = Some(portal::start(self.events.clone(), self.state.locale));
    }

    pub fn poll(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        for event in self.rx.try_iter() {
            match event {
                Event::Command(Command::Quick) if self.capture.is_some() => self.capture = None,
                Event::Command(cmd) => commands.push(cmd),
                Event::Tray(online) => self.tray_online = Some(online),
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
        self.state.visible && self.tray_online == Some(true) && !self.tray.is_closed()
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
        self.state.palette = palette;
        let _ = self.tray.try_send(self.state);
    }

    pub fn portal_binding(&self) -> Option<&str> {
        self.binding.as_deref()
    }

    pub fn hotkey_error(&self) -> Option<&Message> {
        self.configure_error.as_ref().or(self.error.as_ref())
    }

    pub fn start_hotkey_capture(&mut self) -> Result<(), Message> {
        self.configure_error = None;
        if let Some(portal) = &self.portal {
            if portal.is_closed() {
                self.connect_portal();
            } else {
                let _ = portal.try_send(());
            }
        } else {
            self.capture = Some(x11::Capture::default());
        }
        Ok(())
    }

    pub fn hotkey_capture_text(&self) -> Option<String> {
        self.capture.as_ref().map(|capture| capture.text.clone())
    }

    pub fn take_hotkey_capture(&mut self) -> Option<Result<Option<String>, Message>> {
        let capture = self.capture.as_mut()?;
        let result = self.events.ctx.input(|input| capture.update(input))?;
        self.capture = None;
        Some(result)
    }

    pub fn cancel_hotkey_capture(&mut self) {
        self.capture = None;
    }

    pub fn set_hotkey(&mut self, binding: &str) -> Result<(), Message> {
        // Keep the previous grab until the new one has succeeded.
        self.hotkey = Some(x11::register(binding, self.events.clone())?);
        self.error = None;
        Ok(())
    }
}
