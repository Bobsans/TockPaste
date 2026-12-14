use super::{ActionIcon, Item, Locale, TockPaste, menu, window};
use crate::platform::Command;
use eframe::egui::{self, Frame, Key};
use std::time::{Duration, Instant};

const TITLE: &str = "TockPaste · Tray";
const WIDTH: f32 = 204.0;

pub(crate) fn id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("tockpaste-tray")
}

pub(crate) struct TrayMenu {
    frame: window::NativeFrame,
    focused: bool,
    shown_at: Option<Instant>,
    selected: Option<usize>,
}

impl TrayMenu {
    pub fn new(point: [i32; 2]) -> Self {
        Self {
            frame: window::NativeFrame::at_tray(point),
            focused: false,
            shown_at: None,
            selected: None,
        }
    }
}

fn items(locale: Locale, unlocked: bool) -> Vec<Item<'static, Command>> {
    let mut list = vec![Item::new(
        Command::Open,
        ActionIcon::Window,
        locale.text("tray_open"),
    )];
    if unlocked {
        list.push(Item::new(
            Command::Lock,
            ActionIcon::Lock,
            locale.text("lock"),
        ));
    }
    list.push(
        Item::new(
            Command::Settings,
            ActionIcon::Settings,
            locale.text("settings"),
        )
        .group(),
    );
    list.push(Item::new(
        Command::About,
        ActionIcon::Info,
        locale.text("about"),
    ));
    list.push(Item::new(
        Command::Exit,
        ActionIcon::Exit,
        locale.text("exit"),
    ));
    list
}

impl TockPaste {
    pub fn tray_viewport(&self, ctx: &egui::Context) -> Option<(egui::ViewportBuilder, bool)> {
        let state = self.tray_menu.as_ref()?;
        let size = menu::size(ctx, &items(self.locale(), self.vault.is_some()), WIDTH)
            + egui::Vec2::splat(2.0 * f32::from(menu::PAD));
        let builder = window::viewport(TITLE, self.preferences.palette)
            .with_inner_size(size)
            .with_visible(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false);
        Some((builder, state.frame.is_shown()))
    }

    pub fn paint_tray(&mut self, root_ui: &mut egui::Ui, _: egui::ViewportClass) -> bool {
        let ctx = &root_ui.ctx().clone();
        let list = items(self.locale(), self.vault.is_some());
        let Some(state) = self.tray_menu.as_mut() else {
            return false;
        };
        state.frame.child(ctx, TITLE, None);
        let mut choice = None;
        let mut close = ctx.input(|i| i.viewport().close_requested() || i.key_pressed(Key::Escape));
        if state.frame.is_shown() {
            let since = state.shown_at.get_or_insert_with(Instant::now);
            let focused = ctx.input(|i| i.viewport().focused.unwrap_or(i.focused));
            if focused {
                state.focused = true;
            } else if state.focused || since.elapsed() >= Duration::from_millis(650) {
                close = true;
            } else {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
        ctx.input_mut(|input| {
            if input.pointer.delta() != egui::Vec2::ZERO {
                state.selected = None;
            }
            let last = list.len() - 1;
            if input.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                state.selected = Some(state.selected.map_or(0, |i| (i + 1) % list.len()));
            }
            if input.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                state.selected = Some(state.selected.map_or(last, |i| (i + last) % list.len()));
            }
            if let Some(selected) = state.selected
                && input.consume_key(egui::Modifiers::NONE, Key::Enter)
            {
                choice = list.get(selected).map(|item| item.value);
            }
        });
        let paper = ctx.global_style().visuals.window_fill;
        egui::CentralPanel::default()
            .frame(Frame::new().fill(paper).inner_margin(menu::PAD))
            .show_inside(root_ui, |ui| {
                let width = ui.available_width();
                if let Some(clicked) = menu::rows(ui, &list, width, state.selected) {
                    choice = Some(clicked);
                }
            });
        if close || choice.is_some() {
            self.tray_menu = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.platform
                .finish_tray_menu(if close { None } else { choice });
            self.platform.repaint_main(ctx);
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_shows_lock_only_for_an_open_vault() {
        for unlocked in [true, false] {
            let list = items(Locale::from_code("ru"), unlocked);
            assert_eq!(
                list.iter().any(|i| matches!(i.value, Command::Lock)),
                unlocked
            );
            assert!(matches!(list[0].value, Command::Open));
            assert!(list.iter().any(|i| matches!(i.value, Command::Settings)));
            assert!(matches!(list.last().unwrap().value, Command::Exit));
        }
    }
}
