use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETFOCUS,
                NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
                DestroyIcon, DestroyMenu, DestroyWindow, GWLP_USERDATA, GetCursorPos,
                GetWindowLongPtrW, HICON, HMENU, MF_SEPARATOR, MF_STRING, PostMessageW,
                RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem,
                SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
                TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_NULL, WM_RBUTTONUP,
                WNDCLASSW, WS_EX_TOOLWINDOW,
            },
        },
    },
    w,
};

use crate::locale::Locale;

use super::Command;
use super::windows::Wake;

const TRAY_CALLBACK: u32 = WM_APP + 1;
const KEYBOARD_SELECT: u32 = NIN_SELECT + 1;
const MENU_ITEMS: [(usize, &str, Option<Command>); 6] = [
    (1, "open", Some(Command::Open)),
    (3, "lock", Some(Command::Lock)),
    (0, "", None),
    (5, "about", Some(Command::About)),
    (0, "", None),
    (4, "exit", Some(Command::Exit)),
];

fn menu_items(unlocked: bool) -> impl Iterator<Item = (usize, &'static str, Option<Command>)> {
    MENU_ITEMS
        .into_iter()
        .filter(move |(_, _, command)| unlocked || !matches!(command, Some(Command::Lock)))
}

pub struct TrayIcon {
    window: HWND,
    state: Box<TrayState>,
}

struct TrayState {
    wake: Arc<Wake>,
    commands: RefCell<Vec<Command>>,
    icon: Icon,
    taskbar_created: u32,
    version_four: Cell<bool>,
    menu_open: Cell<bool>,
    unlocked: Cell<bool>,
    locale: Cell<Locale>,
}

impl TrayIcon {
    pub fn new(wake: Arc<Wake>, locale: Locale) -> Option<Self> {
        let state = Box::new(TrayState {
            wake,
            commands: RefCell::default(),
            icon: Icon::new()?,
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            version_four: Cell::new(false),
            menu_open: Cell::new(false),
            unlocked: Cell::new(false),
            locale: Cell::new(locale),
        });
        let class = w!("TockPasteTray");
        let window = unsafe {
            let instance = GetModuleHandleW(null());
            let window_class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&window_class) == 0 {
                return None;
            }
            // The shell broadcasts TaskbarCreated to top-level windows, including hidden ones.
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                class,
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if window.is_null() {
            return None;
        }
        let tray = Self { window, state };
        unsafe {
            SetWindowLongPtrW(
                window,
                GWLP_USERDATA,
                (&*tray.state as *const TrayState) as isize,
            );
        }
        tray.state.register(window).then_some(tray)
    }

    pub fn take_commands(&self) -> Vec<Command> {
        if self.state.menu_open.get() {
            return Vec::new();
        }
        std::mem::take(&mut *self.state.commands.borrow_mut())
    }

    pub fn set_locale(&self, locale: Locale) {
        self.state.locale.set(locale);
    }

    pub fn set_unlocked(&self, unlocked: bool) {
        self.state.unlocked.set(unlocked);
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.state.icon_data(self.window));
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            DestroyWindow(self.window);
        }
    }
}

impl TrayState {
    fn icon_data(&self, window: HWND) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_SHOWTIP | NIF_TIP,
            uCallbackMessage: TRAY_CALLBACK,
            hIcon: self.icon.0,
            ..Default::default()
        };
        for (destination, source) in data.szTip.iter_mut().zip("TockPaste".encode_utf16()) {
            *destination = source;
        }
        data
    }

    fn register(&self, window: HWND) -> bool {
        let mut data = self.icon_data(window);
        if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
            return false;
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        self.version_four
            .set(unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) } != 0);
        true
    }

    fn dispatch(&self, command: Command) {
        self.commands.borrow_mut().push(command);
        self.wake.request();
    }

    fn notification(&self, window: HWND, packed_position: WPARAM, packed_event: LPARAM) {
        let event = packed_event as u32 & 0xffff;
        if event == WM_CONTEXTMENU || (!self.version_four.get() && event == WM_RBUTTONUP) {
            if self.menu_open.replace(true) {
                return;
            }
            let mut point = POINT {
                x: packed_position as i16 as i32,
                y: (packed_position >> 16) as i16 as i32,
            };
            if !self.version_four.get() || (point.x == -1 && point.y == -1) {
                unsafe { GetCursorPos(&mut point) };
            }
            let command = show_menu(window, point, self.unlocked.get(), self.locale.get());
            self.menu_open.set(false);
            if let Some(command) = command {
                self.dispatch(command);
            } else {
                unsafe { Shell_NotifyIconW(NIM_SETFOCUS, &self.icon_data(window)) };
            }
        } else if event == WM_LBUTTONDBLCLK || event == KEYBOARD_SELECT {
            self.dispatch(Command::Open);
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
) -> LRESULT {
    // The box is installed once and cleared before the window is destroyed.
    let state = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const TrayState).as_ref() };
    if let Some(state) = state {
        if message == TRAY_CALLBACK {
            state.notification(window, parameter, data);
            return 0;
        }
        if message != 0 && message == state.taskbar_created {
            state.register(window);
            return 0;
        }
    }
    unsafe { DefWindowProcW(window, message, parameter, data) }
}

struct PopupMenu(HMENU);

impl PopupMenu {
    fn new(unlocked: bool, locale: Locale) -> Option<Self> {
        let handle = unsafe { CreatePopupMenu() };
        if handle.is_null() {
            return None;
        }
        let menu = Self(handle);
        for (id, label, command) in menu_items(unlocked) {
            let label: Vec<_> = locale.text(label).encode_utf16().chain([0]).collect();
            let flags = if command.is_some() {
                MF_STRING
            } else {
                MF_SEPARATOR
            };
            if unsafe {
                AppendMenuW(
                    menu.0,
                    flags,
                    id,
                    if command.is_some() {
                        label.as_ptr()
                    } else {
                        null()
                    },
                )
            } == 0
            {
                return None;
            }
        }
        unsafe { SetMenuDefaultItem(menu.0, MENU_ITEMS[0].0 as u32, 0) };
        Some(menu)
    }
}

impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe { DestroyMenu(self.0) };
    }
}

fn show_menu(window: HWND, position: POINT, unlocked: bool, locale: Locale) -> Option<Command> {
    let menu = PopupMenu::new(unlocked, locale)?;
    let selected = unsafe {
        // The shell expects the menu owner to be foreground and receive a message on dismissal.
        SetForegroundWindow(window);
        let selected = TrackPopupMenuEx(
            menu.0,
            TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            position.x,
            position.y,
            window,
            null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        selected as usize
    };
    menu_items(unlocked)
        .find(|(id, _, _)| *id == selected)
        .and_then(|(_, _, command)| command)
}

struct Icon(HICON);

impl Icon {
    fn new() -> Option<Self> {
        let image = crate::app_icon();
        let width = image.width as usize;
        let mask_stride = width.div_ceil(16) * 2;
        let mut mask = vec![0_u8; mask_stride * image.height as usize];
        let mut bgra = Vec::with_capacity(image.rgba.len());
        for (index, rgba) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
            bgra.extend_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
            if rgba[3] == 0 {
                let (x, y) = (index % width, index / width);
                mask[y * mask_stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
        let icon = unsafe {
            CreateIcon(
                null_mut(),
                image.width as i32,
                image.height as i32,
                1,
                32,
                mask.as_ptr(),
                bgra.as_ptr(),
            )
        };
        (!icon.is_null()).then_some(Self(icon))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_is_only_shown_for_an_unlocked_vault() {
        let ids = |unlocked| {
            menu_items(unlocked)
                .map(|(id, _, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(false), [1, 0, 5, 0, 4]);
        assert_eq!(ids(true), [1, 3, 0, 5, 0, 4]);
    }
}
