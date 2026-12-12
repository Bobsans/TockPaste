use super::{Command, Event, Events, Message};
use eframe::egui::{self, Key};
use std::os::fd::AsFd;
use x11rb::{
    connection::Connection,
    protocol::{
        Event as XEvent,
        xproto::{ConnectionExt, GrabMode, ModMask},
    },
};
use xkeysym::key;

fn keysym(name: &str) -> Option<u32> {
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

#[derive(Default)]
pub(super) struct Capture {
    pub text: String,
    key: Option<Key>,
    released: bool,
}

impl Capture {
    pub fn update(&mut self, input: &egui::InputState) -> Option<Result<Option<String>, Message>> {
        for event in &input.events {
            let egui::Event::Key {
                key,
                physical_key,
                pressed,
                repeat: false,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            let key = physical_key.unwrap_or(*key);
            if key == Key::Escape {
                return Some(Ok(None));
            }
            if *pressed {
                if self.key.is_some() {
                    return Some(Err(Message::new("shortcut_one_key")));
                }
                let mut parts = Vec::new();
                if modifiers.ctrl {
                    parts.push("Ctrl");
                }
                if modifiers.alt {
                    parts.push("Alt");
                }
                if modifiers.shift {
                    parts.push("Shift");
                }
                parts.push(key.name());
                self.text = parts.join("+");
                if parse(&self.text).is_none() {
                    return Some(Err(Message::new("shortcut_key_unsupported")));
                }
                self.key = Some(key);
            } else if self.key == Some(key) {
                self.released = true;
            }
        }
        (self.released && input.modifiers.is_none()).then(|| Ok(Some(self.text.clone())))
    }
}

// Dropping the sender stops the listener and releases all grabs on its private connection.
pub(super) struct Hotkey {
    _stop: async_channel::Sender<()>,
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
    Ok(Hotkey { _stop: stop })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn key_event(key: Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        }
    }

    #[test]
    fn capture_waits_for_modifiers_and_rejects_multiple_keys() {
        let mut capture = Capture::default();
        let mut input = egui::InputState::default();
        input.modifiers = egui::Modifiers::CTRL;
        input.events = vec![key_event(Key::Y, true), key_event(Key::Y, false)];
        assert!(capture.update(&input).is_none());
        assert_eq!(capture.text, "Ctrl+Shift+Y");
        input.events.clear();
        input.modifiers = egui::Modifiers::NONE;
        assert_eq!(
            capture.update(&input),
            Some(Ok(Some("Ctrl+Shift+Y".into())))
        );
        input.events = vec![key_event(Key::Escape, true)];
        assert_eq!(Capture::default().update(&input), Some(Ok(None)));
        input.events = vec![key_event(Key::A, true), key_event(Key::B, true)];
        assert_eq!(
            Capture::default().update(&input),
            Some(Err(Message::new("shortcut_one_key")))
        );
    }
}
