use super::{Command, Event, Events, Message};
use eframe::egui::{Rect, pos2, vec2};
use std::os::fd::AsFd;
use x11rb::{
    connection::Connection,
    protocol::{
        Event as XEvent,
        randr::ConnectionExt as _,
        xproto::{AtomEnum, ConnectionExt, GrabMode, ModMask, PropMode},
    },
    wrapper::ConnectionExt as _,
};
use xkeysym::key;

// labwc exports the instance (first WM_CLASS string) as the Wayland app ID.
// egui-winit leaves it empty, which shows up as UnknownAppID in Budgie.
fn set_class(conn: &impl Connection, window: u32) -> Option<()> {
    let id = super::APP_ID;
    conn.change_property8(
        PropMode::REPLACE,
        window,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        format!("{id}\0{id}\0").as_bytes(),
    )
    .ok()?
    .check()
    .ok()
}

pub fn identify_main(creation: &eframe::CreationContext<'_>) -> Option<()> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let window = match creation.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok()?,
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => return None,
    };
    let (conn, _) = x11rb::connect(None).ok()?;
    set_class(&conn, window)
}

pub fn composited() -> bool {
    static COMPOSITED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *COMPOSITED.get_or_init(|| {
        if super::wayland_session() {
            return true;
        }
        let Ok((conn, screen)) = x11rb::connect(None) else {
            return true;
        };
        let selection = format!("_NET_WM_CM_S{screen}");
        let owner = || {
            let atom = conn
                .intern_atom(true, selection.as_bytes())
                .ok()?
                .reply()
                .ok()?
                .atom;
            if atom == 0 {
                return Some(0);
            }
            Some(conn.get_selection_owner(atom).ok()?.reply().ok()?.owner)
        };
        owner() != Some(0)
    })
}

// egui-winit only implements with_taskbar(false) on Windows. Set the EWMH
// hints before mapping, while the new X11 child is still a root child.
pub fn skip_taskbar(title: &str) -> Option<()> {
    if super::window_backend() != Ok(super::WindowBackend::X11) {
        return None;
    }
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom);
    let pid = atom(b"_NET_WM_PID")?;
    let name = atom(b"_NET_WM_NAME")?;
    let tree = conn.query_tree(root).ok()?.reply().ok()?;
    let window = tree.children.into_iter().rev().find(|&window| {
        let matches = || {
            let owner = conn
                .get_property(false, window, pid, AtomEnum::CARDINAL, 0, 1)
                .ok()?
                .reply()
                .ok()?;
            if owner.value32()?.next()? != std::process::id() {
                return None;
            }
            let label = conn
                .get_property(false, window, name, AtomEnum::ANY, 0, 256)
                .ok()?
                .reply()
                .ok()?;
            Some(label.value == title.as_bytes() && label.bytes_after == 0)
        };
        matches() == Some(true)
    })?;
    set_class(&conn, window);
    conn.change_property32(
        PropMode::APPEND,
        window,
        atom(b"_NET_WM_STATE")?,
        AtomEnum::ATOM,
        &[
            atom(b"_NET_WM_STATE_SKIP_TASKBAR")?,
            atom(b"_NET_WM_STATE_SKIP_PAGER")?,
        ],
    )
    .ok()?
    .check()
    .ok()
}

pub(super) fn monitor_bounds(window: Rect, pixels_per_point: f32) -> Option<Rect> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let reply = conn.randr_get_monitors(root, true).ok()?.reply().ok()?;
    let monitors = reply.monitors.iter().map(|m| {
        Rect::from_min_size(
            pos2(f32::from(m.x), f32::from(m.y)),
            vec2(f32::from(m.width), f32::from(m.height)),
        )
    });
    let monitor = monitor_for_window(window, pixels_per_point, monitors)?;
    // A bottom panel can be taller than the toast's margin. Respect the
    // current desktop's reserved space without moving to another monitor.
    let property = |name: &[u8], offset, count| {
        let atom = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
        if atom == 0 {
            return None;
        }
        conn.get_property(false, root, atom, AtomEnum::CARDINAL, offset, count)
            .ok()?
            .reply()
            .ok()
    };
    let desktop = property(b"_NET_CURRENT_DESKTOP", 0, 1)
        .and_then(|value| value.value32()?.next())
        .unwrap_or(0);
    let bottom = desktop
        .checked_mul(4)
        .and_then(|offset| property(b"_NET_WORKAREA", offset, 4))
        .and_then(|value| {
            let mut fields = value.value32()?;
            let y = fields.nth(1)? as i32;
            let height = fields.nth(1)?;
            Some((y as f32 + height as f32) / pixels_per_point)
        });
    Some(toast_area(monitor, bottom))
}

fn toast_area(mut monitor: Rect, bottom: Option<f32>) -> Rect {
    if let Some(y) = bottom
        && y > monitor.top() + 80.0
        && y < monitor.bottom()
    {
        monitor.max.y = y;
    }
    monitor
}

fn monitor_for_window(
    window: Rect,
    pixels_per_point: f32,
    monitors: impl Iterator<Item = Rect>,
) -> Option<Rect> {
    // RandR uses desktop pixels, while egui reports the source window in points.
    let overlap = |monitor: &Rect| monitor.intersect(window).area();
    monitors
        .map(|monitor| monitor / pixels_per_point)
        .filter(|monitor| monitor.intersects(window))
        .max_by(|a, b| overlap(a).total_cmp(&overlap(b)))
}

pub(super) fn keysym(name: &str) -> Option<u32> {
    if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(u32::from(name.as_bytes()[0].to_ascii_lowercase()));
    }
    if let Some(number) = name.strip_prefix('F') {
        let n = number.parse::<u32>().ok()?;
        return (1..=35).contains(&n).then(|| key::F1 + n - 1);
    }
    Some(match name {
        "Space" => key::space,
        "Enter" => key::Return,
        "Tab" => key::Tab,
        "Backspace" => key::BackSpace,
        "Delete" => key::Delete,
        "Insert" => key::Insert,
        "Left" => key::Left,
        "Right" => key::Right,
        "Up" => key::Up,
        "Down" => key::Down,
        "Home" => key::Home,
        "End" => key::End,
        "PageUp" => key::Page_Up,
        "PageDown" => key::Page_Down,
        "Comma" => key::comma,
        "Period" => key::period,
        "Minus" => key::minus,
        "Equals" => key::equal,
        "Semicolon" => key::semicolon,
        "Slash" => key::slash,
        "Backslash" => key::backslash,
        "Backtick" => key::grave,
        "Quote" => key::apostrophe,
        "OpenBracket" => key::bracketleft,
        "CloseBracket" => key::bracketright,
        _ => return None,
    })
}

fn parse(binding: &str) -> Option<(ModMask, u32)> {
    let mut parts = binding.split('+');
    let symbol = keysym(parts.next_back()?)?;
    let mut mask = ModMask::default();
    for modifier in parts {
        mask |= match modifier {
            "Ctrl" => ModMask::CONTROL,
            "Alt" => ModMask::M1,
            "Shift" => ModMask::SHIFT,
            "Super" => ModMask::M4,
            _ => return None,
        };
    }
    // Never intercept ordinary typing across the desktop.
    if !(key::F1..=key::F35).contains(&symbol)
        && (mask == ModMask::default() || mask == ModMask::SHIFT)
    {
        return None;
    }
    Some((mask, symbol))
}

// Dropping the sender stops the listener and releases all grabs on its private connection.
pub(super) struct Hotkey {
    stop: async_channel::Sender<()>,
}

impl Hotkey {
    pub fn active(&self) -> bool {
        !self.stop.is_closed()
    }
}

pub(super) fn register(binding: &str, events: Events) -> Result<Hotkey, Message> {
    let (mask, symbol) = parse(binding).ok_or(Message::new("shortcut_parse_error"))?;
    let unavailable = |_| Message::new("shortcut_unavailable");
    let (conn, screen) = x11rb::connect(None).map_err(|_| Message::new("shortcut_unavailable"))?;
    let setup = conn.setup();
    let root = setup.roots[screen].root;
    let first = setup.min_keycode;
    let mapping = conn
        .get_keyboard_mapping(first, setup.max_keycode - first + 1)
        .map_err(unavailable)?
        .reply()
        .map_err(|_| Message::new("shortcut_unavailable"))?;
    let find = |symbol| {
        let mut rows = mapping
            .keysyms
            .chunks(usize::from(mapping.keysyms_per_keycode));
        // A Latin layout may be the second group on a multilingual keyboard.
        rows.clone()
            .position(|row| row.first() == Some(&symbol))
            .or_else(|| rows.position(|row| row.contains(&symbol)))
            .map(|offset| first + offset as u8)
    };
    let code = find(symbol).ok_or(Message::new("shortcut_key_unsupported"))?;
    let mods = conn
        .get_modifier_mapping()
        .map_err(unavailable)?
        .reply()
        .map_err(|_| Message::new("shortcut_unavailable"))?;
    let mut masks = vec![mask, mask | ModMask::LOCK];
    for lock in [key::Num_Lock, key::Scroll_Lock] {
        if let Some(code) = find(lock)
            && let Some(i) = mods.keycodes.iter().position(|k| *k == code)
        {
            let bit = ModMask::from(1u16 << (i / (mods.keycodes.len() / 8)));
            for index in 0..masks.len() {
                let extra = masks[index] | bit;
                if !masks.contains(&extra) {
                    masks.push(extra);
                }
            }
        }
    }
    for mask in masks {
        conn.grab_key(false, root, mask, code, GrabMode::ASYNC, GrabMode::ASYNC)
            .map_err(unavailable)?
            .check()
            .map_err(|_| Message::new("shortcut_register_error"))?;
    }
    let fd = conn
        .stream()
        .as_fd()
        .try_clone_to_owned()
        .and_then(async_io::Async::new_nonblocking)
        .map_err(|_| Message::new("shortcut_unavailable"))?;
    let (stop, closed) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let listen = async {
            loop {
                match conn.poll_for_event() {
                    Ok(Some(XEvent::KeyPress(press))) if press.detail == code => {
                        events.send(Event::Command(Command::Quick))
                    }
                    Ok(Some(_)) => continue,
                    Ok(None) if fd.readable().await.is_ok() => continue,
                    _ => {
                        events.send(Event::Failed(Message::new("shortcut_unavailable")));
                        return;
                    }
                }
            }
        };
        async_io::block_on(futures_lite::future::race(listen, async {
            let _ = closed.recv().await;
        }));
    });
    Ok(Hotkey { stop })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_stays_above_panels_and_ignores_unrelated_work_areas() {
        let monitor = Rect::from_min_size(pos2(0.0, 120.0), vec2(1280.0, 720.0));
        assert_eq!(
            toast_area(monitor, Some(784.0)).center_bottom(),
            pos2(640.0, 784.0)
        );
        for bottom in [None, Some(1080.0), Some(90.0)] {
            assert_eq!(toast_area(monitor, bottom), monitor);
        }
    }

    #[test]
    fn toast_uses_the_monitor_containing_most_of_the_source_window() {
        let monitors = [
            Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0)),
            Rect::from_min_size(pos2(1920.0, 120.0), vec2(1920.0, 1080.0)),
        ];
        let source = Rect::from_min_size(pos2(1200.0, 140.0), vec2(500.0, 360.0));
        let screen = monitor_for_window(source, 1.5, monitors.into_iter()).unwrap();
        assert_eq!(screen.center_bottom(), pos2(1920.0, 800.0));
    }

    #[test]
    fn parses_shortcuts_without_grabbing_normal_typing() {
        assert_eq!(
            parse("Ctrl+Alt+O"),
            Some((ModMask::CONTROL | ModMask::M1, key::o))
        );
        assert_eq!(parse("F12"), Some((ModMask::default(), key::F12)));
        assert_eq!(
            parse("Alt+Shift+7"),
            Some((ModMask::M1 | ModMask::SHIFT, key::_7))
        );
        for invalid in ["", "Ctrl", "Ctrl++O", "A", "Shift+B", "F0", "F36", "Bad+O"] {
            assert_eq!(parse(invalid), None);
        }
    }
}
