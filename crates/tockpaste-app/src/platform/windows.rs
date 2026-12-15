use std::cell::Cell;
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{copy_nonoverlapping, null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::{
    Win32::{
        Foundation::{
            GlobalFree, HGLOBAL, HWND, LPARAM, LRESULT, WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0,
            WPARAM,
        },
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardOwner, GetClipboardSequenceNumber,
                OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
            },
            LibraryLoader::GetModuleHandleW,
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            RemoteDesktop::{
                NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
                WTSUnRegisterSessionNotification,
            },
            Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        },
        UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW,
            GWLP_USERDATA, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
            IsIconic, IsWindowVisible, KillTimer, PostMessageW, RegisterClassW, SetTimer,
            SetWindowLongPtrW, WM_APP, WM_HOTKEY, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW,
        },
    },
    core::PCWSTR,
    w,
};
use zeroize::Zeroizing;

use crate::locale::{Locale, Message};
use crate::palette::Palette;
use crate::preferences::Preferences;

use super::Command;
use super::event_loop::repaint_hidden_window;
use super::windows_hotkey::{Capture, Shortcut};
use super::windows_tray::{TrayIcon, WindowIcons};

const CF_UNICODETEXT: u32 = 13;
const WTS_SESSION_LOCK: WPARAM = 7;
const CLIPBOARD_TIMER: usize = 1;
const SESSION_RETRY_TIMER: usize = 2;
const SESSION_RETRY_DELAY: Duration = Duration::from_secs(5);
const EVENT_WINDOW_CLASS: PCWSTR = w!("TockPasteEvents");
const OPEN_EXISTING: u32 = WM_APP + 2;

enum SessionWatch {
    Detached,
    Pending(Instant),
    Registered,
}

impl SessionWatch {
    fn refresh(&mut self, now: Instant, register: impl FnOnce() -> bool) {
        if matches!(self, Self::Pending(at) if now >= *at) {
            *self = if register() {
                Self::Registered
            } else {
                Self::Pending(now + SESSION_RETRY_DELAY)
            };
        }
    }
}

#[cfg(all(test, feature = "store-tools"))]
#[path = "../../../../tools/windows/msix_tests.rs"]
mod msix_tests;

pub struct SingleInstance(OwnedHandle);

impl SingleInstance {
    pub fn acquire(background: bool) -> io::Result<Option<Self>> {
        let mutex = unsafe { CreateMutexW(null(), 0, w!("Local\\TockPaste.SingleInstance")) };
        if mutex.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mutex = unsafe { OwnedHandle::from_raw_handle(mutex) };
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut wait_ms = 0;
        loop {
            match unsafe { WaitForSingleObject(mutex.as_raw_handle(), wait_ms) } {
                WAIT_OBJECT_0 | WAIT_ABANDONED => return Ok(Some(Self(mutex))),
                WAIT_FAILED => return Err(io::Error::last_os_error()),
                _ => {}
            }
            if background || Self::request_open() || Instant::now() >= deadline {
                return Ok(None);
            }
            // A concurrent launch can hold the mutex before its window is ready.
            wait_ms = 25;
        }
    }

    fn request_open() -> bool {
        unsafe {
            let window = FindWindowW(EVENT_WINDOW_CLASS, null());
            let mut process = 0;
            if window.is_null() || GetWindowThreadProcessId(window, &mut process) == 0 {
                return false;
            }
            AllowSetForegroundWindow(process);
            PostMessageW(window, OPEN_EXISTING, 0, 0) != 0
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}

pub struct Platform {
    hotkey: Option<Shortcut>,
    suspended_hotkey: Option<Shortcut>,
    hotkey_error: Option<Message>,
    capture: Option<Capture>,
    tray: Option<TrayIcon>,
    window_icons: WindowIcons,
    event_window: Option<EventWindow>,
    session_watch: SessionWatch,
    copied: Option<(u32, Instant)>,
    wake: Arc<Wake>,
}

impl Platform {
    pub(crate) fn detached(ctx: &super::UiContext) -> Self {
        Self {
            hotkey: None,
            suspended_hotkey: None,
            hotkey_error: None,
            capture: None,
            tray: None,
            window_icons: WindowIcons::default(),
            event_window: None,
            session_watch: SessionWatch::Detached,
            copied: None,
            wake: Arc::new(Wake {
                ctx: ctx.clone(),
                main_window: AtomicIsize::new(0),
                open_requested: AtomicBool::new(false),
                session_locked: AtomicBool::new(false),
                clipboard_timer_elapsed: AtomicBool::new(false),
                hotkey_pressed: AtomicU32::new(0),
            }),
        }
    }

    pub fn new(ctx: &super::UiContext, preferences: &Preferences, locale: Locale) -> Self {
        let mut platform = Self::detached(ctx);
        platform.tray = TrayIcon::new(
            platform.wake.clone(),
            locale,
            preferences.show_tray_icon,
            preferences.palette,
        );
        platform.event_window = EventWindow::new(platform.wake.clone());
        platform.session_watch = SessionWatch::Pending(Instant::now());
        platform.refresh_session_watch();
        if let Err(error) = platform.set_hotkey(&preferences.hotkey) {
            platform.hotkey_error = Some(error);
        }
        platform
    }

    pub fn session_lock_unavailable(&self) -> bool {
        matches!(self.session_watch, SessionWatch::Pending(_))
    }

    fn refresh_session_watch(&mut self) {
        let Some(window) = &self.event_window else {
            return;
        };
        self.session_watch.refresh(Instant::now(), || {
            // Login may precede the WTS service. A native timer also wakes a hidden app.
            unsafe {
                if WTSRegisterSessionNotification(window.handle, NOTIFY_FOR_THIS_SESSION) != 0 {
                    KillTimer(window.handle, SESSION_RETRY_TIMER);
                    return true;
                }
                if SetTimer(
                    window.handle,
                    SESSION_RETRY_TIMER,
                    SESSION_RETRY_DELAY.as_millis() as u32,
                    None,
                ) == 0
                {
                    // Retry on the next poll even if neither wake mechanism is available.
                    let wake = Arc::downgrade(&window.wake);
                    let _ = std::thread::Builder::new()
                        .name("session-retry".into())
                        .spawn(move || {
                            std::thread::sleep(SESSION_RETRY_DELAY);
                            if let Some(wake) = wake.upgrade() {
                                wake.request();
                            }
                        });
                }
            }
            false
        });
    }

    pub fn poll(&mut self) -> Vec<Command> {
        self.refresh_session_watch();
        let timer_elapsed = self
            .wake
            .clipboard_timer_elapsed
            .swap(false, Ordering::Relaxed);
        if let Some((_, expiry)) = self.copied {
            let remaining = expiry.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.clear_copy();
            } else if let Some(window) = &self.event_window
                && (timer_elapsed || !window.clipboard_timer_armed.get())
            {
                window.start_clipboard_timer(remaining);
            }
        }
        let mut commands = Vec::new();
        if self.wake.session_locked.swap(false, Ordering::Relaxed) {
            commands.push(Command::Lock);
        }
        if self.wake.open_requested.swap(false, Ordering::Relaxed) {
            commands.push(Command::Open);
        }
        let pressed = self.wake.hotkey_pressed.swap(0, Ordering::Relaxed);
        if self.capture.is_none() && self.hotkey.is_some_and(|key| key.id() == pressed) {
            commands.push(Command::Quick);
        }
        if let Some(tray) = &self.tray {
            commands.extend(tray.take_commands());
        }
        commands
    }

    pub fn can_run_in_background(&self) -> bool {
        // The event window handles both the shortcut and second-launch activation.
        self.tray
            .as_ref()
            .is_some_and(|tray| tray.is_visible() || self.event_window.is_some())
    }

    pub fn set_tray_visible(&self, visible: bool) -> bool {
        self.tray
            .as_ref()
            .is_some_and(|tray| tray.set_visible(visible))
    }

    pub fn bind_main_window(&mut self, frame: &eframe::Frame) {
        if let Ok(handle) = frame.window_handle()
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            let window = handle.hwnd.get();
            self.wake.main_window.store(window, Ordering::Relaxed);
            self.window_icons
                .update(window as HWND, Palette::current(self.wake.ctx.get()));
        }
    }

    pub fn set_palette(&mut self, palette: Palette) {
        let window = self.wake.main_window.load(Ordering::Relaxed) as HWND;
        if !window.is_null() {
            self.window_icons.update(window, palette);
        }
        if let Some(tray) = &self.tray {
            tray.set_palette(palette);
        }
    }

    pub fn main_is_focused(&self, _: &egui::Context) -> bool {
        let window = self.wake.main_window.load(Ordering::Relaxed) as HWND;
        !window.is_null() && unsafe { GetForegroundWindow() == window }
    }

    pub fn repaint_main(&self, _: &egui::Context) {
        self.wake.request();
    }

    pub fn hotkey_error(&self) -> Option<&Message> {
        self.hotkey_error.as_ref()
    }

    pub fn start_hotkey_capture(&mut self) -> Result<(), Message> {
        self.cancel_hotkey_capture();
        let events = self
            .event_window
            .as_ref()
            .ok_or(Message::new("shortcut_unavailable"))?;
        let window = self.wake.main_window.load(Ordering::Relaxed) as HWND;
        let capture = Capture::start(window)?;
        if let Some(binding) = self.hotkey {
            if !binding.unregister(events.handle) {
                return Err(Message::new("shortcut_suspend_error"));
            }
            self.suspended_hotkey = self.hotkey.take();
        }
        self.capture = Some(capture);
        Ok(())
    }

    pub fn hotkey_capture_text(&self) -> Option<String> {
        self.capture.as_ref().map(Capture::text)
    }

    pub fn take_hotkey_capture(&mut self) -> Option<Result<Option<String>, Message>> {
        let result = self.capture.as_ref()?.take_result()?;
        self.cancel_hotkey_capture();
        Some(result)
    }

    pub fn cancel_hotkey_capture(&mut self) {
        self.capture = None;
        if let Some(binding) = self.suspended_hotkey.take() {
            if self
                .event_window
                .as_ref()
                .is_some_and(|events| binding.register(events.handle))
            {
                self.hotkey = Some(binding);
                self.hotkey_error = None;
            } else {
                self.hotkey_error = Some(Message::new("shortcut_restore_error"));
            }
        }
    }

    pub fn set_tray_locale(&self, locale: Locale) {
        if let Some(tray) = &self.tray {
            tray.set_locale(locale);
        }
    }

    pub fn finish_tray_menu(&self, command: Option<Command>) {
        if let Some(tray) = &self.tray {
            tray.finish_menu(command);
        }
    }

    pub fn set_tray_unlocked(&self, unlocked: bool) {
        if let Some(tray) = &self.tray {
            tray.set_unlocked(unlocked);
        }
    }

    pub fn set_hotkey(&mut self, binding: &str) -> Result<(), Message> {
        let next = Shortcut::parse(binding)?;
        let events = self
            .event_window
            .as_ref()
            .ok_or(Message::new("shortcut_unavailable"))?;
        if self.hotkey == Some(next) {
            return Ok(());
        }
        if !next.register(events.handle) {
            return Err(Message::new("shortcut_register_error"));
        }
        if let Some(previous) = self.hotkey
            && !previous.unregister(events.handle)
        {
            next.unregister(events.handle);
            return Err(Message::new("shortcut_replace_error"));
        }
        self.hotkey = Some(next);
        self.hotkey_error = None;
        Ok(())
    }

    pub fn copy(&mut self, code: &str, valid_for: u64) -> Result<Message, Message> {
        let owner = self
            .event_window
            .as_ref()
            .ok_or(Message::new("clipboard_unavailable"))?;
        let text = Zeroizing::new(code.encode_utf16().chain([0]).collect::<Vec<_>>());
        let mut data = ClipboardBlock::new(&text)?;
        let history = register_format("CanIncludeInClipboardHistory")?;
        let cloud = register_format("CanUploadToCloudClipboard")?;
        let mut history_flag = ClipboardBlock::new(&[0_u32])?;
        let mut cloud_flag = ClipboardBlock::new(&[0_u32])?;
        {
            let _clipboard = ClipboardGuard::open(owner.handle)?;
            // Write exclusion flags first, then the code. No code is published if either flag fails.
            if unsafe { EmptyClipboard() } == 0 {
                return Err(Message::new("clipboard_clear_error"));
            }
            history_flag.publish(history)?;
            cloud_flag.publish(cloud)?;
            data.publish(CF_UNICODETEXT)?;
        }
        // Closing the clipboard can synthesize more formats and advance the
        // sequence. Check ownership again at cleanup in case another app won
        // the race between CloseClipboard and this read.
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let expiry = Duration::from_secs(valid_for.clamp(1, 15));
        self.copied = (sequence != 0).then_some((sequence, Instant::now() + expiry));
        if self.copied.is_some() {
            owner.start_clipboard_timer(expiry);
        } else {
            owner.stop_clipboard_timer();
        }
        Ok(if sequence == 0 {
            Message::new("code_copied_persistent")
        } else {
            Message::new("code_copied")
        })
    }

    pub fn clear_copy(&mut self) {
        let Some((sequence, _)) = self.copied.take() else {
            return;
        };
        let Some(window) = &self.event_window else {
            return;
        };
        match try_clear_copy(window.handle, sequence) {
            Cleanup::Done => window.stop_clipboard_timer(),
            Cleanup::Retry => {
                let retry = Duration::from_millis(250);
                self.copied = Some((sequence, Instant::now() + retry));
                window.start_clipboard_timer(retry);
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Cleanup {
    Done,
    Retry,
}

fn clear_if_current(
    expected: u32,
    owned: bool,
    actual: u32,
    empty: impl FnOnce() -> bool,
) -> Cleanup {
    if !owned || (actual != 0 && actual != expected) {
        return Cleanup::Done;
    }
    if actual == 0 || !empty() {
        return Cleanup::Retry;
    }
    Cleanup::Done
}

fn try_clear_copy(owner: HWND, sequence: u32) -> Cleanup {
    let Ok(_clipboard) = ClipboardGuard::open(owner) else {
        return Cleanup::Retry;
    };
    // Keep the clipboard open across both checks and the attempted clear.
    unsafe {
        clear_if_current(
            sequence,
            GetClipboardOwner() == owner,
            GetClipboardSequenceNumber(),
            || EmptyClipboard() != 0,
        )
    }
}

fn finish_clipboard_cleanup(budget: Duration, mut attempt: impl FnMut() -> Cleanup) {
    // The event loop is stopping. A timer would never fire after DestroyWindow.
    let deadline = Instant::now() + budget;
    while attempt() == Cleanup::Retry {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(25)));
    }
}

pub(super) struct Wake {
    ctx: super::UiContext,
    main_window: AtomicIsize,
    open_requested: AtomicBool,
    session_locked: AtomicBool,
    clipboard_timer_elapsed: AtomicBool,
    hotkey_pressed: AtomicU32,
}

impl Wake {
    pub(super) fn request(&self) {
        let window = self.main_window.load(Ordering::Relaxed) as HWND;
        if !window.is_null() && unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 } {
            repaint_hidden_window(window);
        } else {
            self.ctx.wake();
        }
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        if let Some(window) = &self.event_window {
            unsafe {
                match self.session_watch {
                    SessionWatch::Registered => {
                        WTSUnRegisterSessionNotification(window.handle);
                    }
                    SessionWatch::Pending(_) => {
                        KillTimer(window.handle, SESSION_RETRY_TIMER);
                    }
                    SessionWatch::Detached => {}
                }
            }
        }
        if let (Some(shortcut), Some(window)) = (self.hotkey, &self.event_window) {
            shortcut.unregister(window.handle);
        }
        if let (Some((sequence, _)), Some(window)) = (self.copied.take(), &self.event_window) {
            window.stop_clipboard_timer();
            finish_clipboard_cleanup(Duration::from_millis(250), || {
                try_clear_copy(window.handle, sequence)
            });
        }
    }
}

struct EventWindow {
    handle: HWND,
    wake: Arc<Wake>,
    clipboard_timer_armed: Cell<bool>,
}

impl EventWindow {
    fn new(wake: Arc<Wake>) -> Option<Self> {
        // The class and window are registered on the GUI thread that owns the message loop.
        unsafe {
            let instance = GetModuleHandleW(null());
            let window_class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: EVENT_WINDOW_CLASS,
                ..Default::default()
            };
            if RegisterClassW(&window_class) == 0 {
                return None;
            }
            let window = CreateWindowExW(
                0,
                EVENT_WINDOW_CLASS,
                EVENT_WINDOW_CLASS,
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if window.is_null() {
                return None;
            }
            let owner = Self {
                handle: window,
                wake,
                clipboard_timer_armed: Cell::new(false),
            };
            SetWindowLongPtrW(window, GWLP_USERDATA, Arc::as_ptr(&owner.wake) as isize);
            Some(owner)
        }
    }

    fn start_clipboard_timer(&self, delay: Duration) {
        let delay_ms = delay.as_millis() as u32 + 1;
        if unsafe { SetTimer(self.handle, CLIPBOARD_TIMER, delay_ms, None) } != 0 {
            self.clipboard_timer_armed.set(true);
            return;
        }
        let wake = self.wake.clone();
        let armed = std::thread::Builder::new()
            .name("clipboard-expiry".into())
            .spawn(move || {
                std::thread::sleep(delay);
                wake.clipboard_timer_elapsed.store(true, Ordering::Relaxed);
                wake.request();
            })
            .is_ok();
        self.clipboard_timer_armed.set(armed);
        if !armed {
            self.wake.ctx.get().request_repaint_after_for(
                delay.max(Duration::from_millis(32)),
                egui::ViewportId::ROOT,
            );
        }
    }

    fn stop_clipboard_timer(&self) {
        self.clipboard_timer_armed.set(false);
        unsafe { KillTimer(self.handle, CLIPBOARD_TIMER) };
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
) -> LRESULT {
    let locked = message == WM_WTSSESSION_CHANGE && parameter == WTS_SESSION_LOCK;
    let open_requested = message == OPEN_EXISTING;
    let clipboard_timer_elapsed = message == WM_TIMER && parameter == CLIPBOARD_TIMER;
    let session_retry = message == WM_TIMER && parameter == SESSION_RETRY_TIMER;
    if open_requested || locked || clipboard_timer_elapsed || session_retry || message == WM_HOTKEY
    {
        // The EventWindow keeps this pointer alive until messages are disconnected.
        if let Some(wake) =
            unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Wake).as_ref() }
        {
            if locked {
                wake.session_locked.store(true, Ordering::Relaxed);
            }
            if open_requested {
                wake.open_requested.store(true, Ordering::Relaxed);
            }
            if clipboard_timer_elapsed {
                wake.clipboard_timer_elapsed.store(true, Ordering::Relaxed);
            }
            if message == WM_HOTKEY {
                wake.hotkey_pressed
                    .store(parameter as u32, Ordering::Relaxed);
            }
            wake.request();
        }
        return 0;
    }
    unsafe { DefWindowProcW(window, message, parameter, data) }
}

impl Drop for EventWindow {
    fn drop(&mut self) {
        self.stop_clipboard_timer();
        unsafe {
            SetWindowLongPtrW(self.handle, GWLP_USERDATA, 0);
            DestroyWindow(self.handle);
        }
    }
}

struct ClipboardGuard;

impl ClipboardGuard {
    fn open(owner: HWND) -> Result<Self, Message> {
        if unsafe { OpenClipboard(owner) } == 0 {
            return Err(Message::new("clipboard_busy"));
        }
        Ok(Self)
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

struct ClipboardBlock(HGLOBAL);

impl ClipboardBlock {
    fn new<T: Copy>(values: &[T]) -> Result<Self, Message> {
        unsafe {
            let bytes = std::mem::size_of_val(values);
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if memory.is_null() {
                return Err(Message::new("clipboard_prepare_error"));
            }
            let block = Self(memory);
            let destination = GlobalLock(memory).cast::<T>();
            if destination.is_null() {
                return Err(Message::new("clipboard_prepare_error"));
            }
            debug_assert!(bytes >= size_of::<T>());
            copy_nonoverlapping(values.as_ptr(), destination, values.len());
            GlobalUnlock(memory);
            Ok(block)
        }
    }

    fn publish(&mut self, format: u32) -> Result<(), Message> {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return Err(Message::new("clipboard_write_error"));
        }
        self.0 = null_mut();
        Ok(())
    }
}

impl Drop for ClipboardBlock {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { GlobalFree(self.0) };
        }
    }
}

fn register_format(name: &str) -> Result<u32, Message> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let format = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    if format == 0 {
        Err(Message::new("clipboard_configure_error"))
    } else {
        Ok(format)
    }
}

#[test]
fn clipboard_shutdown_retries_busy_and_failed_clears_but_preserves_new_data() {
    let mut attempts = 0;
    finish_clipboard_cleanup(Duration::from_secs(2), || {
        attempts += 1;
        match attempts {
            1 => Cleanup::Retry,
            2 => clear_if_current(12, true, 12, || false),
            3 => clear_if_current(12, true, 12, || true),
            _ => panic!("retry after success"),
        }
    });
    assert_eq!(attempts, 3);
    for (owned, actual) in [(false, 12), (true, 13)] {
        assert_eq!(
            clear_if_current(12, owned, actual, || panic!("new clipboard")),
            Cleanup::Done
        );
    }
    assert_eq!(
        clear_if_current(12, true, 0, || panic!("unknown sequence")),
        Cleanup::Retry
    );
    let mut attempts = 0;
    finish_clipboard_cleanup(Duration::ZERO, || {
        attempts += 1;
        Cleanup::Retry
    });
    assert_eq!(attempts, 1);
}

#[test]
fn session_watch_retries_after_startup_failure_and_forwards_lock() {
    let ctx = egui::Context::default();
    let mut platform = Platform::detached(&super::UiContext::from(&ctx));
    let now = Instant::now();
    platform.session_watch = SessionWatch::Pending(now);
    platform.session_watch.refresh(now, || false);
    assert!(platform.session_lock_unavailable());
    platform
        .session_watch
        .refresh(now, || panic!("retried too soon"));
    platform
        .session_watch
        .refresh(now + SESSION_RETRY_DELAY, || true);
    assert!(!platform.session_lock_unavailable());
    platform
        .session_watch
        .refresh(now + SESSION_RETRY_DELAY * 2, || panic!("registered twice"));
    platform.wake.session_locked.store(true, Ordering::Relaxed);
    assert!(matches!(platform.poll().as_slice(), [Command::Lock]));
    assert!(platform.poll().is_empty());
}

#[test]
fn invalid_shortcut_does_not_replace_the_previous_binding() {
    let ctx = egui::Context::default();
    let mut platform = Platform::detached(&super::UiContext::from(&ctx));
    let previous = Shortcut::parse("Ctrl+Alt+Y").unwrap();
    platform.hotkey = Some(previous);
    assert_eq!(
        platform.set_hotkey("A"),
        Err(Message::new("shortcut_modifier_required"))
    );
    assert!(platform.hotkey == Some(previous));
}

#[test]
#[ignore = "waits for the user to lock their interactive Windows session"]
fn interactive_session_lock() {
    use crate::app::TockPaste;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };
    let ctx = egui::Context::default();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.tockpaste");
    let mut app = TockPaste::new(
        &ctx,
        Preferences {
            last_file: Some(path.clone()),
            show_tray_icon: false,
            hotkey: String::new(),
            ..Default::default()
        },
    );
    app.dialog = None;
    app.vault = Some(
        tockpaste_core::Vault::create(&path, "temporary local test", dir.path().join("locks"))
            .unwrap(),
    );
    assert!(!app.platform.session_lock_unavailable());
    println!("Waiting for Windows session lock");
    let until = Instant::now() + Duration::from_secs(180);
    while Instant::now() < until {
        let mut msg = MSG::default();
        // SAFETY: this test owns the event window and pumps only its own thread's queue.
        unsafe {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if app
            .platform
            .poll()
            .iter()
            .any(|cmd| matches!(cmd, Command::Lock))
        {
            app.lock();
            assert!(app.vault.is_none() && app.dialog.is_none() && app.quick.is_none());
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    panic!("No Windows lock event within three minutes");
}

#[test]
#[ignore = "requires an interactive Windows shell"]
fn native_tray_visibility_roundtrip() {
    let prefs = Preferences {
        show_tray_icon: false,
        hotkey: String::new(),
        ..Default::default()
    };
    let mut platform = Platform::new(
        &super::UiContext::from(&egui::Context::default()),
        &prefs,
        Locale::from_code("ru"),
    );
    assert!(!platform.tray.as_ref().expect("tray window").is_visible());
    assert!(platform.can_run_in_background());
    platform.set_palette(Palette::Orbit);
    assert!(!platform.tray.as_ref().unwrap().is_visible());
    for visible in [true, false, true, false] {
        assert!(platform.set_tray_visible(visible));
        platform.set_palette(if visible {
            Palette::Layers
        } else {
            Palette::Spark
        });
        assert_eq!(platform.tray.as_ref().unwrap().is_visible(), visible);
        assert!(platform.can_run_in_background());
    }
}
