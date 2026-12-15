use super::{ActionIcon, semibold, window};
use eframe::egui::{
    self, Align, Button, Color32, FontId, Frame, Layout, RectAlign, Response, RichText, Sense, Ui,
    vec2,
};

pub(super) const ROW: f32 = 36.0;
pub(super) const GROUP: f32 = 11.0;
pub(super) const PAD: i8 = 6;

#[derive(Clone, Copy)]
pub(super) struct Item<'a, T> {
    pub value: T,
    label: &'a str,
    icon: Option<ActionIcon>,
    group: bool,
    destructive: bool,
    checked: bool,
}

impl<'a, T> Item<'a, T> {
    pub fn new(value: T, icon: ActionIcon, label: &'a str) -> Self {
        Self {
            value,
            label,
            icon: Some(icon),
            group: false,
            destructive: false,
            checked: false,
        }
    }

    pub fn option(value: T, label: &'a str, checked: bool) -> Self {
        Self {
            value,
            label,
            icon: None,
            group: false,
            destructive: false,
            checked,
        }
    }

    pub fn group(mut self) -> Self {
        self.group = true;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
}

pub(super) fn size<T>(ctx: &egui::Context, items: &[Item<'_, T>], min_width: f32) -> egui::Vec2 {
    let width = ctx.fonts_mut(|fonts| {
        items
            .iter()
            .map(|item| {
                let text = fonts.layout_no_wrap(
                    item.label.to_owned(),
                    FontId::proportional(14.0),
                    Color32::PLACEHOLDER,
                );
                text.size().x + 54.0
            })
            .fold(min_width, f32::max)
            .ceil()
    });
    let height =
        items.len() as f32 * ROW + items.iter().filter(|item| item.group).count() as f32 * GROUP;
    vec2(width, height)
}

pub(super) fn rows<T: Copy>(
    ui: &mut Ui,
    items: &[Item<'_, T>],
    width: f32,
    keyboard: Option<usize>,
) -> Option<T> {
    ui.set_width(width);
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut selected = None;
    for (index, item) in items.iter().enumerate() {
        if item.group {
            let (gap, _) = ui.allocate_exact_size(vec2(width, GROUP), Sense::hover());
            ui.painter().hline(
                gap.shrink(5.0).x_range(),
                gap.center().y,
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
        }
        let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
        response.widget_info(|| {
            if item.icon.is_none() {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    ui.is_enabled(),
                    item.checked,
                    item.label,
                )
            } else {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), item.label)
            }
        });
        let active = keyboard.map_or_else(
            || response.hovered() || response.has_focus(),
            |i| i == index,
        );
        let visuals = ui.visuals();
        let ink = if item.destructive {
            visuals.error_fg_color
        } else if item.checked {
            visuals.selection.stroke.color
        } else {
            visuals.text_color()
        };
        if active {
            let fill = if item.destructive {
                ink.gamma_multiply(0.10)
            } else {
                visuals.extreme_bg_color
            };
            ui.painter().rect_filled(rect, 9, fill);
        }
        if let Some(icon) = item.icon {
            icon.paint(
                ui.painter(),
                egui::pos2(rect.left() + 20.0, rect.center().y),
                16.0,
                ink,
            );
        } else if item.checked {
            ActionIcon::Check.paint(
                ui.painter(),
                egui::pos2(rect.right() - 20.0, rect.center().y),
                16.0,
                ink,
            );
        }
        let left = rect.left() + if item.icon.is_some() { 40.0 } else { 12.0 };
        let available =
            (rect.right() - left - if item.icon.is_some() { 12.0 } else { 36.0 }).max(0.0);
        paint_label(ui, &response, item.label, ink, left, available);
        if response.clicked() {
            selected = Some(item.value);
        }
    }
    selected
}

fn paint_label(ui: &Ui, response: &Response, label: &str, ink: Color32, left: f32, available: f32) {
    let mut job =
        egui::text::LayoutJob::simple_singleline(label.to_owned(), FontId::proportional(14.0), ink);
    job.wrap.max_width = available;
    job.wrap.max_rows = 1;
    let text = ui.painter().layout_job(job);
    if text.elided {
        response.clone().on_hover_text(label);
    }
    ui.painter().galley(
        egui::pos2(left, response.rect.center().y - text.size().y / 2.0),
        text,
        ink,
    );
}

pub(super) fn popup<T: Copy>(
    ui: &Ui,
    trigger: &Response,
    items: &[Item<'_, T>],
    align: RectAlign,
    min_width: f32,
) -> Option<T> {
    let frame = Frame::popup(ui.style())
        .fill(ui.visuals().window_fill)
        .inner_margin(PAD)
        .corner_radius(window::PANEL_RADIUS)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .shadow(egui::epaint::Shadow {
            offset: [0, 7],
            blur: 22,
            spread: 0,
            color: Color32::from_black_alpha(42),
        });
    let mut choice = None;
    egui::Popup::menu(trigger)
        .gap(5.0)
        .align(align)
        .frame(frame)
        .layout(Layout::top_down(Align::Min))
        .show(|ui| {
            let width = size(ui.ctx(), items, min_width)
                .x
                .min(ui.ctx().content_rect().width() - 28.0);
            ui.set_width(width);
            egui::ScrollArea::vertical()
                .max_height((ui.ctx().content_rect().height() - 48.0).min(322.0))
                .auto_shrink([true, true])
                .show(ui, |ui| {
                    choice = rows(ui, items, ui.available_width(), None);
                    if choice.is_some() {
                        ui.close();
                    }
                });
        });
    choice
}

pub(super) fn dropdown<T: Copy>(
    ui: &mut Ui,
    label: &str,
    items: &[Item<'_, T>],
    width: f32,
) -> Option<T> {
    let response = ui.add_sized(
        [width, 36.0],
        Button::new(egui::Atoms::default())
            .fill(ui.visuals().extreme_bg_color)
            .corner_radius(9),
    );
    let ink = ui.visuals().text_color();
    let left = response.rect.left() + 12.0;
    let arrow = response.rect.right_center() - vec2(17.0, 0.0);
    paint_label(
        ui,
        &response,
        label,
        ink,
        left,
        (arrow.x - 14.0 - left).max(0.0),
    );
    ActionIcon::ChevronDown.paint(ui.painter(), arrow, 16.0, ink);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, ui.is_enabled(), label)
    });
    popup(
        ui,
        &response,
        items,
        RectAlign::BOTTOM_END,
        width.max(156.0),
    )
}

pub(super) fn segments<T: Copy + PartialEq>(
    ui: &mut Ui,
    selected: T,
    options: &[(T, &str, Option<ActionIcon>)],
) -> T {
    let mut choice = selected;
    let paper = ui.visuals().window_fill;
    let accent = ui.visuals().selection.stroke.color;
    Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .corner_radius(11)
        .inner_margin(3)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.spacing_mut().button_padding = vec2(12.0, 6.0);
            ui.spacing_mut().interact_size.y = 30.0;
            let full = options.iter().any(|o| o.2.is_some());
            let width = ((ui.available_width() + 2.0) / options.len() as f32 - 2.0).floor();
            ui.horizontal(|ui| {
                for &(value, label, icon) in options {
                    let active = selected == value;
                    let ink = if active {
                        accent
                    } else {
                        ui.visuals().text_color()
                    };
                    let text = RichText::new(label).font(semibold(13.5)).color(ink);
                    let button = if let Some(icon) = icon {
                        Button::new((icon.text().color(ink), text))
                    } else {
                        Button::new(text)
                    };
                    let button = if active {
                        button.fill(paper)
                    } else {
                        button.frame_when_inactive(false)
                    };
                    let button = button.stroke(egui::Stroke::NONE).corner_radius(8);
                    let response = if full {
                        ui.add_sized([width, 32.0], button.truncate())
                            .on_hover_text(label)
                    } else {
                        ui.add(button)
                    };
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            ui.is_enabled(),
                            active,
                            label,
                        )
                    });
                    if response.clicked() {
                        choice = value;
                    }
                }
            });
        });
    choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

    fn click(pos: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn dropdown_chevron_stays_at_the_right_edge_as_labels_change() {
        let ctx = egui::Context::default();
        crate::views::configure_style(&ctx);
        let chevron = ActionIcon::ChevronDown.glyph().to_string();
        for width in [116.0, 176.0, 228.0] {
            for layout in [
                Layout::left_to_right(Align::Center),
                Layout::right_to_left(Align::Center),
            ] {
                for label in [
                    "Авто",
                    "SHA-256",
                    "Very long camera name that must be truncated",
                ] {
                    let output = ctx.run_ui(RawInput::default(), |root| {
                        egui::CentralPanel::default().show_inside(root, |ui| {
                            ui.with_layout(layout, |ui| {
                                dropdown(ui, label, &[Item::option(0, label, true)], width);
                            });
                        });
                    });
                    let field = output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Rect(r) if (r.rect.width() - width).abs() < 0.1 => {
                                Some(r.rect)
                            }
                            _ => None,
                        })
                        .expect("dropdown frame");
                    let text = |value: &str| {
                        output
                            .shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                egui::Shape::Text(t) if t.galley.text() == value => {
                                    Some(t.visual_bounding_rect())
                                }
                                _ => None,
                            })
                            .expect("dropdown text")
                    };
                    let arrow = text(&chevron);
                    let inset = field.right() - arrow.center().x;
                    assert!((inset - 17.0).abs() <= 0.51, "{label}: {inset}");
                    assert!(text(label).right() + 4.0 < arrow.left());
                }
            }
        }
    }

    #[test]
    fn popup_activates_full_rows_and_closes_after_selection() {
        let ctx = egui::Context::default();
        crate::views::configure_style(&ctx);
        let items = [
            Item::new(1, ActionIcon::Edit, "Edit"),
            Item::new(2, ActionIcon::Delete, "Delete")
                .group()
                .destructive(),
        ];
        let render = |events| {
            let mut trigger = Pos2::ZERO;
            let mut action = None;
            let output = ctx.run_ui(
                RawInput {
                    events,
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        let button = ui.button("Actions");
                        trigger = button.rect.center();
                        action = popup(ui, &button, &items, RectAlign::BOTTOM_START, 202.0);
                    });
                },
            );
            let delete = output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Delete" => {
                    Some(t.pos + vec2(137.0, t.galley.size().y * 0.5))
                }
                _ => None,
            });
            (trigger, action, delete)
        };
        let trigger = render(vec![]).0;
        render(click(trigger, true));
        render(click(trigger, false));
        render(vec![]);
        let delete = render(vec![]).2.expect("menu visible");
        assert_eq!(render(click(delete, true)).1, None);
        assert_eq!(render(click(delete, false)).1, Some(2));
        assert!(render(vec![]).2.is_none());
    }

    #[test]
    fn vault_menu_keeps_the_backup_action_inside_the_unlocked_group() {
        use crate::views::{Locale, VaultMenuAction, vault_items};
        for locale in Locale::available() {
            for unlocked in [true, false] {
                let menu = vault_items(locale, unlocked);
                assert!(matches!(menu[0].value, VaultMenuAction::Create));
                assert!(matches!(menu[1].value, VaultMenuAction::Open));
                assert_eq!(
                    menu.iter()
                        .any(|i| matches!(i.value, VaultMenuAction::Backup)),
                    unlocked
                );
                #[cfg(target_os = "linux")]
                assert!(matches!(menu.last().unwrap().value, VaultMenuAction::Quit));
                assert_eq!(
                    menu.iter().filter(|i| i.group).count(),
                    usize::from(cfg!(target_os = "linux"))
                );
                assert!(menu.iter().all(|i| i.label != locale.text("about")));
                assert!(menu.iter().all(|i| !i.label.ends_with(['.', '…'])));
            }
        }
    }
}
