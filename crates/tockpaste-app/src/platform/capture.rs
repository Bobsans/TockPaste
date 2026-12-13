use super::Message;
use eframe::egui::{self, Key};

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
                if modifiers.mac_cmd {
                    parts.push("Super");
                }
                parts.push(key.name());
                self.text = parts.join("+");
                if !(modifiers.ctrl
                    || modifiers.alt
                    || modifiers.mac_cmd
                    || key.name().starts_with('F') && key.name().len() > 1)
                {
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

#[cfg(test)]
mod tests {
    use super::*;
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
