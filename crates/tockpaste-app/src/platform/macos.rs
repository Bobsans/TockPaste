use super::{Command, Locale, Message, capture::Capture};
use crate::{palette::Palette, preferences::Preferences};
use eframe::egui;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSImage, NSMenu, NSMenuItem,
    NSSquareStatusItemLength, NSStatusBar, NSStatusItem,
};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSSize, NSString, ns_string};
use std::cell::RefCell;
use std::sync::mpsc;

struct MenuState {
    ctx: egui::Context,
    pending: RefCell<Vec<Command>>,
}

pub struct Platform {
    pub(super) clipboard: Option<arboard::Clipboard>,
    tray: Option<Tray>,
    ctx: egui::Context,
    manager: Option<GlobalHotKeyManager>,
    shortcut: Option<HotKey>,
    pressed: mpsc::Receiver<u32>,
    error: Option<Message>,
    capture: Option<Capture>,
}

impl Platform {
    pub fn new(ctx: &egui::Context, prefs: &Preferences, locale: Locale) -> Self {
        let (tx, pressed) = mpsc::channel();
        let manager = MainThreadMarker::new().and_then(|_| GlobalHotKeyManager::new().ok());
        if manager.is_some() {
            let repaint = ctx.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state() == HotKeyState::Pressed && tx.send(event.id()).is_ok() {
                    repaint.request_repaint_of(egui::ViewportId::ROOT);
                }
            }));
        }
        let mut platform = Self {
            clipboard: None,
            tray: Tray::new(ctx, prefs, locale),
            ctx: ctx.clone(),
            manager,
            shortcut: None,
            pressed,
            error: None,
            capture: None,
        };
        platform.error = platform.set_hotkey(&prefs.hotkey).err();
        platform
    }

    pub fn poll(&mut self) -> Vec<Command> {
        let mut commands = self.tray.as_ref().map(Tray::poll).unwrap_or_default();
        if self
            .pressed
            .try_iter()
            .any(|id| self.shortcut.is_some_and(|key| key.id() == id))
            && self.capture.take().is_none()
        {
            commands.push(Command::Quick);
        }
        commands
    }

    pub fn set_dock_visible(&self, visible: bool) {
        if let Some(mtm) = MainThreadMarker::new() {
            let policy = if visible {
                NSApplicationActivationPolicy::Regular
            } else {
                NSApplicationActivationPolicy::Accessory
            };
            NSApplication::sharedApplication(mtm).setActivationPolicy(policy);
        }
    }

    pub fn can_run_in_background(&self) -> bool {
        self.tray.as_ref().is_some_and(Tray::visible)
    }
    pub fn set_tray_visible(&self, visible: bool) -> bool {
        self.tray
            .as_ref()
            .is_some_and(|tray| tray.set_visible(visible))
    }
    pub fn set_tray_locale(&mut self, locale: Locale) {
        if let Some(tray) = &mut self.tray {
            tray.set_locale(locale);
        }
    }
    pub fn set_tray_unlocked(&mut self, unlocked: bool) {
        if let Some(tray) = &mut self.tray {
            tray.set_unlocked(unlocked);
        }
    }
    pub fn set_palette(&self, palette: Palette) {
        if let Some(tray) = &self.tray {
            tray.set_palette(palette);
        }
    }
    pub fn hotkey_error(&self) -> Option<&Message> {
        self.error.as_ref()
    }
    pub fn start_hotkey_capture(&mut self) -> Result<(), Message> {
        self.capture = Some(Capture::default());
        Ok(())
    }
    pub fn hotkey_capture_text(&self) -> Option<String> {
        self.capture.as_ref().map(|c| c.text.clone())
    }
    pub fn take_hotkey_capture(&mut self) -> Option<Result<Option<String>, Message>> {
        let capture = self.capture.as_mut()?;
        let result = self.ctx.input(|input| capture.update(input))?;
        self.capture = None;
        Some(result)
    }
    pub fn cancel_hotkey_capture(&mut self) {
        self.capture = None;
    }
    pub fn set_hotkey(&mut self, binding: &str) -> Result<(), Message> {
        let key = binding
            .parse::<HotKey>()
            .map_err(|_| Message::new("shortcut_parse_error"))?;
        let manager = self
            .manager
            .as_ref()
            .ok_or(Message::new("shortcut_unavailable"))?;
        if self.shortcut == Some(key) {
            return Ok(());
        }
        manager
            .register(key)
            .map_err(|_| Message::new("shortcut_register_error"))?;
        if let Some(previous) = self.shortcut
            && manager.unregister(previous).is_err()
        {
            let _ = manager.unregister(key);
            return Err(Message::new("shortcut_replace_error"));
        }
        self.shortcut = Some(key);
        self.error = None;
        Ok(())
    }
}

const ENTRIES: &[(&str, Command)] = &[
    ("tray_open", Command::Open),
    ("quick_panel", Command::Quick),
    ("lock", Command::Lock),
    ("settings", Command::Settings),
    ("about", Command::About),
    ("exit", Command::Exit),
];

define_class!(
    // SAFETY: NSObject has no subclassing requirements and AppKit calls this on the main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenuState]
    #[name = "TockPasteMenuTarget"]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(choose:))]
        fn choose(&self, sender: &NSMenuItem) {
            if let Some(&(_, command)) = ENTRIES.get(sender.tag() as usize) {
                if !matches!(command, Command::Lock | Command::Exit) {
                    #[allow(deprecated)]
                    NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
                }
                self.ivars().pending.borrow_mut().push(command);
                self.ivars().ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        }
    }
);

pub(super) struct Tray {
    item: Retained<NSStatusItem>,
    target: Retained<MenuTarget>,
    locale: Locale,
    unlocked: bool,
}

impl Tray {
    pub fn new(ctx: &egui::Context, prefs: &Preferences, locale: Locale) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let target = MenuTarget::alloc(mtm).set_ivars(MenuState {
            ctx: ctx.clone(),
            pending: RefCell::default(),
        });
        // SAFETY: Initialize the NSObject superclass after setting our Rust state.
        let target = unsafe { msg_send![super(target), init] };
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
        let tray = Self {
            item,
            target,
            locale,
            unlocked: false,
        };
        tray.set_palette(prefs.palette);
        tray.rebuild();
        tray.set_visible(prefs.show_tray_icon);
        Some(tray)
    }

    pub fn poll(&self) -> Vec<Command> {
        self.target.ivars().pending.take()
    }

    pub fn visible(&self) -> bool {
        self.item.isVisible()
    }

    pub fn set_visible(&self, visible: bool) -> bool {
        self.item.setVisible(visible);
        self.visible() == visible
    }

    pub fn set_palette(&self, palette: Palette) {
        if let Some(button) = self.item.button(self.target.mtm())
            && let Some(image) =
                NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(palette.icon_png()))
        {
            image.setSize(NSSize::new(18.0, 18.0));
            button.setImage(Some(&image));
            button.setToolTip(Some(ns_string!("TockPaste")));
        }
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
        self.rebuild();
    }

    pub fn set_unlocked(&mut self, unlocked: bool) {
        self.unlocked = unlocked;
        self.rebuild();
    }

    fn rebuild(&self) {
        let mtm = self.target.mtm();
        let menu = NSMenu::new(mtm);
        for (index, &(label, command)) in ENTRIES.iter().enumerate() {
            if matches!(command, Command::Lock) && !self.unlocked {
                continue;
            }
            if matches!(command, Command::Settings | Command::Exit) {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
            let item = NSMenuItem::new(mtm);
            item.setTitle(&NSString::from_str(self.locale.text(label)));
            item.setTag(index as isize);
            // SAFETY: Tray retains the target and choose: accepts the sending NSMenuItem.
            unsafe {
                item.setTarget(Some(&self.target));
                item.setAction(Some(sel!(choose:)));
            }
            menu.addItem(&item);
        }
        self.item.setMenu(Some(&menu));
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.item.setMenu(None);
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
