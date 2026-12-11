use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{copy_nonoverlapping, null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::{
    Win32::{
        Foundation::{
            GlobalFree, HGLOBAL, HWND, LPARAM, LRESULT, WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0,
            WPARAM,
        },
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
                RegisterClipboardFormatW, SetClipboardData,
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
            SetWindowLongPtrW, WM_APP, WM_PAINT, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW,
        },
    },
    core::PCWSTR,
    w,
};
use zeroize::Zeroizing;

use crate::locale::{Locale, Message};

use super::Command;
use super::windows_hotkey::Capture;
use super::windows_tray::TrayIcon;

const CF_UNICODETEXT: u32 = 13;
const WTS_SESSION_LOCK: WPARAM = 7;
const CLIPBOARD_TIMER: usize = 1;
const REPAINT_TIMER: usize = 2;
const EVENT_WINDOW_CLASS: PCWSTR = w!("TockPasteEvents");
const OPEN_EXISTING: u32 = WM_APP + 2;
static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);

pub struct SingleInstance(OwnedHandle);

impl SingleInstance {
    pub fn acquire() -> io::Result<Option<Self>> {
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
            if Self::request_open() || Instant::now() >= deadline {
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
    manager: Option<GlobalHotKeyManager>,
    hotkey_events: mpsc::Receiver<u32>,
    hotkey: Option<HotKey>,
    suspended_hotkey: Option<HotKey>,
    hotkey_error: Option<Message>,
    capture: Option<Capture>,
    tray: Option<TrayIcon>,
    clipboard_window: Option<EventWindow>,
    copied: Option<(u32, Instant)>,
    wake: Arc<Wake>,
}

impl Platform {
    pub fn new(ctx: &egui::Context, binding: &str, locale: Locale) -> Self {
        let wake = Arc::new(Wake {
            ctx: ctx.clone(),
            main_window: AtomicIsize::new(0),
            open_requested: AtomicBool::new(false),
        });
        let (send_hotkey, hotkey_events) = mpsc::channel();
        let wake_on_hotkey = Arc::downgrade(&wake);
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed
                && let Some(wake) = wake_on_hotkey.upgrade()
                && send_hotkey.send(event.id).is_ok()
            {
                wake.request();
            }
        }));
        let mut platform = Self {
            manager: GlobalHotKeyManager::new().ok(),
            hotkey_events,
            hotkey: None,
            suspended_hotkey: None,
            hotkey_error: None,
            capture: None,
            tray: TrayIcon::new(wake.clone(), locale),
            clipboard_window: EventWindow::new(wake.clone()),
            copied: None,
            wake,
        };
        if let Err(error) = platform.set_hotkey(binding) {
            platform.hotkey_error = Some(error);
        }
        platform
    }

    pub fn poll(&mut self) -> Vec<Command> {
        if self
            .copied
            .is_some_and(|(_, expiry)| Instant::now() >= expiry)
        {
            self.clear_copy();
        }
        let mut commands = Vec::new();
        if SESSION_LOCKED.swap(false, Ordering::Relaxed) {
            commands.push(Command::Lock);
        }
        if self.wake.open_requested.swap(false, Ordering::Relaxed) {
            commands.push(Command::Open);
        }
        for id in self.hotkey_events.try_iter() {
            if self.capture.is_none() && self.hotkey.is_some_and(|key| key.id() == id) {
                commands.push(Command::Quick);
            }
        }
        if let Some(tray) = &self.tray {
            commands.extend(tray.take_commands());
        }
        commands
    }

    pub fn has_tray(&self) -> bool {
        self.tray.is_some()
    }

    pub fn bind_main_window(&self, frame: &eframe::Frame) {
        if let Ok(handle) = frame.window_handle()
            && let RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            self.wake
                .main_window
                .store(handle.hwnd.get(), Ordering::Relaxed);
        }
    }

    pub fn main_is_focused(&self, _: &egui::Context) -> bool {
        let window = self.wake.main_window.load(Ordering::Relaxed) as HWND;
        !window.is_null() && unsafe { GetForegroundWindow() == window }
    }

    pub fn repaint_main(&self, _: &egui::Context) {
        self.wake.request();
    }

    pub fn repaint_main_after(&self, delay: Duration) {
        if let Some(window) = &self.clipboard_window {
            // Delayed egui repaints may not reach the hidden main viewport.
            unsafe { SetTimer(window.handle, REPAINT_TIMER, delay.as_millis() as u32, None) };
        }
    }

    pub fn hotkey_error(&self) -> Option<&Message> {
        self.hotkey_error.as_ref()
    }

    pub fn start_hotkey_capture(&mut self) -> Result<(), Message> {
        self.cancel_hotkey_capture();
        let manager = self
            .manager
            .as_ref()
            .ok_or(Message::new("shortcut_unavailable"))?;
        let window = self.wake.main_window.load(Ordering::Relaxed) as HWND;
        let capture = Capture::start(window)?;
        if let Some(binding) = self.hotkey {
            manager
                .unregister(binding)
                .map_err(|_| Message::new("shortcut_suspend_error"))?;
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
                .manager
                .as_ref()
                .is_some_and(|manager| manager.register(binding).is_ok())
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

    pub fn set_tray_unlocked(&self, unlocked: bool) {
        if let Some(tray) = &self.tray {
            tray.set_unlocked(unlocked);
        }
    }

    pub fn set_hotkey(&mut self, binding: &str) -> Result<(), Message> {
        let next: HotKey = binding
            .parse()
            .map_err(|_| Message::new("shortcut_parse_error"))?;
        let manager = self
            .manager
            .as_ref()
            .ok_or(Message::new("shortcut_unavailable"))?;
        if self.hotkey == Some(next) {
            return Ok(());
        }
        manager
            .register(next)
            .map_err(|_| Message::new("shortcut_register_error"))?;
        if let Some(previous) = self.hotkey
            && manager.unregister(previous).is_err()
        {
            let _ = manager.unregister(next);
            return Err(Message::new("shortcut_replace_error"));
        }
        self.hotkey = Some(next);
        self.hotkey_error = None;
        Ok(())
    }

    pub fn copy(&mut self, code: &str, valid_for: u64) -> Result<Message, Message> {
        let owner = self
            .clipboard_window
            .as_ref()
            .ok_or(Message::new("clipboard_unavailable"))?;
        let text = Zeroizing::new(code.encode_utf16().chain([0]).collect::<Vec<_>>());
        let mut data = ClipboardBlock::new(&text)?;
        let history = register_format("CanIncludeInClipboardHistory")?;
        let cloud = register_format("CanUploadToCloudClipboard")?;
        let mut history_flag = ClipboardBlock::new(&[0_u32])?;
        let mut cloud_flag = ClipboardBlock::new(&[0_u32])?;
        let sequence = {
            let _clipboard = ClipboardGuard::open(owner.handle)?;
            // Write exclusion flags first, then the code. No code is published if either flag fails.
            if unsafe { EmptyClipboard() } == 0 {
                return Err(Message::new("clipboard_clear_error"));
            }
            history_flag.publish(history)?;
            cloud_flag.publish(cloud)?;
            data.publish(CF_UNICODETEXT)?;
            unsafe { GetClipboardSequenceNumber() }
        };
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
        let Some(window) = &self.clipboard_window else {
            return;
        };
        let Ok(_clipboard) = ClipboardGuard::open(window.handle) else {
            let retry = Duration::from_millis(250);
            self.copied = Some((sequence, Instant::now() + retry));
            window.start_clipboard_timer(retry);
            return;
        };
        window.stop_clipboard_timer();
        // Check the sequence with the clipboard open so a newer copy cannot be erased.
        if unsafe { GetClipboardSequenceNumber() } == sequence {
            unsafe { EmptyClipboard() };
        }
    }
}

pub(super) struct Wake {
    ctx: egui::Context,
    main_window: AtomicIsize,
    open_requested: AtomicBool,
}

impl Wake {
    pub(super) fn request(&self) {
        let window = self.main_window.load(Ordering::Relaxed) as HWND;
        // A hidden viewport may not receive a normal winit redraw request.
        if !window.is_null() && unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 } {
            unsafe { PostMessageW(window, WM_PAINT, 0, 0) };
        }
        self.ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        self.clear_copy();
    }
}

struct EventWindow {
    handle: HWND,
    wake: Arc<Wake>,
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
            };
            SetWindowLongPtrW(window, GWLP_USERDATA, Arc::as_ptr(&owner.wake) as isize);
            WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
            Some(owner)
        }
    }

    fn start_clipboard_timer(&self, delay: Duration) {
        unsafe { SetTimer(self.handle, CLIPBOARD_TIMER, delay.as_millis() as u32, None) };
    }

    fn stop_clipboard_timer(&self) {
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
    if locked {
        SESSION_LOCKED.store(true, Ordering::Relaxed);
    }
    let repaint_due = message == WM_TIMER && parameter == REPAINT_TIMER;
    if repaint_due {
        unsafe { KillTimer(window, REPAINT_TIMER) };
    }
    let open_requested = message == OPEN_EXISTING;
    if open_requested
        || locked
        || repaint_due
        || (message == WM_TIMER && parameter == CLIPBOARD_TIMER)
    {
        // The EventWindow keeps this pointer alive until messages are disconnected.
        if let Some(wake) =
            unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Wake).as_ref() }
        {
            if open_requested {
                wake.open_requested.store(true, Ordering::Relaxed);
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
            WTSUnRegisterSessionNotification(self.handle);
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
