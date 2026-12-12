use crate::locale::Message;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, HC_ACTION,
            KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW, PostMessageW, PostThreadMessageW,
            SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_CHAR,
            WM_DEADCHAR, WM_KEYDOWN, WM_KEYUP, WM_PAINT, WM_QUIT, WM_SYSCHAR, WM_SYSDEADCHAR,
            WM_SYSKEYDOWN, WM_SYSKEYUP,
        },
    },
};

const CAPTURE_SUBCLASS: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Shortcut {
    modifiers: HOT_KEY_MODIFIERS,
    key: VIRTUAL_KEY,
}

impl Shortcut {
    pub fn parse(binding: &str) -> Result<Self, Message> {
        let binding: HotKey = binding
            .parse()
            .map_err(|_| Message::new("shortcut_parse_error"))?;
        let key = match binding.key {
            Code::NumpadEnter => Some(VK_RETURN),
            Code::NumpadEqual => Some(VK_E),
            Code::MediaPlay => Some(VK_PLAY),
            Code::MediaPause => Some(VK_PAUSE),
            code => (VK_BACK..=VK_OEM_7).find(|&key| {
                key_name(key)
                    .and_then(|name| name.parse::<HotKey>().ok())
                    .is_some_and(|binding| binding.key == code)
            }),
        }
        .ok_or(Message::new("shortcut_register_error"))?;
        let mut modifiers = 0;
        for (binding_modifier, native_modifier) in [
            (Modifiers::ALT, MOD_ALT),
            (Modifiers::CONTROL, MOD_CONTROL),
            (Modifiers::SHIFT, MOD_SHIFT),
            (Modifiers::SUPER | Modifiers::META, MOD_WIN),
        ] {
            if binding.mods.intersects(binding_modifier) {
                modifiers |= native_modifier;
            }
        }
        Ok(Self { modifiers, key })
    }

    pub fn id(self) -> u32 {
        (self.modifiers << 8) | u32::from(self.key)
    }

    pub fn register(self, window: HWND) -> bool {
        // Only the press is needed. MOD_NOREPEAT handles held keys in the OS.
        unsafe {
            RegisterHotKey(
                window,
                self.id() as i32,
                self.modifiers | MOD_NOREPEAT,
                u32::from(self.key),
            ) != 0
        }
    }

    pub fn unregister(self, window: HWND) -> bool {
        unsafe { UnregisterHotKey(window, self.id() as i32) != 0 }
    }
}

thread_local! {
    static SESSION: RefCell<Option<Arc<Mutex<Recording>>>> = const { RefCell::new(None) };
}

pub struct Capture {
    window: HWND,
    recording: Arc<Mutex<Recording>>,
    _worker: Option<HookWorker>,
}

struct Recording {
    window: isize,
    inherited: Vec<u16>,
    chord: Chord,
}

struct HookWorker {
    thread_id: u32,
    worker: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn start(window: HWND) -> Result<Self, Message> {
        if window.is_null() || unsafe { GetForegroundWindow() } != window {
            return Err(Message::new("shortcut_focus_settings"));
        }
        // Releases for keys that were pressed before recording still belong to the system.
        let inherited = (VK_BACK..=254)
            .filter(|&key| unsafe { GetAsyncKeyState(i32::from(key)) } < 0)
            .collect();
        let recording = Arc::new(Mutex::new(Recording {
            window: window as isize,
            inherited,
            chord: Chord::default(),
        }));
        // The focused window still records keys if Windows drops or bypasses its low-level hook.
        if unsafe {
            SetWindowSubclass(
                window,
                Some(capture_window),
                CAPTURE_SUBCLASS,
                Arc::as_ptr(&recording) as usize,
            )
        } == 0
        {
            return Err(Message::new("shortcut_capture_error"));
        }
        let worker = HookWorker::start(recording.clone());
        Ok(Self {
            window,
            recording,
            _worker: worker,
        })
    }

    pub fn text(&self) -> String {
        self.recording
            .lock()
            .map(|state| state.chord.text())
            .unwrap_or_default()
    }

    pub fn take_result(&self) -> Option<Result<Option<String>, Message>> {
        self.recording.lock().ok()?.chord.take_result()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Ok(mut state) = self.recording.lock() {
            state.chord.complete = true;
        }
        unsafe { RemoveWindowSubclass(self.window, Some(capture_window), CAPTURE_SUBCLASS) };
    }
}

impl HookWorker {
    fn start(recording: Arc<Mutex<Recording>>) -> Option<Self> {
        let (ready, response) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("hotkey-capture".into())
            .spawn(move || hook_thread(recording, ready))
            .ok()?;
        match response.recv() {
            Ok(Some(thread_id)) => Some(Self {
                thread_id,
                worker: Some(worker),
            }),
            _ => {
                let _ = worker.join();
                None
            }
        }
    }
}

impl Drop for HookWorker {
    fn drop(&mut self) {
        if unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) } != 0
            && let Some(worker) = self.worker.take()
        {
            let _ = worker.join();
        }
    }
}

fn hook_thread(recording: Arc<Mutex<Recording>>, ready: mpsc::SyncSender<Option<u32>>) {
    let mut message = MSG::default();
    // The low-level keyboard hook needs a dedicated, responsive message queue.
    unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE) };
    SESSION.with_borrow_mut(|session| *session = Some(recording));
    let hook = unsafe {
        SetWindowsHookExW(
            WH_KEYBOARD_LL,
            Some(keyboard_hook),
            GetModuleHandleW(null()),
            0,
        )
    };
    if hook.is_null() {
        let _ = ready.send(None);
        return;
    }
    if ready.send(Some(unsafe { GetCurrentThreadId() })).is_ok() {
        while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    unsafe { UnhookWindowsHookEx(hook) };
    SESSION.with_borrow_mut(|session| *session = None);
}

fn pressed(message: u32) -> Option<bool> {
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
        WM_KEYUP | WM_SYSKEYUP => Some(false),
        _ => None,
    }
}

fn record_key(recording: &Mutex<Recording>, key: u16, down: bool) -> bool {
    let Ok(mut state) = recording.lock() else {
        return false;
    };
    if state.chord.complete {
        return false;
    }
    let window = state.window as HWND;
    if unsafe { GetForegroundWindow() } != window {
        state.chord.complete = true;
        state.chord.candidate = Some(Candidate::Cancel);
        unsafe { PostMessageW(window, WM_PAINT, 0, 0) };
        return false;
    }
    if let Some(index) = state.inherited.iter().position(|&held| held == key) {
        if !down {
            state.inherited.swap_remove(index);
        }
        return down;
    }
    if state.chord.input(key, down) {
        unsafe { PostMessageW(window, WM_PAINT, 0, 0) };
        true
    } else {
        false
    }
}

unsafe extern "system" fn keyboard_hook(code: i32, message: WPARAM, event: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && event != 0
        && let Some(down) = pressed(message as u32)
    {
        let key = unsafe { (*(event as *const KBDLLHOOKSTRUCT)).vkCode } as u16;
        if SESSION.with_borrow(|state| {
            state
                .as_ref()
                .is_some_and(|state| record_key(state, key, down))
        }) {
            return 1;
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, message, event) }
}

unsafe extern "system" fn capture_window(
    window: HWND,
    message: u32,
    param: WPARAM,
    event: LPARAM,
    _: usize,
    state: usize,
) -> LRESULT {
    // Capture owns the shared state and removes the subclass on the same thread before freeing it.
    if let Some(down) = pressed(message) {
        let key = window_key(param as u16, event);
        let recording = unsafe { &*(state as *const Mutex<Recording>) };
        if record_key(recording, key, down) {
            return 0;
        }
    } else if matches!(message, WM_CHAR | WM_DEADCHAR | WM_SYSCHAR | WM_SYSDEADCHAR) {
        // TranslateMessage can queue these before the key message reaches the subclass.
        return 0;
    }
    unsafe { DefSubclassProc(window, message, param, event) }
}

fn window_key(key: u16, event: LPARAM) -> u16 {
    let extended = event & (1 << 24) != 0;
    match key {
        VK_CONTROL => {
            if extended {
                VK_RCONTROL
            } else {
                VK_LCONTROL
            }
        }
        VK_MENU => {
            if extended {
                VK_RMENU
            } else {
                VK_LMENU
            }
        }
        VK_SHIFT => {
            let scancode = (event >> 16) as u32 & 0xff;
            let mapped = unsafe { MapVirtualKeyW(scancode, MAPVK_VSC_TO_VK_EX) } as u16;
            if matches!(mapped, VK_LSHIFT | VK_RSHIFT) {
                mapped
            } else {
                key
            }
        }
        _ => key,
    }
}

#[derive(Default)]
struct Chord {
    held: Vec<u16>,
    candidate: Option<Candidate>,
    complete: bool,
}

enum Candidate {
    Binding { key: u16, text: String },
    Cancel,
    Invalid(Message),
}

impl Chord {
    fn input(&mut self, key: u16, down: bool) -> bool {
        if self.complete {
            return false;
        }
        if !down {
            let Some(index) = self.held.iter().position(|&held| held == key) else {
                return false;
            };
            self.held.swap_remove(index);
            self.complete = self.held.is_empty();
            return true;
        }
        if self.held.contains(&key) {
            return true;
        }
        self.held.push(key);
        if modifier(key).is_some() {
            if let Some(Candidate::Binding { key, text }) = &mut self.candidate
                && self.held.contains(key)
                && let Some(updated) = binding_text(&self.held, *key)
            {
                *text = updated;
            }
        } else if self.candidate.is_some() {
            self.candidate = Some(Candidate::Invalid(Message::new("shortcut_one_key")));
        } else if key == VK_ESCAPE && !self.held.iter().any(|&held| modifier(held).is_some()) {
            self.candidate = Some(Candidate::Cancel);
        } else if let Some(text) = binding_text(&self.held, key) {
            self.candidate = Some(Candidate::Binding { key, text });
        } else {
            self.candidate = Some(Candidate::Invalid(Message::new("shortcut_key_unsupported")));
        }
        true
    }

    fn text(&self) -> String {
        match &self.candidate {
            Some(Candidate::Binding { text, .. }) => text.clone(),
            _ => modifiers(&self.held).join("+"),
        }
    }

    fn take_result(&mut self) -> Option<Result<Option<String>, Message>> {
        if !self.complete {
            return None;
        }
        Some(match self.candidate.take() {
            Some(Candidate::Binding { text, .. }) => Ok(Some(text)),
            Some(Candidate::Cancel) => Ok(None),
            Some(Candidate::Invalid(error)) => Err(error),
            None => Err(Message::new("shortcut_need_key")),
        })
    }
}

fn modifier(key: u16) -> Option<&'static str> {
    match key {
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL => Some("Ctrl"),
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT => Some("Shift"),
        VK_MENU | VK_LMENU | VK_RMENU => Some("Alt"),
        VK_LWIN | VK_RWIN => Some("Super"),
        _ => None,
    }
}

fn modifiers(held: &[u16]) -> Vec<&'static str> {
    ["Ctrl", "Alt", "Shift", "Super"]
        .into_iter()
        .filter(|name| held.iter().any(|&key| modifier(key) == Some(*name)))
        .collect()
}

fn binding_text(held: &[u16], key: u16) -> Option<String> {
    let name = key_name(key)?;
    let mut text = modifiers(held).join("+");
    if !text.is_empty() {
        text.push('+');
    }
    text.push_str(&name);
    Some(text)
}

fn key_name(key: u16) -> Option<String> {
    Some(
        match key {
            VK_A..=VK_Z | VK_0..=VK_9 => {
                return char::from_u32(u32::from(key)).map(|key| key.to_string());
            }
            VK_F1..=VK_F24 => return Some(format!("F{}", key - VK_F1 + 1)),
            VK_NUMPAD0..=VK_NUMPAD9 => return Some(format!("Numpad{}", key - VK_NUMPAD0)),
            VK_ADD => "NumpadAdd",
            VK_SUBTRACT => "NumpadSubtract",
            VK_MULTIPLY => "NumpadMultiply",
            VK_DIVIDE => "NumpadDivide",
            VK_DECIMAL => "NumpadDecimal",
            VK_RETURN => "Enter",
            VK_ESCAPE => "Esc",
            VK_BACK => "Backspace",
            VK_TAB => "Tab",
            VK_SPACE => "Space",
            VK_HOME => "Home",
            VK_END => "End",
            VK_PRIOR => "PageUp",
            VK_NEXT => "PageDown",
            VK_INSERT => "Insert",
            VK_DELETE => "Delete",
            VK_UP => "Up",
            VK_DOWN => "Down",
            VK_LEFT => "Left",
            VK_RIGHT => "Right",
            VK_SNAPSHOT => "PrintScreen",
            VK_PAUSE => "Pause",
            VK_CAPITAL => "CapsLock",
            VK_NUMLOCK => "NumLock",
            VK_SCROLL => "ScrollLock",
            VK_OEM_1 => ";",
            VK_OEM_2 => "/",
            VK_OEM_3 => "`",
            VK_OEM_4 => "[",
            VK_OEM_5 => "\\",
            VK_OEM_6 => "]",
            VK_OEM_7 => "'",
            VK_OEM_PLUS => "=",
            VK_OEM_MINUS => "-",
            VK_OEM_COMMA => ",",
            VK_OEM_PERIOD => ".",
            VK_VOLUME_DOWN => "VolumeDown",
            VK_VOLUME_UP => "VolumeUp",
            VK_VOLUME_MUTE => "VolumeMute",
            VK_MEDIA_PLAY_PAUSE => "MediaPlayPause",
            VK_MEDIA_STOP => "MediaStop",
            VK_MEDIA_NEXT_TRACK => "MediaTrackNext",
            VK_MEDIA_PREV_TRACK => "MediaTrackPrevious",
            _ => return None,
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_modifiers_and_finishes_after_the_last_key_is_released() {
        let mut chord = Chord::default();
        assert!(chord.input(VK_LCONTROL, true));
        assert!(chord.input(VK_RSHIFT, true));
        assert!(chord.input(VK_F9, true));
        assert!(chord.input(VK_F9, true));
        assert_eq!(chord.text(), "Ctrl+Shift+F9");

        assert!(chord.input(VK_RSHIFT, false));
        assert!(chord.input(VK_LCONTROL, false));
        assert_eq!(chord.take_result(), None);
        assert_eq!(chord.text(), "Ctrl+Shift+F9");
        assert!(chord.input(VK_F9, false));
        assert_eq!(chord.take_result(), Some(Ok(Some("Ctrl+Shift+F9".into()))));
        assert!(!chord.input(VK_F10, true));
    }

    #[test]
    fn supports_key_names_the_registration_parser_accepts() {
        for key in [
            VK_A,
            VK_Z,
            VK_2,
            VK_NUMPAD7,
            VK_F24,
            VK_OEM_PLUS,
            VK_OEM_5,
            VK_VOLUME_UP,
            VK_LEFT,
        ] {
            let binding = binding_text(&[VK_RMENU], key).unwrap();
            assert_eq!(Shortcut::parse(&binding).unwrap().key, key, "{binding}");
        }
    }

    #[test]
    fn escape_cancels_and_two_main_keys_are_rejected() {
        let mut chord = Chord::default();
        chord.input(VK_ESCAPE, true);
        chord.input(VK_ESCAPE, false);
        assert_eq!(chord.take_result(), Some(Ok(None)));

        let mut chord = Chord::default();
        chord.input(VK_A, true);
        chord.input(VK_B, true);
        chord.input(VK_A, false);
        chord.input(VK_B, false);
        assert!(chord.take_result().unwrap().is_err());
    }
}
