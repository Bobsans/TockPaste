use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use crate::views::icons::{ActionIcon, FONT};
use eframe::egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, epaint::text::Fonts};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLOR_MENUTEXT, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject, GetSysColor, HBITMAP,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
                DestroyIcon, DestroyMenu, DestroyWindow, GWLP_USERDATA, GetCursorPos,
                GetWindowLongPtrW, HICON, HMENU, ICON_BIG, ICON_SMALL, MENUITEMINFOW, MF_SEPARATOR,
                MF_STRING, MIIM_BITMAP, PostMessageW, RegisterClassW, RegisterWindowMessageW,
                SM_CXSMICON, SendMessageW, SetForegroundWindow, SetMenuDefaultItem,
                SetMenuItemInfoW, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
                TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU, WM_LBUTTONDBLCLK,
                WM_NULL, WM_RBUTTONUP, WM_SETICON, WNDCLASSW, WS_EX_TOOLWINDOW,
            },
        },
    },
    w,
};

use crate::locale::Locale;
use crate::palette::Palette;

use super::Command;
use super::windows::Wake;

const TRAY_CALLBACK: u32 = WM_APP + 1;
const KEYBOARD_SELECT: u32 = NIN_SELECT + 1;
const MENU_ITEMS: [(usize, &str, Option<Command>); 6] = [
    (1, "tray_open", Some(Command::Open)),
    (3, "lock", Some(Command::Lock)),
    (0, "", None),
    (6, "settings", Some(Command::Settings)),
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
    icon: RefCell<Icon>,
    taskbar_created: u32,
    visible: Cell<bool>,
    version_four: Cell<bool>,
    menu_open: Cell<bool>,
    unlocked: Cell<bool>,
    locale: Cell<Locale>,
}

impl TrayIcon {
    pub fn new(wake: Arc<Wake>, locale: Locale, visible: bool, palette: Palette) -> Option<Self> {
        let state = Box::new(TrayState {
            wake,
            commands: RefCell::default(),
            icon: RefCell::new(Icon::new(palette)?),
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            visible: Cell::new(false),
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
        tray.set_visible(visible).then_some(tray)
    }

    pub fn is_visible(&self) -> bool {
        self.state.visible.get()
    }

    pub fn set_visible(&self, visible: bool) -> bool {
        if self.is_visible() == visible {
            return true;
        }
        let success = if visible {
            self.state.register(self.window)
        } else {
            unsafe { Shell_NotifyIconW(NIM_DELETE, &self.state.icon_data(self.window)) != 0 }
        };
        if success {
            self.state.visible.set(visible);
        }
        success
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

    pub fn set_palette(&self, palette: Palette) {
        let Some(icon) = Icon::new(palette) else {
            return;
        };
        // Keep the new icon even while hidden or while Explorer is restarting.
        let _previous = self.state.icon.replace(icon);
        if self.is_visible() {
            let mut data = self.state.icon_data(self.window);
            data.uFlags = NIF_ICON;
            if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } == 0 {
                self.state.register(self.window);
            }
        }
    }

    pub fn set_unlocked(&self, unlocked: bool) {
        self.state.unlocked.set(unlocked);
    }

    pub fn finish_menu(&self, command: Option<Command>) {
        if let Some(command) = command {
            self.state.dispatch(command);
        } else {
            unsafe { Shell_NotifyIconW(NIM_SETFOCUS, &self.state.icon_data(self.window)) };
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.set_visible(false);
        unsafe {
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
            hIcon: self.icon.borrow().0,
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
            // Preserve the OS menu in high contrast. Normally the GUI thread
            // draws the same themed rows as the in-window menus.
            if !crate::window::high_contrast() {
                self.menu_open.set(false);
                unsafe { SetForegroundWindow(window) };
                self.dispatch(Command::TrayMenu([point.x, point.y]));
                return;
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
    if let Some(state) = state.filter(|state| state.visible.get()) {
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

struct PopupMenu {
    handle: HMENU,
    // Win32 keeps references to these bitmaps until DestroyMenu.
    bitmaps: Vec<HBITMAP>,
}

fn menu_fonts() -> Fonts {
    let mut defs = FontDefinitions::empty();
    defs.font_data
        .insert("Lucide".into(), FontData::from_static(FONT).into());
    defs.families
        .insert(FontFamily::Proportional, vec!["Lucide".into()]);
    Fonts::new(Default::default(), defs)
}

fn menu_icon(fonts: &mut Fonts, icon: ActionIcon, size: i32) -> Option<HBITMAP> {
    if !(1..=256).contains(&size) {
        return None;
    }
    let text = fonts.with_pixels_per_point(1.0).layout_no_wrap(
        icon.glyph().to_string(),
        FontId::proportional(size as f32),
        Color32::WHITE,
    );
    let uv = text.rows.first()?.glyphs.first()?.uv_rect;
    if uv.is_nothing() {
        return None;
    }
    let atlas = fonts.texture_atlas().image();
    let left = (size - i32::from(uv.max[0] - uv.min[0])) / 2;
    let top = (size - i32::from(uv.max[1] - uv.min[1])) / 2;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = null_mut();
    let bitmap =
        unsafe { CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
    if bitmap.is_null() || bits.is_null() {
        return None;
    }
    // A top-down 32-bit DIB has exactly size * size tightly packed BGRA pixels.
    let pixels =
        unsafe { std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (size * size) as usize) };
    pixels.fill([0; 4]);
    let [red, green, blue, _] = unsafe { GetSysColor(COLOR_MENUTEXT) }.to_le_bytes();
    for row in uv.min[1]..uv.max[1] {
        let y = top + i32::from(row - uv.min[1]);
        for col in uv.min[0]..uv.max[0] {
            let x = left + i32::from(col - uv.min[0]);
            if (0..size).contains(&x) && (0..size).contains(&y) {
                let alpha = atlas[(usize::from(col), usize::from(row))].a();
                pixels[(y * size + x) as usize] = [blue, green, red, 255]
                    .map(|channel| ((u16::from(channel) * u16::from(alpha) + 127) / 255) as u8);
            }
        }
    }
    Some(bitmap)
}

impl PopupMenu {
    fn new(unlocked: bool, locale: Locale) -> Option<Self> {
        let handle = unsafe { CreatePopupMenu() };
        if handle.is_null() {
            return None;
        }
        let mut menu = Self {
            handle,
            bitmaps: Vec::new(),
        };
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
        let mut fonts = menu_fonts();
        for (id, label, command) in menu_items(unlocked) {
            let label: Vec<_> = locale.text(label).encode_utf16().chain([0]).collect();
            let flags = if command.is_some() {
                MF_STRING
            } else {
                MF_SEPARATOR
            };
            if unsafe {
                AppendMenuW(
                    menu.handle,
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
            let icon = match command {
                Some(Command::Open) => ActionIcon::Window,
                Some(Command::Lock) => ActionIcon::Lock,
                Some(Command::Settings) => ActionIcon::Settings,
                Some(Command::Exit) => ActionIcon::Exit,
                _ => continue,
            };
            if let Some(bitmap) = menu_icon(&mut fonts, icon, size) {
                menu.bitmaps.push(bitmap);
                let item = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_BITMAP,
                    hbmpItem: bitmap,
                    ..Default::default()
                };
                unsafe { SetMenuItemInfoW(handle, id as u32, 0, &item) };
            }
        }
        unsafe { SetMenuDefaultItem(menu.handle, MENU_ITEMS[0].0 as u32, 0) };
        Some(menu)
    }
}

impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe { DestroyMenu(self.handle) };
        for bitmap in self.bitmaps.drain(..) {
            unsafe { DeleteObject(bitmap) };
        }
    }
}

fn show_menu(window: HWND, position: POINT, unlocked: bool, locale: Locale) -> Option<Command> {
    let menu = PopupMenu::new(unlocked, locale)?;
    let selected = unsafe {
        // The shell expects the menu owner to be foreground and receive a message on dismissal.
        SetForegroundWindow(window);
        let selected = TrackPopupMenuEx(
            menu.handle,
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

#[derive(Default)]
pub(super) struct WindowIcons {
    key: Option<(HWND, Palette, u32)>,
    icons: Option<[Icon; 2]>,
}

impl WindowIcons {
    pub fn update(&mut self, window: HWND, palette: Palette) {
        let dpi = unsafe { GetDpiForWindow(window) };
        let key = (window, palette, dpi);
        if dpi == 0 || self.key == Some(key) {
            return;
        }
        let Some(small) = Icon::small(palette, dpi) else {
            return;
        };
        // The standard Windows taskbar draws a 24 DIP icon.
        let Some(large) = Icon::scaled(palette, (24 * dpi + 48) / 96) else {
            return;
        };
        unsafe {
            SendMessageW(window, WM_SETICON, ICON_SMALL as usize, small.0 as LPARAM);
            SendMessageW(window, WM_SETICON, ICON_BIG as usize, large.0 as LPARAM);
        }
        // WM_SETICON borrows both handles. Release the old pair only after replacement.
        self.icons = Some([small, large]);
        self.key = Some(key);
    }
}

struct Icon(HICON);

impl Icon {
    fn new(palette: Palette) -> Option<Self> {
        Self::small(palette, unsafe { GetDpiForSystem() })
    }

    fn small(palette: Palette, dpi: u32) -> Option<Self> {
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) };
        Self::scaled(palette, size.try_into().ok()?)
    }

    fn scaled(palette: Palette, size: u32) -> Option<Self> {
        if !(1..=256).contains(&size) {
            return None;
        }
        let image = palette.icon_image(size);
        // CreateIcon takes straight BGRA. Passing premultiplied components here
        // would apply alpha twice and darken the rounded corners.
        let bgra: Vec<u8> = image
            .pixels
            .iter()
            .flat_map(|pixel| {
                let [r, g, b, a] = pixel.to_srgba_unmultiplied();
                [b, g, r, a]
            })
            .collect();
        // The monochrome AND mask has word-aligned rows. Alpha is in the BGRA bitmap.
        let mask = vec![0u16; (size.div_ceil(16) * size) as usize];
        let icon = unsafe {
            CreateIcon(
                null_mut(),
                size as i32,
                size as i32,
                1,
                32,
                mask.as_ptr().cast(),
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
    fn every_palette_has_a_loadable_tray_icon() {
        for palette in Palette::ALL {
            assert!(Icon::new(palette).is_some(), "{palette:?}");
        }
    }

    #[test]
    fn windows_composites_icon_edges_like_the_app() {
        use windows_sys::Win32::{
            Graphics::Gdi::{
                CreateBitmap, CreateCompatibleDC, DeleteDC, GetBitmapBits, SelectObject,
            },
            UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx},
        };
        for palette in Palette::ALL {
            for size in [16, 20, 24, 30, 36, 42, 48] {
                let icon = Icon::scaled(palette, size).unwrap();
                let expected = palette.icon_image(size);
                let n = size as i32;
                for background in [36u8, 248] {
                    let mut pixels = vec![[background; 4]; (n * n) as usize];
                    unsafe {
                        let dc = CreateCompatibleDC(null_mut());
                        let bitmap = CreateBitmap(n, n, 1, 32, pixels.as_ptr().cast());
                        let old = SelectObject(dc, bitmap);
                        let drawn = DrawIconEx(dc, 0, 0, icon.0, n, n, 0, null_mut(), DI_NORMAL);
                        SelectObject(dc, old);
                        let bytes = GetBitmapBits(bitmap, n * n * 4, pixels.as_mut_ptr().cast());
                        DeleteObject(bitmap);
                        DeleteDC(dc);
                        assert_ne!(drawn, 0);
                        assert_eq!(bytes, n * n * 4);
                    }
                    for (color, [b, g, r, _]) in expected.pixels.iter().zip(pixels) {
                        let under =
                            (u16::from(background) * u16::from(255 - color.a()) + 127) / 255;
                        for (actual, channel) in [r, g, b].into_iter().zip(color.to_array()) {
                            assert!(
                                actual.abs_diff(channel + under as u8) <= 1,
                                "{palette:?} {n}px"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn menu_glyphs_render_at_multiple_dpi_scales() {
        let mut fonts = menu_fonts();
        for size in [16, 20, 32] {
            for icon in [
                ActionIcon::Window,
                ActionIcon::Lock,
                ActionIcon::Settings,
                ActionIcon::Exit,
            ] {
                let bitmap = menu_icon(&mut fonts, icon, size).expect("rasterized menu icon");
                assert_ne!(unsafe { DeleteObject(bitmap) }, 0);
            }
        }
        let menu = PopupMenu::new(true, Locale::from_code("ru")).unwrap();
        assert_eq!(menu.bitmaps.len(), 4);
    }

    #[test]
    fn lock_is_only_shown_for_an_unlocked_vault() {
        let ids = |unlocked| {
            menu_items(unlocked)
                .map(|(id, _, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(false), [1, 0, 6, 0, 4]);
        assert_eq!(ids(true), [1, 3, 0, 6, 0, 4]);
    }
}
