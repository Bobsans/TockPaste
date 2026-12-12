use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea,
    TextEdit, Ui, Vec2,
};
use tockpaste_core::{AccessMode, Algorithm, Record, unix_time};
use zeroize::Zeroizing;

#[cfg(windows)]
use crate::app::JobKind;
use crate::app::{
    Dialog, ImportSource, Page, PasswordEntry, RecordDraft, TockPaste, display_path, file_label,
};
use crate::camera::{self, CameraScan};
use crate::locale::{AUTO_LANGUAGE, Locale, Message};
use crate::preferences::{Appearance, RecordOrder};
use crate::qr_import::{QrImport, decode_qr_image};
#[cfg(windows)]
use crate::system_unlock;
use crate::window;

const INSET: i8 = 16;
const CONTROL_HEIGHT: f32 = 40.0;
const FIELD_PADDING: i8 = 10;
const ROW_HEIGHT: f32 = 52.0;
const ROW_GAP: f32 = 4.0;
const STATUS_HEIGHT: f32 = 44.0;
const QUICK_SEARCH_HEIGHT: f32 = 36.0;
const QUICK_SECTION_GAP: f32 = 10.0;
const QUICK_FOOTER_HEIGHT: f32 = 32.0;
const QUICK_FOOTER_TOP_PADDING: i8 = 6;

pub fn configure_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = egui::vec2(8.0, 12.0);
        style.spacing.button_padding = egui::vec2(12.0, 8.0);
        style.spacing.interact_size.y = 36.0;
        style.spacing.text_edit_width = 330.0;
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
        let dark = style.visuals.dark_mode;
        let border = if dark {
            Color32::from_rgb(58, 65, 86)
        } else {
            Color32::from_rgb(219, 225, 238)
        };
        let foreground = if dark {
            Color32::from_rgb(237, 240, 252)
        } else {
            Color32::from_rgb(23, 32, 56)
        };
        let selected = if dark {
            Color32::from_rgb(48, 57, 93)
        } else {
            Color32::from_rgb(237, 240, 255)
        };
        style.visuals.panel_fill = window::background(dark);
        style.visuals.window_fill = window::background(dark);
        style.visuals.extreme_bg_color = if dark {
            Color32::from_rgb(20, 24, 37)
        } else {
            window::background(false)
        };
        style.visuals.override_text_color = Some(foreground);
        style.visuals.weak_text_color = Some(if dark {
            Color32::from_rgb(176, 185, 207)
        } else {
            Color32::from_rgb(88, 100, 123)
        });
        style.visuals.selection.bg_fill = selected;
        style.visuals.selection.stroke = egui::Stroke::new(1.0_f32, window::accent(dark));
        let widgets = &mut style.visuals.widgets;
        widgets.noninteractive.bg_stroke.color = border;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            state.corner_radius = CornerRadius::same(7);
            state.fg_stroke.color = foreground;
            state.expansion = 0.0;
        }
        widgets.inactive.bg_fill = window::background(dark);
        widgets.inactive.weak_bg_fill = window::background(dark);
        widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border);
        for state in [&mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
            state.weak_bg_fill = selected;
            state.bg_stroke = egui::Stroke::new(1.0_f32, window::accent(dark));
        }
    });
}

pub fn quick_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("tockpaste-quick")
}

pub fn dialog_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("tockpaste-dialog")
}

pub fn about_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("tockpaste-about")
}

fn primary_text_color(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(21, 28, 74)
    } else {
        Color32::WHITE
    }
}

fn primary_button(ui: &Ui, label: &str) -> Button<'static> {
    Button::new(
        RichText::new(label.to_owned())
            .color(primary_text_color(ui))
            .strong(),
    )
    .fill(window::accent(ui.visuals().dark_mode))
    .corner_radius(CornerRadius::same(8))
}

fn primary(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(primary_button(ui, label))
}

enum ActionIcon {
    Folder,
    Add,
    Download,
    Lock,
    Settings,
    Back,
    ChevronDown,
    Copy,
    Edit,
    Delete,
}

impl ActionIcon {
    fn paint(self, painter: &egui::Painter, center: egui::Pos2, stroke: egui::Stroke) {
        let point = |[x, y]: [f32; 2]| center + egui::vec2(x, y);
        let line = |points: &[[f32; 2]]| {
            let points: Vec<_> = points.iter().copied().map(point).collect();
            let start = points[0];
            let end = points[points.len() - 1];
            painter.add(egui::Shape::line(points, stroke));
            painter.circle_filled(start, stroke.width / 2.0, stroke.color);
            painter.circle_filled(end, stroke.width / 2.0, stroke.color);
        };
        let outline = |min, max, radius: u8| {
            painter.rect_stroke(
                egui::Rect::from_two_pos(point(min), point(max)),
                radius,
                stroke,
                egui::StrokeKind::Middle,
            );
        };
        match self {
            Self::Folder => line(&[
                [-7.0, -4.0],
                [-6.0, -5.0],
                [-2.5, -5.0],
                [-0.5, -3.0],
                [6.0, -3.0],
                [7.0, -2.0],
                [7.0, 4.5],
                [6.0, 5.5],
                [-6.0, 5.5],
                [-7.0, 4.5],
                [-7.0, -4.0],
            ]),
            Self::Add => {
                line(&[[-5.5, 0.0], [5.5, 0.0]]);
                line(&[[0.0, -5.5], [0.0, 5.5]]);
            }
            Self::Download => {
                line(&[[0.0, -6.0], [0.0, 2.0]]);
                line(&[[-3.0, -1.0], [0.0, 2.0], [3.0, -1.0]]);
                line(&[[-6.0, 2.0], [-6.0, 6.0], [6.0, 6.0], [6.0, 2.0]]);
            }
            Self::Lock => {
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [
                        point([-3.5, -4.0]),
                        point([-3.5, -8.7]),
                        point([3.5, -8.7]),
                        point([3.5, -4.0]),
                    ],
                    false,
                    Color32::TRANSPARENT,
                    stroke,
                ));
                line(&[[-3.5, -4.0], [-3.5, -1.5]]);
                line(&[[3.5, -4.0], [3.5, -1.5]]);
                outline([-6.0, -1.5], [6.0, 7.0], 2);
                painter.circle_filled(point([0.0, 2.75]), 0.9, stroke.color);
            }
            Self::Settings => {
                for (y, knob) in [(-5.0, -2.5), (0.0, 2.5), (5.0, -1.5)] {
                    line(&[[-7.0, y], [knob - 2.0, y]]);
                    line(&[[knob + 2.0, y], [7.0, y]]);
                    painter.circle_stroke(point([knob, y]), 1.8, stroke);
                }
            }
            Self::Back => {
                line(&[[-6.0, 0.0], [6.0, 0.0]]);
                line(&[[-1.0, -5.0], [-6.0, 0.0], [-1.0, 5.0]]);
            }
            Self::ChevronDown => line(&[[-3.5, -1.5], [0.0, 2.0], [3.5, -1.5]]),
            Self::Copy => {
                line(&[[-6.5, 2.0], [-6.5, -5.0], [-5.0, -6.5], [2.0, -6.5]]);
                outline([-3.25, -3.25], [6.5, 6.5], 2);
            }
            Self::Edit => {
                line(&[
                    [-6.5, 6.5],
                    [-6.0, 2.5],
                    [3.5, -7.0],
                    [5.0, -7.0],
                    [7.0, -5.0],
                    [7.0, -3.5],
                    [-2.5, 6.0],
                    [-6.5, 6.5],
                ]);
                line(&[[2.0, -5.5], [5.5, -2.0]]);
            }
            Self::Delete => {
                line(&[[-6.5, -3.75], [6.5, -3.75]]);
                line(&[[-2.5, -3.75], [-2.5, -6.5], [2.5, -6.5], [2.5, -3.75]]);
                line(&[
                    [-5.0, -3.75],
                    [-4.25, 6.0],
                    [-3.25, 7.0],
                    [3.25, 7.0],
                    [4.25, 6.0],
                    [5.0, -3.75],
                ]);
                line(&[[-1.6, -0.5], [-1.6, 3.5]]);
                line(&[[1.6, -0.5], [1.6, 3.5]]);
            }
        }
    }

    fn accent(self, ui: &Ui, center: egui::Pos2) {
        self.paint(
            ui.painter(),
            center,
            egui::Stroke::new(1.5_f32, window::accent(ui.visuals().dark_mode)),
        );
    }
}

enum IconButtonStyle {
    Standard,
    Selected,
    Primary,
    Destructive,
}

fn icon_button(ui: &mut Ui, icon: ActionIcon, label: &str, style: IconButtonStyle) -> bool {
    let glyph = egui::Id::new("button-icon");
    let button = Button::new(egui::Atom::custom(glyph, [18.0, 18.0]))
        .min_size(Vec2::splat(36.0))
        .corner_radius(8);
    let visuals = ui.visuals();
    let accent = window::accent(visuals.dark_mode);
    let (button, color) = match style {
        IconButtonStyle::Standard => (button, visuals.text_color()),
        IconButtonStyle::Selected => (button.selected(true), accent),
        IconButtonStyle::Primary => (button.fill(accent), primary_text_color(ui)),
        IconButtonStyle::Destructive => {
            let color = if visuals.dark_mode {
                Color32::from_rgb(248, 135, 150)
            } else {
                Color32::from_rgb(177, 52, 73)
            };
            (button, color)
        }
    };
    let button = button.atom_ui(ui);
    if let Some(rect) = button.rect(glyph) {
        icon.paint(
            ui.painter(),
            rect.center(),
            egui::Stroke::new(1.55_f32, color),
        );
    }
    button.response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    button.response.on_hover_text(label).clicked()
}

fn copy_code_button(ui: &mut Ui, label: &str) -> bool {
    let glyph = egui::Id::new("copy-code-icon");
    let color = primary_text_color(ui);
    let button = Button::new((
        egui::Atom::custom(glyph, [16.0, 16.0]),
        RichText::new(label).color(color).strong(),
    ))
    .fill(window::accent(ui.visuals().dark_mode))
    .corner_radius(8)
    .atom_ui(ui);
    if let Some(rect) = button.rect(glyph) {
        ActionIcon::Copy.paint(
            ui.painter(),
            rect.center(),
            egui::Stroke::new(1.5_f32, color),
        );
    }
    button.response.clicked()
}

enum VaultMenuAction {
    Open,
    Create,
    Backup,
}

impl VaultMenuAction {
    fn button(self, ui: &mut Ui, locale: Locale) -> bool {
        let (key, icon) = match self {
            Self::Open => ("open_file", ActionIcon::Folder),
            Self::Create => ("create_vault_menu", ActionIcon::Add),
            Self::Backup => ("save_backup", ActionIcon::Download),
        };
        let glyph = egui::Id::new("vault-action-icon");
        let button = Button::new((egui::Atom::custom(glyph, [16.0, 16.0]), locale.text(key)))
            .frame_when_inactive(false)
            .atom_ui(ui);
        if let Some(rect) = button.rect(glyph) {
            icon.accent(ui, rect.center());
        }
        button.response.clicked()
    }
}

fn checkbox(ui: &mut Ui, checked: &mut bool, label: Option<&str>, enabled: bool) -> egui::Response {
    ui.scope(|ui| {
        let spacing = ui.spacing_mut();
        spacing.icon_width = 22.0;
        spacing.icon_width_inner = 12.0;

        let visuals = ui.visuals_mut();
        let border = egui::Stroke::new(1.0_f32, visuals.weak_text_color());
        let highlight = visuals.selection.bg_fill;
        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_stroke = border;
        widgets.inactive.bg_stroke = border;
        widgets.hovered.bg_fill = highlight;
        widgets.active.bg_fill = highlight;
        for state in [
            &mut widgets.noninteractive,
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.corner_radius = CornerRadius::same(4);
            state.fg_stroke.width = 2.0;
        }

        let widget = match label {
            Some(label) => egui::Checkbox::new(checked, label),
            None => egui::Checkbox::without_text(checked),
        };
        ui.add_enabled(enabled, widget)
    })
    .inner
}

fn heading(ui: &mut Ui, value: &str) {
    ui.label(RichText::new(value).size(28.0).strong());
}

fn caption(ui: &mut Ui, value: impl Into<String>) {
    ui.label(RichText::new(value.into()).weak());
}

fn request_timed_repaint(ui: &Ui, delay: Duration) {
    // egui subtracts its predicted frame time before scheduling the repaint.
    let frame_time =
        ui.input(|input| Duration::try_from_secs_f32(input.predicted_dt).unwrap_or_default());
    ui.ctx().request_repaint_after(delay + frame_time);
}

fn busy_spinner(ui: &mut Ui) -> egui::Response {
    let size = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::new(egui::WidgetType::ProgressIndicator));
    if ui.is_rect_visible(rect) {
        request_timed_repaint(ui, Duration::from_secs_f32(1.0 / 30.0));
        let time = ui.input(|input| input.time);
        let start = (time.fract() as f32) * TAU;
        let sweep = time.sin() as f32 * (2.0 * TAU / 3.0);
        let radius = size * 0.5 - 2.0;
        let steps = radius.round().clamp(8.0, 128.0) as usize;
        let points = (0..steps)
            .map(|step| {
                rect.center() + Vec2::angled(start + sweep * step as f32 / steps as f32) * radius
            })
            .collect();
        ui.painter().line(
            points,
            egui::Stroke::new(3.0_f32, ui.visuals().strong_text_color()),
        );
    }
    response
}

fn about_content(ui: &mut Ui, locale: Locale) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 52.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            window::app_mark(ui, 52.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                heading(ui, "TockPaste");
                caption(
                    ui,
                    Message::new("version")
                        .with("version", env!("CARGO_PKG_VERSION"))
                        .render(locale),
                );
            });
        },
    );
    ui.separator();
    ui.label(locale.text("about_description"));
}

fn error(ui: &mut Ui, value: &Message, locale: Locale) {
    ui.colored_label(ui.visuals().error_fg_color, value.render(locale).as_ref());
}

fn qr_preview(ui: &mut Ui, qr: &QrImport, texture: Option<&egui::TextureHandle>, locale: Locale) {
    let mut missing_parts = qr.missing_parts().map(|(missing, examples)| {
        let indices = examples
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let suffix = if missing > examples.len() { "…" } else { "" };
        Message::new("qr_missing")
            .with("missing", missing)
            .with("indices", indices)
            .with("suffix", suffix)
            .render(locale)
    });
    if let Some(message) = qr.errors.first() {
        error(ui, message, locale);
    }
    if let Some(message) = missing_parts.next() {
        caption(ui, message);
    }

    let has_details = qr.has_results() || qr.errors.len() > 1;
    if let Some(texture) = texture {
        caption(ui, locale.text("qr_hold_still"));
        let height = ui.available_height();
        let reserved = if has_details {
            (height * 0.3).min(100.0)
        } else {
            0.0
        };
        let height = (height - reserved - ui.spacing().item_spacing.y).clamp(0.0, 300.0);
        if height > 0.0 {
            let bounds = egui::vec2(ui.available_width(), height);
            ui.vertical_centered(|ui| ui.add(egui::Image::from_texture(texture).max_size(bounds)));
        }
    }
    if !has_details {
        return;
    }
    ScrollArea::vertical()
        .id_salt("qr-results")
        .max_height(ui.available_height())
        .show(ui, |ui| {
            for message in qr.errors.iter().skip(1) {
                error(ui, message, locale);
            }
            for message in missing_parts {
                caption(ui, message);
            }
            if qr.has_results() {
                ui.separator();
                ui.label(
                    RichText::new(
                        Message::new("qr_found")
                            .with("count", qr.records.len())
                            .render(locale)
                            .as_ref(),
                    )
                    .strong(),
                );
                for record in &qr.records {
                    ui.label(format!("{} · {}", record.service(), record.account()));
                    let parameters = record.parameters();
                    caption(ui, otp_parameters(parameters, locale));
                }
                if !qr.skipped.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(locale.text("qr_skipped")).strong());
                    for entry in &qr.skipped {
                        let name = if entry.name.trim().is_empty() {
                            locale.text("unnamed")
                        } else {
                            &entry.name
                        };
                        caption(
                            ui,
                            format!("{name} · {}", Message::from(entry.reason).render(locale)),
                        );
                    }
                }
            }
        });
}

fn otp_parameters(
    parameters: tockpaste_core::Parameters,
    locale: Locale,
) -> std::borrow::Cow<'static, str> {
    Message::new("otp_parameters")
        .with("algorithm", parameters.algorithm.label())
        .with("digits", parameters.digits)
        .with("period", parameters.period)
        .render(locale)
}

fn surface(ui: &Ui) -> Frame {
    Frame::new()
        .fill(window::header_fill(ui.visuals().dark_mode))
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(INSET))
}

fn input_field(value: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(value)
        .vertical_align(Align::Center)
        .margin(Margin::symmetric(FIELD_PADDING, 8))
        .min_size(egui::vec2(0.0, CONTROL_HEIGHT))
}

fn quick_search(ui: &mut Ui, query: &mut String, locale: Locale) -> egui::Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        let muted = visuals.weak_text_color();
        let border = visuals.widgets.noninteractive.bg_stroke.color;
        let focus_border = border.lerp_to_gamma(muted, 0.30);
        let fill = window::header_fill(visuals.dark_mode);
        visuals.selection.stroke.color = focus_border;
        visuals.widgets.hovered.bg_stroke.color = focus_border;
        visuals.widgets.active.bg_stroke.color = focus_border;
        let response = ui.add(
            TextEdit::singleline(query)
                .vertical_align(Align::Center)
                .hint_text(RichText::new(locale.text("quick_search")).color(muted))
                .background_color(fill)
                .margin(Margin {
                    left: 34,
                    ..Margin::symmetric(FIELD_PADDING, 7)
                })
                .min_size(egui::vec2(0.0, QUICK_SEARCH_HEIGHT))
                .desired_width(f32::INFINITY),
        );
        let center = egui::pos2(response.rect.left() + 16.0, response.rect.center().y - 1.0);
        let stroke = egui::Stroke::new(1.4_f32, muted);
        ui.painter().circle_stroke(center, 4.5, stroke);
        ui.painter().line_segment(
            [center + Vec2::splat(3.2), center + Vec2::splat(6.3)],
            stroke,
        );
        response
    })
    .inner
}

fn quick_controls(ui: &mut Ui, can_copy: bool, locale: Locale) -> (egui::Response, egui::Response) {
    let footer = Frame::new()
        .inner_margin(Margin {
            top: QUICK_FOOTER_TOP_PADDING,
            ..Margin::ZERO
        })
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y =
                QUICK_FOOTER_HEIGHT - f32::from(QUICK_FOOTER_TOP_PADDING);
            ui.horizontal(|ui| {
                if ui.available_width() >= 350.0 {
                    let (arrows, _) =
                        ui.allocate_exact_size(egui::vec2(20.0, 14.0), egui::Sense::hover());
                    let stroke = egui::Stroke::new(1.2_f32, ui.visuals().weak_text_color());
                    for (x, y) in [(-5.0, 2.0), (5.0, -2.0)] {
                        let center = arrows.center() + egui::vec2(x, 0.0);
                        ui.painter().add(egui::Shape::line(
                            vec![
                                center + egui::vec2(-3.0, y),
                                center - egui::vec2(0.0, y),
                                center + egui::vec2(3.0, y),
                            ],
                            stroke,
                        ));
                    }
                    ui.label(RichText::new(locale.text("quick_select")).size(12.0).weak());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    let close = quick_action(ui, QuickAction::Close, locale);
                    let copy = ui
                        .add_enabled_ui(can_copy, |ui| quick_action(ui, QuickAction::Copy, locale))
                        .inner;
                    (copy, close)
                })
                .inner
            })
            .inner
        });
    ui.painter().hline(
        footer.response.rect.x_range(),
        footer.response.rect.top(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    footer.inner
}

enum QuickAction {
    Copy,
    Close,
}

fn quick_action(ui: &mut Ui, action: QuickAction, locale: Locale) -> egui::Response {
    let (label, key) = match action {
        QuickAction::Copy => (locale.text("copy_code"), "Enter"),
        QuickAction::Close => (locale.text("close"), "Esc"),
    };
    let icon_id = egui::Id::new("action-icon");
    let key_id = egui::Id::new("action-key");
    let key = ui.painter().layout_no_wrap(
        key.to_owned(),
        egui::FontId::monospace(11.0),
        Color32::PLACEHOLDER,
    );
    let action_layout = Button::new((
        egui::Atom::custom(icon_id, Vec2::splat(14.0)),
        RichText::new(label).size(13.0),
        egui::Atom::custom(key_id, egui::vec2(key.size().x + 10.0, 17.0)),
    ))
    .frame(false)
    .atom_ui(ui);
    let visuals = ui.visuals();
    let color = if action_layout.response.hovered() || action_layout.response.has_focus() {
        window::accent(visuals.dark_mode)
    } else {
        visuals.weak_text_color()
    };
    let painter = ui.painter();
    if let Some(icon) = action_layout.rect(icon_id) {
        let center = icon.center();
        let stroke = egui::Stroke::new(1.2_f32, color);
        match action {
            QuickAction::Copy => ActionIcon::Copy.paint(painter, center, stroke),
            QuickAction::Close => {
                painter.line_segment(
                    [center - Vec2::splat(3.5), center + Vec2::splat(3.5)],
                    stroke,
                );
                let diagonal = egui::vec2(3.5, -3.5);
                painter.line_segment([center - diagonal, center + diagonal], stroke);
            }
        }
    }
    if let Some(keycap) = action_layout.rect(key_id) {
        let fill = if visuals.dark_mode {
            visuals.extreme_bg_color
        } else {
            window::header_fill(false)
        };
        painter.rect_filled(keycap, 4, fill);
        painter.galley(keycap.center() - key.size() / 2.0, key, color);
    }
    action_layout
        .response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(not(windows))]
pub fn show_copy_toast(ctx: &egui::Context, frame: &mut window::NativeFrame, locale: Locale) {
    let label = locale.text("code_copied");
    let label_width = ctx.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(
                label.into(),
                egui::FontId::proportional(14.0),
                Color32::WHITE,
            )
            .size()
            .x
    });
    let size = egui::vec2((label_width + 60.0).max(178.0), 46.0);
    if ctx.embed_viewports() {
        let rect = egui::Align2::RIGHT_BOTTOM
            .align_size_within_rect(size, ctx.content_rect())
            .translate(egui::vec2(
                -f32::from(window::GUTTER),
                -STATUS_HEIGHT - 12.0,
            ));
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("copy-toast"));
        paint_copy_toast(&ctx.layer_painter(layer), &ctx.style().visuals, rect, label);
        return;
    }
    let title = format!("TockPaste · {label}");
    let viewport = window::viewport(&title)
        .with_inner_size(size)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_mouse_passthrough(true)
        .with_active(false)
        .with_visible(false);
    let viewport = match ctx.input(|input| input.viewport().outer_rect) {
        Some(parent) => {
            viewport.with_position(parent.center_bottom() - egui::vec2(size.x / 2.0, size.y + 32.0))
        }
        None => viewport,
    };
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("copy-toast"),
        viewport,
        |ctx, _| {
            egui::CentralPanel::default()
                .frame(Frame::NONE)
                .show(ctx, |ui| {
                    paint_copy_toast(ui.painter(), ui.visuals(), ui.max_rect(), label);
                });
            frame.show_toast(ctx);
        },
    );
}

#[cfg(not(windows))]
fn paint_copy_toast(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    rect: egui::Rect,
    label: &str,
) {
    painter.rect(
        rect.shrink(2.0),
        CornerRadius::same(21),
        window::header_fill(visuals.dark_mode),
        visuals.widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let text_color = visuals.text_color();
    let text = painter.layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(14.0),
        text_color,
    );
    let center = rect.center();
    let icon = center - egui::vec2((text.size().x + 8.0) / 2.0, 0.0);
    painter.circle_filled(icon, 10.0, visuals.selection.bg_fill);
    painter.add(egui::Shape::line(
        vec![
            icon + egui::vec2(-4.0, 0.0),
            icon + egui::vec2(-1.0, 3.0),
            icon + egui::vec2(4.0, -3.0),
        ],
        egui::Stroke::new(1.5_f32, window::accent(visuals.dark_mode)),
    ));
    painter.galley(
        egui::pos2(icon.x + 18.0, center.y - text.size().y / 2.0),
        text,
        text_color,
    );
}

#[cfg(not(windows))]
#[test]
fn embedded_copy_toast_allows_clicks_through() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
    let underneath = egui::Rect::from_min_max(egui::pos2(400.0, 365.0), egui::pos2(630.0, 430.0));
    let clicked = std::cell::Cell::new(false);
    let locale = Locale::from_code("en");
    let mut frame = window::NativeFrame::default();
    let mut render = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    clicked.set(ui.put(underneath, Button::new("Action")).clicked());
                });
                show_copy_toast(ctx, &mut frame, locale);
            },
        )
    };
    let _ = render(Vec::new());
    let output = render(Vec::new());
    assert_eq!(output.viewport_output.len(), 1);
    let text = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text() == locale.text("code_copied") => {
                Some(text)
            }
            _ => None,
        })
        .unwrap();
    let bounds = egui::Rect::from_min_size(text.pos, text.galley.size());
    assert!(underneath.contains_rect(bounds));
    assert!(bounds.bottom() < screen.bottom() - STATUS_HEIGHT);
    let pos = bounds.center();
    let _ = render(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        let _ = render(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    assert!(clicked.get());
}

fn sensitive_input(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    masked: bool,
    width: f32,
) -> egui::Response {
    let mut output = input_field(value)
        .hint_text(hint)
        .password(masked)
        .desired_width(width)
        .show(ui);
    output.state.clear_undoer();
    output.state.store(ui.ctx(), output.response.id);
    output.response
}

fn password(
    ui: &mut Ui,
    field: &mut PasswordEntry,
    label: &str,
    focus: &mut bool,
    locale: Locale,
) -> bool {
    labeled_field(ui, label, |ui| {
        ui.horizontal(|ui| {
            let toggle_width = 88.0;
            let width = (ui.available_width()
                - toggle_width
                - ui.spacing().item_spacing.x
                - 2.0 * f32::from(FIELD_PADDING))
            .max(0.0);
            let response = sensitive_input(ui, &mut field.value, "", !field.reveal, width);
            if std::mem::take(focus) {
                response.request_focus();
            }
            let entered =
                response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let toggle = if field.reveal {
                locale.text("hide_password")
            } else {
                locale.text("show_password")
            };
            if ui
                .add_sized([toggle_width, CONTROL_HEIGHT], Button::new(toggle))
                .clicked()
            {
                field.reveal = !field.reveal;
                response.request_focus();
            }
            entered
        })
        .inner
    })
}

#[derive(Default)]
struct RowStyle {
    selected: bool,
    hovered: bool,
    focused: bool,
    grip: bool,
    grip_hovered: bool,
    lifted: bool,
}

const GRIP_WIDTH: f32 = 34.0;
const COUNTDOWN_WIDTH: f32 = 60.0;

#[derive(Clone, Copy)]
struct RecordClock {
    unix_seconds: Option<u64>,
    locale: Locale,
}

impl RecordClock {
    fn for_rows(ui: &Ui, locale: Locale) -> Self {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        let nanos = elapsed.map_or(0, |time| time.subsec_nanos());
        request_timed_repaint(ui, Duration::from_nanos(1_000_000_000 - u64::from(nanos)));
        Self {
            unix_seconds: elapsed.map(|time| time.as_secs()),
            locale,
        }
    }

    fn remaining(self, record: &Record) -> Option<u64> {
        self.unix_seconds.map(|now| record.remaining(now))
    }
}

fn record_row(
    ui: &Ui,
    rect: egui::Rect,
    id: egui::Id,
    record: &Record,
    selected: bool,
    clock: RecordClock,
) -> egui::Response {
    let response = ui.interact(rect, id, egui::Sense::click());
    describe_record_row(&response, record, selected, clock);
    let style = RowStyle {
        selected,
        hovered: response.hovered(),
        focused: response.has_focus(),
        ..Default::default()
    };
    paint_record_row(ui, rect, record, style, clock);
    response
}

fn describe_record_row(
    response: &egui::Response,
    record: &Record,
    selected: bool,
    clock: RecordClock,
) {
    response.widget_info(|| {
        let mut label = format!("{} · {}", record.display_name(), record.account());
        if let Some(seconds) = clock.remaining(record) {
            label.push_str(" · ");
            label.push_str(
                &Message::new("code_renews_in")
                    .with("seconds", seconds)
                    .render(clock.locale),
            );
        }
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            response.enabled(),
            selected,
            label,
        )
    });
}

fn paint_record_row(
    ui: &Ui,
    rect: egui::Rect,
    record: &Record,
    style: RowStyle,
    clock: RecordClock,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let accent = window::accent(ui.visuals().dark_mode);
    if style.lifted {
        painter.rect_filled(
            rect.translate(egui::vec2(0.0, 3.0)),
            8,
            Color32::from_black_alpha(46),
        );
    }
    if style.selected || style.lifted {
        painter.rect_filled(rect, 8, ui.visuals().selection.bg_fill);
    } else if style.hovered || style.grip_hovered {
        painter.rect_filled(rect, 8, window::header_fill(ui.visuals().dark_mode));
    }
    if style.selected {
        painter.rect_filled(
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 2.0, rect.center().y),
                egui::vec2(3.0, 29.0),
            ),
            2,
            accent,
        );
    }
    if style.focused || style.lifted {
        painter.rect_stroke(
            rect,
            8,
            egui::Stroke::new(1.0_f32, accent),
            egui::StrokeKind::Inside,
        );
    }
    let badge = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 26.0, rect.center().y),
        Vec2::splat(32.0),
    );
    record_mark(painter, badge, record, accent);
    let grip_width = if style.grip { GRIP_WIDTH } else { 0.0 };
    let mut text_right = rect.right() - grip_width - 8.0;
    if let Some(seconds) = clock.remaining(record) {
        let countdown = egui::Rect::from_center_size(
            egui::pos2(text_right - COUNTDOWN_WIDTH * 0.5, rect.center().y),
            egui::vec2(COUNTDOWN_WIDTH, 24.0),
        );
        paint_countdown(
            painter,
            countdown,
            seconds,
            record.parameters().period,
            clock.locale,
            accent,
        );
        text_right = countdown.left() - 8.0;
    }
    let text_width = (text_right - rect.left() - 52.0).max(0.0);
    for (text, size, offset, color) in [
        (record.display_name(), 15.0, 7.0, ui.visuals().text_color()),
        (record.account(), 13.0, 28.0, ui.visuals().weak_text_color()),
    ] {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.into(),
            egui::FontId::proportional(size),
            color,
        );
        job.wrap.max_width = text_width;
        job.wrap.max_rows = 1;
        painter.galley(
            rect.left_top() + egui::vec2(52.0, offset),
            painter.layout_job(job),
            color,
        );
    }
    if style.grip {
        let center = grip_rect(rect).center();
        let color = if style.grip_hovered || style.lifted {
            accent
        } else {
            ui.visuals().weak_text_color()
        };
        for x in [-2.5, 2.5] {
            for y in [-5.0, 0.0, 5.0] {
                painter.circle_filled(center + egui::vec2(x, y), 1.1, color);
            }
        }
    }
}

fn paint_countdown(
    painter: &egui::Painter,
    rect: egui::Rect,
    seconds: u64,
    period: u64,
    locale: Locale,
    accent: Color32,
) {
    painter.rect_filled(rect, 12, accent.gamma_multiply(0.10));
    let center = egui::pos2(rect.left() + 12.0, rect.center().y);
    let radius = 4.5;
    let width = 1.5_f32;
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(width, accent.gamma_multiply(0.25)),
    );
    let sweep = TAU * seconds as f32 / period as f32;
    let steps = ((sweep / TAU * 24.0).ceil() as usize).max(1);
    let points = (0..=steps)
        .map(|step| center + Vec2::angled(sweep * step as f32 / steps as f32 - FRAC_PI_2) * radius)
        .collect();
    painter.line(points, egui::Stroke::new(width, accent));
    painter.text(
        egui::pos2(rect.right() - 8.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        format!("{seconds}{}", locale.text("seconds_suffix").trim()),
        egui::FontId::monospace(13.0),
        accent,
    );
}

fn grip_rect(rect: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2(rect.right() - GRIP_WIDTH, rect.top()),
        rect.right_bottom(),
    )
}

fn visible_records(records: &[Record], order: RecordOrder, query: &str) -> Vec<usize> {
    let mut indices: Vec<_> = if query.trim().is_empty() {
        (0..records.len()).collect()
    } else {
        (0..records.len())
            .filter(|&i| records[i].matches(query))
            .collect()
    };
    if order == RecordOrder::Alphabetical {
        let key = |value: &str| value.to_lowercase().replace('ё', "е");
        indices.sort_by_cached_key(|&index| {
            let record = &records[index];
            (key(record.display_name()), key(record.account()))
        });
    }
    indices
}

#[derive(Default)]
pub struct RecordFilter {
    input: Option<(RecordOrder, String)>,
    indices: Vec<usize>,
}

impl RecordFilter {
    fn update(&mut self, records: &[Record], order: RecordOrder, query: &str) -> bool {
        if self
            .input
            .as_ref()
            .is_some_and(|(previous_order, previous_query)| {
                *previous_order == order && previous_query == query
            })
        {
            return false;
        }
        self.indices = visible_records(records, order, query);
        self.input = Some((order, query.to_owned()));
        true
    }
}

struct RecordRows {
    id: egui::Id,
    content: egui::Rect,
    pitch: f32,
    visible: std::ops::Range<usize>,
}

impl RecordRows {
    fn allocate(ui: &mut Ui, count: usize) -> Self {
        let spacing = ui.spacing().item_spacing.y;
        let pitch = ROW_HEIGHT + spacing;
        let height = (pitch * count as f32 - spacing).max(0.0);
        let (id, content) = ui.allocate_space(egui::vec2(ui.available_width(), height));
        let clip = ui.clip_rect().intersect(content);
        // A dragged row can shift by one slot, so keep its neighbors available at the edges.
        let visible = if clip.is_positive() {
            let first = ((clip.top() - content.top()) / pitch).floor() as usize;
            let end = ((clip.bottom() - content.top()) / pitch).ceil() as usize;
            first.saturating_sub(1)..(end + 1).min(count)
        } else {
            0..0
        };
        Self {
            id,
            content,
            pitch,
            visible,
        }
    }

    fn rect(&self, position: usize) -> egui::Rect {
        let min = self.content.min + egui::vec2(0.0, position as f32 * self.pitch);
        egui::Rect::from_min_size(min, egui::vec2(self.content.width(), ROW_HEIGHT))
    }
}

struct ManualRow {
    index: usize,
    grab_y: f32,
}

enum RecordAction {
    Copy,
    Edit,
    Remove,
    Move { from: usize, to: usize },
}

fn manual_records(
    ui: &mut Ui,
    records: &[Record],
    indices: &[usize],
    selected: &mut usize,
    clock: RecordClock,
) -> Option<RecordAction> {
    let layout = RecordRows::allocate(ui, indices.len());
    let mut rows = Vec::with_capacity(layout.visible.len());
    for position in layout.visible.clone() {
        let index = indices[position];
        let rect = layout.rect(position);
        let id = layout.id.with(index);
        let grip_rect = grip_rect(rect);
        let body_rect =
            egui::Rect::from_min_max(rect.min, egui::pos2(grip_rect.left(), rect.bottom()));
        let body = ui.interact(body_rect, id.with("body"), egui::Sense::click());
        if body.clicked() {
            *selected = index;
        }
        describe_record_row(&body, &records[index], *selected == index, clock);

        let grip = ui.interact(grip_rect, id.with("grip"), egui::Sense::drag());
        if grip.drag_started() {
            let press = ui
                .input(|input| input.pointer.press_origin())
                .unwrap_or(grip_rect.center());
            grip.dnd_set_drag_payload(ManualRow {
                index,
                grab_y: press.y - rect.top(),
            });
        }
        let grip = grip.on_hover_text(clock.locale.text("drag_record"));
        rows.push((rect, body, grip));
    }

    let drag = egui::DragAndDrop::payload::<ManualRow>(ui.ctx()).and_then(|drag| {
        let source = indices.binary_search(&drag.index).ok()?;
        let pointer = ui.input(|input| input.pointer.interact_pos())?;
        let floating_top = pointer.y - drag.grab_y;
        let content = layout.content;
        let area = content.intersect(ui.clip_rect());
        let pitch = layout.pitch;
        let inside = area.contains(pointer);
        let target = if inside {
            scroll_drag_near_edge(ui, content, area, pointer.y);
            ((floating_top - content.top()) / pitch)
                .round()
                .clamp(0.0, (indices.len() - 1) as f32) as usize
        } else {
            source
        };
        Some((source, target, inside, floating_top, pitch))
    });

    if let Some((_, target, true, _, _)) = drag {
        let accent = window::accent(ui.visuals().dark_mode);
        ui.painter()
            .rect_filled(layout.rect(target), 8, accent.gamma_multiply(0.08));
    }

    for (position, (rect, body, grip)) in layout.visible.clone().zip(rows) {
        let index = indices[position];
        let id = body.id.with("drag shift");
        let delta = if let Some((source, target, _, _, pitch)) = drag {
            if source == position {
                continue;
            }
            let target_shift = if source < position && position <= target {
                -pitch
            } else if target <= position && position < source {
                pitch
            } else {
                0.0
            };
            ui.ctx()
                .animate_value_with_time(id, target_shift, ui.style().animation_time * 1.6)
        } else {
            ui.ctx().animate_value_with_time(id, 0.0, 0.0);
            0.0
        };
        if drag.is_none() && grip.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        paint_record_row(
            ui,
            rect.translate(egui::vec2(0.0, delta)),
            &records[index],
            RowStyle {
                selected: *selected == index,
                hovered: drag.is_none() && body.hovered(),
                focused: drag.is_none() && body.has_focus(),
                grip: true,
                grip_hovered: drag.is_none() && grip.hovered(),
                ..Default::default()
            },
            clock,
        );
    }

    let (source, target, inside, floating_top, _) = drag?;
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let source_rect = layout.rect(source);
    paint_record_row(
        ui,
        source_rect.translate(egui::vec2(0.0, floating_top - source_rect.top())),
        &records[indices[source]],
        RowStyle {
            selected: *selected == indices[source],
            grip: true,
            lifted: true,
            ..Default::default()
        },
        clock,
    );
    if ui.input(|input| input.pointer.button_released(egui::PointerButton::Primary)) {
        egui::DragAndDrop::take_payload::<ManualRow>(ui.ctx());
        if inside && source != target {
            return Some(RecordAction::Move {
                from: indices[source],
                to: indices[target],
            });
        }
    }
    None
}

fn scroll_drag_near_edge(ui: &Ui, content: egui::Rect, visible: egui::Rect, cursor_y: f32) {
    let edge = (visible.height() / 3.0).min(48.0);
    if edge <= 0.0 {
        return;
    }

    let proximity = if cursor_y < visible.top() + edge && content.top() < visible.top() - 0.5 {
        (visible.top() + edge - cursor_y) / edge
    } else if cursor_y > visible.bottom() - edge && content.bottom() > visible.bottom() + 0.5 {
        (visible.bottom() - edge - cursor_y) / edge
    } else {
        return;
    };

    if let Some(dt) = ui.input(|input| input.pointer.primary_down().then_some(input.stable_dt)) {
        let distance = 720.0 * proximity * proximity.abs() * dt.min(1.0 / 30.0);
        ui.scroll_with_delta(egui::vec2(0.0, distance));
        ui.ctx().request_repaint();
    }
}

fn record_scroll_area() -> ScrollArea {
    // Autoscroll supplies a frame-by-frame delta, with no pending target after a drop.
    ScrollArea::vertical()
        .id_salt("records")
        .auto_shrink([false, false])
        .animated(false)
}

fn record_mark(painter: &egui::Painter, rect: egui::Rect, record: &Record, accent: Color32) {
    painter.rect_filled(rect, 8, accent.gamma_multiply(0.15));
    let initial: String = record
        .service()
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initial,
        egui::FontId::proportional(rect.width() * 0.44),
        accent,
    );
}

fn empty_state(
    ui: &mut Ui,
    title: &str,
    detail: &str,
    action: &str,
    secondary: Option<&str>,
) -> (bool, bool) {
    ui.add_space(((ui.available_height() - 200.0) * 0.45).max(0.0));
    ui.vertical_centered(|ui| {
        window::app_mark(ui, 52.0);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            heading(ui, title);
            caption(ui, detail);
        });
        ui.add_space(4.0);
        if let Some(alternative) = secondary {
            let width = 176.0;
            ui.allocate_ui_with_layout(
                egui::vec2(width * 2.0 + ui.spacing().item_spacing.x, CONTROL_HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| {
                    (
                        ui.add_sized([width, CONTROL_HEIGHT], primary_button(ui, action))
                            .clicked(),
                        ui.add_sized([width, CONTROL_HEIGHT], Button::new(alternative))
                            .clicked(),
                    )
                },
            )
            .inner
        } else {
            (primary(ui, action).clicked(), false)
        }
    })
    .inner
}

fn check_password_pair(first: &PasswordEntry, second: &PasswordEntry) -> Result<(), Message> {
    if first.value.is_empty() {
        Err(Message::new("enter_password"))
    } else if first.value != second.value {
        Err(Message::new("password_mismatch"))
    } else {
        Ok(())
    }
}

fn setting_row(ui: &mut Ui, label: &str, action: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), action);
    });
}

fn text_field(ui: &mut Ui, label: &str, value: &mut String) {
    labeled_field(ui, label, |ui| {
        ui.add(
            input_field(value)
                .desired_width(f32::INFINITY)
                .char_limit(256),
        );
    });
}

fn labeled_field<R>(ui: &mut Ui, label: &str, contents: impl FnOnce(&mut Ui) -> R) -> R {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(label);
        contents(ui)
    })
    .inner
}

impl TockPaste {
    pub fn render_main(&mut self, ctx: &egui::Context) {
        let locale = self.locale();
        let modal_open = self.dialog.is_some();
        let close = window::title_bar(ctx, locale, "TockPaste", true, !modal_open, |ui| {
            ui.add_enabled_ui(!modal_open, |ui| {
                let spacing = ui.spacing_mut();
                spacing.item_spacing.x = 6.0;
                spacing.button_padding = egui::vec2(9.0, 7.0);
                spacing.icon_spacing = 7.0;
                let in_settings = self.page == Page::Settings;
                let (settings_icon, settings_label, settings_style) = if in_settings {
                    (
                        ActionIcon::Back,
                        locale.text("back_to_records"),
                        IconButtonStyle::Selected,
                    )
                } else {
                    (
                        ActionIcon::Settings,
                        locale.text("settings"),
                        IconButtonStyle::Standard,
                    )
                };
                if icon_button(ui, settings_icon, settings_label, settings_style) {
                    self.platform.cancel_hotkey_capture();
                    self.page = if in_settings {
                        Page::Entries
                    } else {
                        Page::Settings
                    };
                    self.flash = None;
                }
                if self.vault.is_some()
                    && icon_button(
                        ui,
                        ActionIcon::Lock,
                        locale.text("lock"),
                        IconButtonStyle::Standard,
                    )
                {
                    self.lock();
                }
                self.vault_menu(ui, locale);
            });
        });
        if close {
            self.close_main(ctx);
        }
        egui::TopBottomPanel::bottom("status")
            .exact_height(STATUS_HEIGHT)
            .frame(
                Frame::new()
                    .inner_margin(Margin::symmetric(window::GUTTER, 8))
                    .fill(window::background(ctx.style().visuals.dark_mode)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let (status, is_error) = self.flash.as_ref().map_or_else(
                        || {
                            (
                                if self.vault.is_some() {
                                    locale.text("vault_open")
                                } else if self.path.is_some() {
                                    locale.text("vault_locked")
                                } else {
                                    locale.text("no_file")
                                }
                                .into(),
                                false,
                            )
                        },
                        |(message, error)| (message.render(locale), *error),
                    );
                    let color = if is_error {
                        ui.visuals().error_fg_color
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    if self.platform.hotkey_error().is_none() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(self.preferences.hotkey.as_str())
                                    .monospace()
                                    .size(12.0)
                                    .weak(),
                            )
                            .on_hover_text(locale.text("quick_shortcut"));
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(status.as_ref()).color(color))
                                        .truncate(),
                                )
                                .on_hover_text(status.as_ref());
                            });
                        });
                    } else {
                        ui.add(
                            egui::Label::new(RichText::new(status.as_ref()).color(color))
                                .truncate(),
                        )
                        .on_hover_text(status.as_ref());
                    }
                });
            });
        egui::CentralPanel::default()
            .frame(Frame::central_panel(&ctx.style()).inner_margin(Margin::same(window::GUTTER)))
            .show(ctx, |ui| {
                ui.add_enabled_ui(!modal_open, |ui| {
                    if self.page == Page::Settings {
                        self.settings(ui);
                    } else if self.vault.is_some() {
                        self.entries(ui);
                    } else {
                        self.welcome(ui);
                    }
                });
            });
        if !modal_open {
            window::resize_main(ctx);
        } else if ctx.input(|input| input.pointer.any_pressed()) {
            ctx.send_viewport_cmd_to(dialog_id(), egui::ViewportCommand::Focus);
        }
    }

    fn vault_menu(&mut self, ui: &mut Ui, locale: Locale) {
        let filename = self
            .path
            .as_deref()
            .map(file_label)
            .unwrap_or_else(|| locale.text("file").into());
        let label = if filename.chars().count() > 25 {
            filename.chars().take(24).collect::<String>() + "…"
        } else {
            filename.clone()
        };
        let folder = egui::Id::new("vault-menu-folder");
        let chevron = egui::Id::new("vault-menu-chevron");
        let trigger = Button::new((
            egui::Atom::custom(folder, [16.0, 16.0]),
            label,
            egui::Atom::custom(chevron, [10.0, 10.0]),
        ))
        .corner_radius(8)
        .atom_ui(ui);
        if let Some(rect) = trigger.rect(folder) {
            ActionIcon::Folder.accent(ui, rect.center());
        }
        if let Some(rect) = trigger.rect(chevron) {
            ActionIcon::ChevronDown.paint(
                ui.painter(),
                rect.center(),
                egui::Stroke::new(1.3_f32, ui.visuals().weak_text_color()),
            );
        }
        let dark = ui.visuals().dark_mode;
        let frame = Frame::popup(ui.style())
            .inner_margin(6)
            .corner_radius(10)
            .fill(window::background(dark).lerp_to_gamma(window::accent(dark), 0.04))
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke);
        let menu = egui::Popup::menu(&trigger.response)
            .gap(6.0)
            .frame(frame)
            .show(|ui| {
                ui.set_min_width(224.0);
                let spacing = ui.spacing_mut();
                spacing.button_padding = egui::vec2(10.0, 6.0);
                spacing.item_spacing.y = 3.0;
                spacing.icon_spacing = 10.0;

                if VaultMenuAction::Open.button(ui, locale) {
                    ui.close();
                    self.pick_open();
                }
                if VaultMenuAction::Create.button(ui, locale) {
                    ui.close();
                    self.pick_create();
                }
                if self.vault.is_some() {
                    ui.separator();
                    if VaultMenuAction::Backup.button(ui, locale) {
                        ui.close();
                        self.backup();
                    }
                }
            });
        if menu.is_none() {
            trigger.response.on_hover_text(filename);
        }
    }

    fn welcome(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        let (confirmed, open) = if let Some(path) = self.path.as_deref() {
            empty_state(
                ui,
                locale.text("vault_locked"),
                &file_label(path),
                locale.text("unlock"),
                Some(locale.text("open_other_file")),
            )
        } else {
            empty_state(
                ui,
                locale.text("connect_vault"),
                locale.text("welcome_description"),
                locale.text("create_vault"),
                Some(locale.text("open_file")),
            )
        };
        if open {
            self.pick_open();
        } else if confirmed {
            if self.path.is_some() {
                self.set_dialog(Dialog::Unlock(PasswordEntry::default()));
            } else {
                self.pick_create();
            }
        }
    }

    fn entries(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        let count = self.vault.as_ref().map_or(0, |vault| vault.records().len());
        if count == 0 {
            let (add, _) = empty_state(
                ui,
                locale.text("no_records"),
                locale.text("no_records_description"),
                locale.text("add_record"),
                None,
            );
            if add {
                self.set_dialog(Dialog::Record(Box::new(RecordDraft::new())));
            }
            return;
        }
        let order_before = self.preferences.record_order;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                heading(ui, locale.text("records"));
                caption(
                    ui,
                    Message::new("record_count")
                        .with("count", count)
                        .render(locale),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().button_padding.x = 9.0;
                if icon_button(
                    ui,
                    ActionIcon::Add,
                    locale.text("add_record"),
                    IconButtonStyle::Primary,
                ) {
                    self.set_dialog(Dialog::Record(Box::new(RecordDraft::new())));
                }
            });
        });
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.x = f32::from(INSET);
        ui.columns(2, |columns| {
            let Some(vault) = self.vault.as_ref() else {
                return;
            };
            let records = vault.records();
            let mut action = None;
            let no_matches = {
                let ui = &mut columns[0];
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = CONTROL_HEIGHT;
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("records-order")
                            .width(126.0)
                            .selected_text(self.preferences.record_order.label(locale))
                            .show_ui(ui, |ui| {
                                for order in [RecordOrder::Manual, RecordOrder::Alphabetical] {
                                    ui.selectable_value(
                                        &mut self.preferences.record_order,
                                        order,
                                        order.label(locale),
                                    );
                                }
                            })
                            .response
                            .on_hover_text(locale.text("record_order"));
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                input_field(&mut self.query)
                                    .hint_text(locale.text("search_records"))
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    });
                });
                let filter_changed =
                    self.record_filter
                        .update(records, self.preferences.record_order, &self.query);
                let indices = &self.record_filter.indices;
                if filter_changed && !indices.contains(&self.selected) {
                    self.selected = indices.first().copied().unwrap_or(0);
                }
                ui.spacing_mut().item_spacing.y = ROW_GAP;
                record_scroll_area().show(ui, |ui| {
                    if indices.is_empty() {
                        caption(ui, locale.text("no_matches"));
                        return;
                    }
                    let clock = RecordClock::for_rows(ui, locale);
                    if self.preferences.record_order == RecordOrder::Manual {
                        action = manual_records(ui, records, indices, &mut self.selected, clock);
                    } else {
                        let rows = RecordRows::allocate(ui, indices.len());
                        for position in rows.visible.clone() {
                            let index = indices[position];
                            if record_row(
                                ui,
                                rows.rect(position),
                                rows.id.with(index),
                                &records[index],
                                index == self.selected,
                                clock,
                            )
                            .clicked()
                            {
                                self.selected = index;
                            }
                        }
                    }
                });
                indices.is_empty()
            };
            let ui = &mut columns[1];
            ScrollArea::vertical()
                .id_salt("record-detail")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    surface(ui).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                        ui.spacing_mut().button_padding = egui::vec2(8.0, 6.0);
                        if no_matches {
                            caption(ui, locale.text("record_details_empty"));
                            return;
                        }
                        let record = &records[self.selected];
                        ui.horizontal(|ui| {
                            let (mark, _) =
                                ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
                            record_mark(
                                ui.painter(),
                                mark,
                                record,
                                window::accent(ui.visuals().dark_mode),
                            );
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.label(RichText::new(record.display_name()).size(21.0).strong());
                                caption(ui, record.account());
                            });
                        });
                        ui.separator();
                        if record.display_name() != record.service() {
                            caption(
                                ui,
                                Message::new("record_service")
                                    .with("service", record.service())
                                    .render(locale),
                            );
                        }
                        let settings = record.parameters();
                        egui::Grid::new("record-parameters")
                            .num_columns(2)
                            .min_row_height(20.0)
                            .spacing([20.0, 6.0])
                            .show(ui, |ui| {
                                caption(ui, locale.text("record_type"));
                                ui.label("TOTP");
                                ui.end_row();
                                caption(ui, locale.text("parameters"));
                                ui.label(otp_parameters(settings, locale).as_ref());
                                ui.end_row();
                            });
                        ui.horizontal_wrapped(|ui| {
                            let spacing = ui.spacing_mut();
                            spacing.item_spacing.x = 8.0;
                            spacing.button_padding = egui::vec2(9.0, 7.0);
                            spacing.icon_spacing = 8.0;
                            if copy_code_button(ui, locale.text("copy_code")) {
                                action = Some(RecordAction::Copy);
                            }
                            if icon_button(
                                ui,
                                ActionIcon::Edit,
                                locale.text("edit_record"),
                                IconButtonStyle::Standard,
                            ) {
                                action = Some(RecordAction::Edit);
                            }
                            if icon_button(
                                ui,
                                ActionIcon::Delete,
                                locale.text("delete"),
                                IconButtonStyle::Destructive,
                            ) {
                                action = Some(RecordAction::Remove);
                            }
                        });
                    });
                });
            match action {
                Some(RecordAction::Copy) => self.copy_from_main(ui.ctx(), self.selected),
                Some(RecordAction::Edit) => self.set_dialog(Dialog::Record(Box::new(
                    RecordDraft::edit(self.selected, &records[self.selected]),
                ))),
                Some(RecordAction::Remove) => self.set_dialog(Dialog::Remove(self.selected)),
                Some(RecordAction::Move { from, to }) => {
                    if let Err(message) = self.move_record(from, to) {
                        self.flash = Some((message, true));
                    }
                }
                None => {}
            }
        });
        if self.preferences.record_order != order_before {
            self.close_quick();
            self.save_preferences();
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        heading(ui, locale.text("settings"));
        ui.add_space(4.0);
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            bar_width: 8.0,
            bar_inner_margin: 12.0,
            bar_outer_margin: 8.0,
            foreground_color: true,
            ..egui::style::ScrollStyle::solid()
        };
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let old = self.preferences.appearance;
                surface(ui).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(locale.text("application"))
                            .size(17.0)
                            .strong(),
                    );
                    ui.separator();
                    self.hotkey_setting(ui);
                    if let Some(message) = self.platform.hotkey_error() {
                        caption(ui, message.render(locale));
                        if ui.button(locale.text("find_and_copy")).clicked() {
                            self.open_quick(ui.ctx());
                        }
                    }
                    let current = if self.preferences.language == AUTO_LANGUAGE {
                        AUTO_LANGUAGE
                    } else {
                        locale.code()
                    };
                    let mut selected = current;
                    let auto = locale.text("language_auto");
                    setting_row(ui, locale.text("language"), |ui| {
                        egui::ComboBox::from_id_salt("language")
                            .selected_text(if current == AUTO_LANGUAGE {
                                auto
                            } else {
                                locale.name()
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut selected, AUTO_LANGUAGE, auto);
                                for language in Locale::available() {
                                    ui.selectable_value(
                                        &mut selected,
                                        language.code(),
                                        language.name(),
                                    );
                                }
                            });
                    });
                    if selected != current {
                        self.set_language(ui.ctx(), selected);
                    }
                    setting_row(ui, locale.text("theme"), |ui| {
                        for theme in [Appearance::Dark, Appearance::Light, Appearance::System] {
                            if ui
                                .add(Button::selectable(
                                    self.preferences.appearance == theme,
                                    theme.label(locale),
                                ))
                                .clicked()
                            {
                                self.preferences.appearance = theme;
                            }
                        }
                    });
                });
                if old != self.preferences.appearance {
                    self.preferences.appearance.apply(ui.ctx());
                    ui.ctx().request_repaint_of(quick_id());
                    ui.ctx().request_repaint_of(dialog_id());
                    self.save_preferences();
                }
                surface(ui).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(locale.text("vault")).size(17.0).strong());
                    ui.separator();
                    if let Some(path) = &self.path {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(RichText::new(file_label(path)).strong());
                            caption(ui, display_path(path));
                        });
                    }
                    if let Some(vault) = self.vault.as_mut() {
                        let old = vault.access_mode();
                        let mut mode = old;
                        let label = |value| match value {
                            AccessMode::Session => locale.text("access_session"),
                            AccessMode::EveryRequest => locale.text("access_every_request"),
                        };
                        setting_row(ui, locale.text("access_mode"), |ui| {
                            egui::ComboBox::from_id_salt("access")
                                .width(230.0)
                                .selected_text(label(old))
                                .show_ui(ui, |ui| {
                                    for item in [AccessMode::Session, AccessMode::EveryRequest] {
                                        ui.selectable_value(&mut mode, item, label(item));
                                    }
                                });
                        });
                        if mode != old {
                            match vault.set_access_mode(mode) {
                                Ok(()) => self.close_quick(),
                                Err(error) => self.flash = Some((error.into(), true)),
                            }
                        }
                    }
                    #[cfg(windows)]
                    if self.vault.is_some() {
                        self.hello_setting(ui);
                    }
                    ui.horizontal_wrapped(|ui| {
                        if self.vault.is_some() {
                            if ui.button(locale.text("change_master_password")).clicked() {
                                self.set_dialog(Dialog::Password {
                                    current: PasswordEntry::default(),
                                    new: PasswordEntry::default(),
                                    repeat: PasswordEntry::default(),
                                    keep_hello: self.hello_configured(self.path.as_deref()),
                                });
                            }
                            if ui.button(locale.text("save_backup")).clicked() {
                                self.backup();
                            }
                        }
                        if ui.button(locale.text("open_backup")).clicked() {
                            self.pick_open();
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(locale.text("about")).clicked() {
                            self.open_about(ui.ctx());
                        }
                    });
                });
            });
    }

    #[cfg(windows)]
    fn hello_setting(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        let configured = self.hello_configured(self.path.as_deref());
        let mut enabled = configured;
        let legacy = configured
            && self
                .path
                .as_deref()
                .and_then(|path| system_unlock::Binding::load(path).ok().flatten())
                .is_some_and(|binding| binding.needs_upgrade());
        setting_row(ui, locale.text("hello_unlock"), |ui| {
            let can_change = !self.busy() && (configured || system_unlock::available());
            if checkbox(ui, &mut enabled, None, can_change).changed() {
                if enabled {
                    self.set_dialog(Dialog::EnableHello(PasswordEntry::default()));
                } else {
                    self.disable_hello();
                }
            }
        });
        if system_unlock::available() {
            caption(ui, locale.text("hello_description"));
            if legacy {
                caption(ui, locale.text("hello_legacy"));
                if ui
                    .add_enabled(!self.busy(), Button::new(locale.text("hello_reconfigure")))
                    .clicked()
                {
                    self.set_dialog(Dialog::EnableHello(PasswordEntry::default()));
                }
            }
        } else {
            caption(ui, locale.text("hello_windows_settings"));
        }
    }

    fn hotkey_setting(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        let capture = self.platform.hotkey_capture_text();
        setting_row(ui, locale.text("global_shortcut"), |ui| {
            let label = match capture.as_deref() {
                Some("") => locale.text("shortcut_press"),
                Some(binding) => binding,
                None => self.preferences.hotkey.as_str(),
            };
            let field = ui.add_sized([144.0, 36.0], Button::selectable(capture.is_some(), label));
            if field.clicked() {
                self.hotkey_capture_error = None;
                if capture.is_some() {
                    self.platform.cancel_hotkey_capture();
                } else if let Err(error) = self.platform.start_hotkey_capture() {
                    self.hotkey_capture_error = Some(error);
                }
                ui.ctx().request_repaint();
            } else if capture.is_some()
                && ui.input(|input| input.pointer.any_pressed())
                && !field.contains_pointer()
            {
                self.platform.cancel_hotkey_capture();
            }
        });
        if capture.is_some() {
            caption(ui, locale.text("shortcut_hint"));
        }
        if let Some(message) = &self.hotkey_capture_error {
            error(ui, message, locale);
        }
    }

    pub fn about_viewport(&self, root: &egui::Context) -> Option<(egui::ViewportBuilder, bool)> {
        let locale = self.locale();
        let frame = self.about_frame.as_ref()?;
        Some((
            window::child_viewport(
                root,
                about_id(),
                &format!("TockPaste · {}", locale.text("about")),
                [480.0, 286.0],
            )
            .with_taskbar(true),
            frame.is_shown(),
        ))
    }

    pub fn paint_about(&mut self, ctx: &egui::Context, class: egui::ViewportClass) -> bool {
        let locale = self.locale();
        let Some(frame) = &mut self.about_frame else {
            return false;
        };
        let native = class != egui::ViewportClass::Embedded;
        let key_close = ctx.input(|input| {
            input.key_pressed(egui::Key::Escape) || input.key_pressed(egui::Key::Enter)
        });
        let close = if key_close
            || (native && ctx.input(|input| input.viewport().close_requested()))
        {
            true
        } else if native {
            frame.child(ctx, &format!("TockPaste · {}", locale.text("about")), None);
            let title_close =
                window::title_bar(ctx, locale, locale.text("about"), false, true, |_| {});
            let button_close = egui::TopBottomPanel::bottom("about-actions")
                .frame(
                    Frame::new()
                        .fill(window::background(ctx.style().visuals.dark_mode))
                        .inner_margin(Margin::symmetric(window::GUTTER, 12)),
                )
                .show(ctx, |ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        primary(ui, locale.text("close")).clicked()
                    })
                    .inner
                })
                .inner;
            egui::CentralPanel::default()
                .frame(
                    Frame::central_panel(&ctx.style()).inner_margin(Margin::same(window::GUTTER)),
                )
                .show(ctx, |ui| about_content(ui, locale));
            title_close || button_close
        } else {
            let modal = egui::Modal::new(egui::Id::new("about-embedded")).show(ctx, |ui| {
                about_content(ui, locale);
                primary(ui, locale.text("close")).clicked()
            });
            modal.inner || modal.should_close()
        };
        if close {
            self.about_frame = None;
            if native {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
            self.platform.repaint_main(ctx);
        }
        !close
    }

    pub fn render_dialog(&mut self, root: &egui::Context) {
        let locale = self.locale();
        #[cfg(windows)]
        if std::mem::take(&mut self.try_dialog_hello) {
            let request = match self.dialog.as_ref() {
                Some(Dialog::Unlock(_)) => self.path.clone().map(|path| (JobKind::Unlock, path)),
                Some(Dialog::Open { path, .. }) => Some((JobKind::Switch, path.clone())),
                _ => None,
            };
            if let Some((kind, path)) = request
                && self.hello_configured(Some(&path))
            {
                self.hello_unlock(root, kind, path);
            }
        }
        if self.hello_pending(false) {
            return;
        }
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let (heading, size) = match &dialog {
            Dialog::Unlock(_) => (locale.text("unlock_vault"), [608.0, 350.0]),
            Dialog::Open { .. } => (locale.text("open_vault"), [608.0, 380.0]),
            Dialog::Create { .. } => (locale.text("create_vault"), [644.0, 482.0]),
            Dialog::Record(draft) if draft.edit_index.is_some() => {
                (locale.text("edit_record"), [662.0, 652.0])
            }
            Dialog::Record(draft) if draft.preview.is_some() || draft.qr.has_results() => {
                (locale.text("review_import"), [662.0, 652.0])
            }
            Dialog::Record(_) => (locale.text("add_record"), [662.0, 652.0]),
            Dialog::Remove(_) => (locale.text("delete_record_question"), [584.0, 312.0]),
            Dialog::Password { .. } => (locale.text("change_master_password"), [644.0, 566.0]),
            #[cfg(windows)]
            Dialog::EnableHello(_) => (locale.text("hello_setup"), [608.0, 376.0]),
        };
        let title = format!("TockPaste · {heading}");
        let mut closed = false;
        root.show_viewport_immediate(
            dialog_id(),
            window::child_viewport(root, dialog_id(), &title, size),
            |ctx, class| {
                let busy = self.busy();
                if class != egui::ViewportClass::Embedded {
                    self.dialog_frame.child(ctx, &title, Some(&self.root_frame));
                    if ctx.input(|input| input.viewport().close_requested()) {
                        if busy {
                            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                        } else {
                            closed = true;
                            return;
                        }
                    }
                    if window::title_bar(ctx, locale, "TockPaste", false, !busy, |_| {}) {
                        closed = true;
                        return;
                    }
                    let (submit, cancel) = egui::TopBottomPanel::bottom("dialog-actions")
                        .frame(
                            Frame::new()
                                .fill(window::background(ctx.style().visuals.dark_mode))
                                .inner_margin(Margin::symmetric(window::GUTTER, 12)),
                        )
                        .show(ctx, |ui| self.dialog_actions(ui, &dialog, busy))
                        .inner;
                    let entered = egui::CentralPanel::default()
                        .frame(
                            Frame::central_panel(&ctx.style())
                                .inner_margin(Margin::same(window::GUTTER)),
                        )
                        .show(ctx, |ui| self.dialog_form(ui, &mut dialog, heading, busy))
                        .inner;
                    closed = !busy
                        && (cancel
                            || ctx.input(|input| input.key_pressed(egui::Key::Escape))
                            || ((submit || entered) && self.submit_dialog(ctx, &mut dialog)));
                } else {
                    let result =
                        egui::Modal::new(egui::Id::new("dialog-embedded")).show(ctx, |ui| {
                            ui.set_width(size[0].min(ctx.content_rect().width() - 48.0).max(0.0));
                            ui.push_id("form", |ui| {
                                let entered = self.dialog_form(ui, &mut dialog, heading, busy);
                                let (submit, cancel) = self.dialog_actions(ui, &dialog, busy);
                                closed = !busy
                                    && (cancel
                                        || ((submit || entered)
                                            && self.submit_dialog(ctx, &mut dialog)));
                            });
                        });
                    closed |= !busy && result.should_close();
                }
            },
        );
        if closed {
            self.dialog_error = None;
            root.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        } else {
            self.dialog = Some(dialog);
        }
    }

    fn dialog_actions(&self, ui: &mut Ui, dialog: &Dialog, busy: bool) -> (bool, bool) {
        let locale = self.locale();
        if let Some(message) = &self.dialog_error {
            error(ui, message, locale);
        }
        let qr_import = match dialog {
            Dialog::Record(draft)
                if draft.preview.is_none() && draft.source == ImportSource::Qr =>
            {
                Some(&draft.qr)
            }
            _ => None,
        };
        let label = match dialog {
            Dialog::Unlock(_) => locale.text("unlock"),
            Dialog::Open { .. } => locale.text("open"),
            Dialog::Create { .. } => locale.text("create"),
            Dialog::Remove(_) => locale.text("delete"),
            Dialog::Password { .. } => locale.text("change_password"),
            #[cfg(windows)]
            Dialog::EnableHello(_) => locale.text("continue"),
            Dialog::Record(draft)
                if draft.preview.is_none() && draft.source == ImportSource::Link =>
            {
                locale.text("review")
            }
            _ if qr_import.is_some() => locale.text("import"),
            _ => locale.text("save"),
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let action = if matches!(dialog, Dialog::Remove(_)) {
                Button::new(RichText::new(label).color(ui.visuals().error_fg_color))
            } else {
                primary_button(ui, label)
            };
            let submit = ui
                .add_enabled(!busy && qr_import.is_none_or(|qr| qr.ready()), action)
                .clicked();
            let cancel = ui
                .add_enabled(!busy, Button::new(locale.text("cancel")))
                .clicked();
            if busy {
                busy_spinner(ui);
            }
            (submit, cancel)
        })
        .inner
    }

    fn dialog_form(&mut self, ui: &mut Ui, dialog: &mut Dialog, title: &str, busy: bool) -> bool {
        let locale = self.locale();
        heading(ui, title);
        ui.add_space(4.0);
        if let Dialog::Record(draft) = dialog
            && draft.preview.is_none()
        {
            ui.add_enabled_ui(!busy, |ui| self.record_source(ui, draft));
            ui.add_space(4.0);
            if draft.source == ImportSource::Qr {
                ui.add_enabled_ui(!busy, |ui| self.qr_fields(ui, draft));
                return false;
            }
        }
        ScrollArea::vertical()
            .id_salt("fields")
            .max_height(ui.available_height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_enabled_ui(!busy, |ui| match dialog {
                    Dialog::Unlock(field) => {
                        if let Some(path) = self.path.as_deref() {
                            caption(ui, file_label(path));
                        }
                        password(
                            ui,
                            field,
                            locale.text("master_password"),
                            &mut self.focus_dialog,
                            locale,
                        )
                    }
                    Dialog::Open {
                        path,
                        password: field,
                    } => {
                        caption(ui, file_label(path));
                        if self.vault.is_some() {
                            caption(ui, locale.text("open_vault_hint"));
                        }
                        password(
                            ui,
                            field,
                            locale.text("master_password"),
                            &mut self.focus_dialog,
                            locale,
                        )
                    }
                    Dialog::Create {
                        path,
                        password: field,
                        repeat,
                    } => {
                        caption(ui, file_label(path));
                        caption(ui, locale.text("create_vault_hint"));
                        password(
                            ui,
                            field,
                            locale.text("master_password"),
                            &mut self.focus_dialog,
                            locale,
                        );
                        password(
                            ui,
                            repeat,
                            locale.text("repeat_password"),
                            &mut false,
                            locale,
                        )
                    }
                    Dialog::Record(draft) => self.record_fields(ui, draft),
                    Dialog::Remove(index) => {
                        if let Some(record) = self
                            .vault
                            .as_ref()
                            .and_then(|vault| vault.records().get(*index))
                        {
                            ui.label(format!("{} · {}", record.display_name(), record.account()));
                            caption(ui, locale.text("delete_record_hint"));
                        }
                        false
                    }
                    Dialog::Password {
                        current,
                        new,
                        repeat,
                        keep_hello,
                    } => {
                        password(
                            ui,
                            current,
                            locale.text("current_password"),
                            &mut self.focus_dialog,
                            locale,
                        );
                        password(ui, new, locale.text("new_password"), &mut false, locale);
                        let enter = password(
                            ui,
                            repeat,
                            locale.text("repeat_new_password"),
                            &mut false,
                            locale,
                        );
                        if self.hello_configured(self.path.as_deref()) {
                            checkbox(ui, keep_hello, Some(locale.text("hello_keep")), true);
                        }
                        caption(ui, locale.text("change_password_hint"));
                        enter
                    }
                    #[cfg(windows)]
                    Dialog::EnableHello(field) => {
                        caption(ui, locale.text("hello_setup_hint"));
                        password(
                            ui,
                            field,
                            locale.text("master_password"),
                            &mut self.focus_dialog,
                            locale,
                        )
                    }
                })
                .inner
            })
            .inner
    }

    fn submit_dialog(&mut self, ctx: &egui::Context, dialog: &mut Dialog) -> bool {
        let result = match dialog {
            Dialog::Unlock(field) => {
                if field.value.is_empty() {
                    Err(Message::new("enter_password"))
                } else {
                    self.unlock(ctx, std::mem::take(field).value);
                    Ok(false)
                }
            }
            Dialog::Open {
                path,
                password: field,
            } => {
                if field.value.is_empty() {
                    Err(Message::new("enter_password"))
                } else {
                    self.switch(ctx, path.clone(), std::mem::take(field).value);
                    Ok(false)
                }
            }
            Dialog::Create {
                path,
                password: field,
                repeat,
            } => check_password_pair(field, repeat).map(|()| {
                *repeat = PasswordEntry::default();
                self.create(ctx, path.clone(), std::mem::take(field).value);
                false
            }),
            Dialog::Password {
                current,
                new,
                repeat,
                keep_hello,
            } => {
                if current.value.is_empty() {
                    Err(Message::new("enter_current_password"))
                } else {
                    check_password_pair(new, repeat).map(|()| {
                        *repeat = PasswordEntry::default();
                        self.rotate_password(
                            ctx,
                            std::mem::take(current).value,
                            std::mem::take(new).value,
                            *keep_hello,
                        );
                        false
                    })
                }
            }
            #[cfg(windows)]
            Dialog::EnableHello(field) => {
                if field.value.is_empty() {
                    Err(Message::new("enter_password"))
                } else {
                    self.enable_hello(ctx, std::mem::take(field).value);
                    Ok(false)
                }
            }
            Dialog::Remove(index) => self.remove(*index).map(|()| true),
            Dialog::Record(draft)
                if draft.preview.is_none() && draft.source == ImportSource::Link =>
            {
                Record::from_uri(&draft.input)
                    .map_err(Message::from)
                    .map(|record| {
                        draft.load_record(record);
                        self.dialog_error = None;
                        false
                    })
            }
            Dialog::Record(draft)
                if draft.preview.is_none() && draft.source == ImportSource::Qr =>
            {
                if draft.qr.ready() {
                    self.save_import(&draft.qr.records).map(|()| true)
                } else {
                    Ok(false)
                }
            }
            Dialog::Record(draft) => self.save_record(draft).map(|()| true),
        };
        match result {
            Ok(close) => close,
            Err(error) => {
                self.dialog_error = Some(error);
                false
            }
        }
    }

    fn qr_fields(&mut self, ui: &mut Ui, draft: &mut RecordDraft) {
        let locale = self.locale();
        ui.horizontal_wrapped(|ui| {
            if ui.button(locale.text("from_file")).clicked() {
                draft.qr.camera = None;
                if let Some(paths) = rfd::FileDialog::new()
                    .set_title(locale.text("qr_image_title"))
                    .add_filter(locale.text("qr_image_filter"), &["png", "jpg", "jpeg"])
                    .pick_files()
                {
                    self.dialog_error = None;
                    draft.qr.errors.clear();
                    for (index, path) in paths.iter().enumerate() {
                        if let Err(message) =
                            decode_qr_image(path).and_then(|codes| draft.qr.add_codes(&codes))
                        {
                            draft.qr.errors.push(
                                Message::new("qr_image_error")
                                    .with("index", index + 1)
                                    .with_detail(message),
                            );
                        }
                    }
                }
            }
            if camera::AVAILABLE {
                if draft.qr.camera.is_some() {
                    if ui.button(locale.text("camera_stop")).clicked() {
                        draft.qr.camera = None;
                        self.dialog_error = None;
                    }
                } else if ui.button(locale.text("from_camera")).clicked() {
                    self.dialog_error = None;
                    draft.qr.errors.clear();
                    match CameraScan::start(ui.ctx()) {
                        Ok(camera) => draft.qr.camera = Some(camera),
                        Err(message) => self.dialog_error = Some(message),
                    }
                }
            }
        });
        let codes = if let Some(camera) = draft.qr.camera.as_mut() {
            let mut codes = camera.poll(ui.ctx());
            if camera.devices.len() > 1 {
                let mut selected = camera.selected;
                egui::ComboBox::from_id_salt("qr-camera-device")
                    .selected_text(&camera.devices[camera.selected])
                    .show_ui(ui, |ui| {
                        for (index, name) in camera.devices.iter().enumerate() {
                            ui.selectable_value(&mut selected, index, name);
                        }
                    });
                if selected != camera.selected {
                    camera.switch(selected);
                    draft.qr.errors.clear();
                    codes.clear();
                }
            }
            codes
        } else {
            Vec::new()
        };
        if draft.qr.add_camera_codes(&codes) {
            draft.qr.camera = None;
        }
        if let Some(record) = draft.qr.take_single_standard_record() {
            draft.qr = Default::default();
            draft.load_record(record);
            return;
        }
        if let Some(camera) = draft.qr.camera.as_ref() {
            if let Some(message) = &camera.error {
                error(ui, message, locale);
            } else if camera.preview.is_none() {
                ui.horizontal(|ui| {
                    busy_spinner(ui);
                    caption(ui, locale.text("camera_connecting"));
                });
            }
        }
        let texture = draft
            .qr
            .camera
            .as_ref()
            .and_then(|camera| camera.preview.as_ref());
        qr_preview(ui, &draft.qr, texture, locale);
    }

    fn record_source(&mut self, ui: &mut Ui, draft: &mut RecordDraft) {
        let locale = self.locale();
        ui.horizontal_wrapped(|ui| {
            for (source, label) in [
                (ImportSource::Manual, locale.text("record_source_manual")),
                (ImportSource::Link, locale.text("record_source_link")),
                (ImportSource::Qr, locale.text("record_source_qr")),
            ] {
                if ui
                    .add(Button::selectable(draft.source == source, label))
                    .clicked()
                    && draft.source != source
                {
                    draft.source = source;
                    draft.input = Zeroizing::default();
                    draft.qr = Default::default();
                    self.dialog_error = None;
                }
            }
        });
    }

    fn record_fields(&mut self, ui: &mut Ui, draft: &mut RecordDraft) -> bool {
        let locale = self.locale();
        if draft.preview.is_none() && draft.source == ImportSource::Link {
            return labeled_field(ui, locale.text("otpauth_link"), |ui| {
                sensitive_input(
                    ui,
                    &mut draft.input,
                    "otpauth://totp/…",
                    true,
                    f32::INFINITY,
                )
                .lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
            });
        }
        text_field(ui, locale.text("service"), &mut draft.service);
        text_field(ui, locale.text("account"), &mut draft.account);
        if draft.preview.is_none() {
            labeled_field(ui, locale.text("base32_secret"), |ui| {
                sensitive_input(ui, &mut draft.input, "", true, f32::INFINITY);
            });
        }
        ui.add_space(4.0);
        egui::CollapsingHeader::new(locale.text("record_advanced"))
            .default_open(draft.preview.is_some())
            .show(ui, |ui| {
                text_field(ui, locale.text("record_title"), &mut draft.title);
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("algorithm")
                        .selected_text(draft.parameters.algorithm.label())
                        .show_ui(ui, |ui| {
                            for algorithm in [Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512]
                            {
                                ui.selectable_value(
                                    &mut draft.parameters.algorithm,
                                    algorithm,
                                    algorithm.label(),
                                );
                            }
                        });
                    egui::ComboBox::from_id_salt("digits")
                        .selected_text(
                            Message::new("otp_digits")
                                .with("digits", draft.parameters.digits)
                                .render(locale)
                                .as_ref(),
                        )
                        .show_ui(ui, |ui| {
                            for digits in [6, 8] {
                                ui.selectable_value(
                                    &mut draft.parameters.digits,
                                    digits,
                                    digits.to_string(),
                                );
                            }
                        });
                    ui.add(
                        egui::DragValue::new(&mut draft.parameters.period)
                            .range(5..=300)
                            .suffix(locale.text("seconds_suffix")),
                    );
                });
            });
        false
    }

    fn quick_height(&self) -> f32 {
        if self
            .quick
            .as_ref()
            .is_some_and(|quick| quick.waiting.is_some())
        {
            96.0
        } else if self.path.is_none() {
            128.0
        } else if let Some(vault) = self.quick_vault() {
            let rows = vault.records().len().min(5) as f32;
            (2.0 * f32::from(INSET)
                + QUICK_SEARCH_HEIGHT
                + 2.0 * QUICK_SECTION_GAP
                + rows * ROW_HEIGHT
                + (rows - 1.0).max(0.0) * ROW_GAP
                + 4.0)
                .max(116.0)
                + QUICK_FOOTER_HEIGHT
        } else {
            212.0
                + if self
                    .quick
                    .as_ref()
                    .is_some_and(|quick| quick.error.is_some())
                {
                    40.0
                } else {
                    0.0
                }
        }
    }

    pub fn quick_viewport(&self, root: &egui::Context) -> Option<egui::ViewportBuilder> {
        let locale = self.locale();
        self.quick.as_ref()?;
        Some(
            window::child_viewport(
                root,
                quick_id(),
                &format!("TockPaste · {}", locale.text("quick_panel")),
                [500.0, self.quick_height()],
            )
            .with_always_on_top(),
        )
    }

    pub fn paint_quick(&mut self, ctx: &egui::Context, class: egui::ViewportClass) -> bool {
        let locale = self.locale();
        let native = class != egui::ViewportClass::Embedded;
        let height = self.quick_height();
        if self.quick_busy() {
            self.finish_job(ctx);
        }
        if native && ctx.input(|input| input.viewport().close_requested()) {
            self.close_quick();
        }
        if self.quick.is_some() {
            #[cfg(windows)]
            let owner_ready = !native || self.quick_frame.is_shown();
            if native {
                self.quick_frame.child(
                    ctx,
                    &format!("TockPaste · {}", locale.text("quick_panel")),
                    None,
                );
            }
            #[cfg(windows)]
            let starting_hello = self.try_quick_hello(ctx, owner_ready);
            #[cfg(not(windows))]
            let starting_hello = false;
            if starting_hello || self.hello_pending(true) {
                if native {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.centered_and_justified(busy_spinner);
                    });
                }
            } else if native {
                egui::CentralPanel::default()
                    .frame(Frame::central_panel(&ctx.style()).inner_margin(Margin::same(INSET)))
                    .show(ctx, |ui| self.quick_content(ui));
            } else {
                let outcome = egui::Modal::new(egui::Id::new("quick-embedded")).show(ctx, |ui| {
                    ui.set_width(395.0);
                    self.quick_content(ui);
                });
                if outcome.should_close() {
                    self.close_quick();
                }
            }
        }
        if self.quick.is_none() {
            if native {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
            self.platform.repaint_main(ctx);
        } else if self.quick_height() != height {
            self.platform.repaint_main(ctx);
            ctx.request_repaint();
        }
        self.quick.is_some()
    }

    #[cfg(windows)]
    fn try_quick_hello(&mut self, ctx: &egui::Context, owner_ready: bool) -> bool {
        let Some(quick) = self.quick.as_ref() else {
            return false;
        };
        if !quick.try_hello || self.quick_vault().is_some() {
            return false;
        }
        let path = self
            .path
            .clone()
            .filter(|path| self.hello_configured(Some(path)));
        if path.is_some() && (!owner_ready || self.busy()) {
            ctx.request_repaint_after(Duration::from_millis(50));
            return true;
        }
        self.quick.as_mut().expect("quick shown").try_hello = false;
        if let Some(path) = path {
            self.hello_unlock(ctx, JobKind::Quick, path);
        }
        false
    }

    fn quick_content(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.close_quick();
            return;
        }
        let main_focus = self.main_focus(ui.ctx());
        let Some(quick) = &mut self.quick else { return };
        let (dismiss, waiting) = ui.input(|input| {
            quick.dismiss_on_focus_change(
                input.viewport().focused.unwrap_or(input.focused),
                &input.events,
                main_focus,
                Instant::now(),
            )
        });
        if dismiss {
            self.close_quick();
            return;
        }
        if waiting {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if self.path.is_none() {
            caption(ui, locale.text("quick_needs_vault"));
            if primary(ui, locale.text("open_app")).clicked() {
                self.show_root(ui.ctx());
                self.close_quick();
            }
            return;
        }
        if self.quick_vault().is_none() {
            let busy = self.busy();
            let quick = self.quick.as_mut().expect("quick shown");
            ui.horizontal(|ui| {
                window::app_mark(ui, 36.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(
                        RichText::new(locale.text("quick_unlock"))
                            .size(18.0)
                            .strong(),
                    );
                    if let Some(path) = &self.path {
                        caption(ui, file_label(path));
                    }
                });
            });
            let enter = ui
                .add_enabled_ui(!busy, |ui| {
                    password(
                        ui,
                        &mut quick.password,
                        locale.text("master_password"),
                        &mut quick.focus_field,
                        locale,
                    )
                })
                .inner;
            if let Some(message) = &quick.error {
                error(ui, message, locale);
            }
            ui.separator();
            let submit = ui
                .horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let clicked = ui
                            .add_enabled(
                                !busy && !quick.password.value.is_empty(),
                                primary_button(ui, locale.text("unlock")),
                            )
                            .clicked();
                        if busy {
                            busy_spinner(ui);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            caption(ui, locale.text("quick_close_hint"));
                        });
                        clicked
                    })
                    .inner
                })
                .inner;
            if (enter || submit) && !busy && !quick.password.value.is_empty() {
                self.quick_unlock(ui.ctx());
            }
            return;
        }
        if !waiting && self.copy_requested_record(ui.ctx()) {
            ui.ctx().request_repaint();
            return;
        }
        if let Some(wait) = self.quick.as_ref().and_then(|quick| quick.waiting) {
            let now = unix_time().unwrap_or(0);
            if Instant::now() >= wait.expires_at {
                if let Some(quick) = &mut self.quick {
                    quick.waiting = None;
                    quick.error = Some(Message::new("fresh_code_timeout"));
                }
            } else if now >= wait.ready_at && !waiting {
                self.copy_record(ui.ctx(), wait.index);
                return;
            } else {
                busy_spinner(ui);
                caption(
                    ui,
                    Message::new("waiting_for_code")
                        .with("seconds", wait.ready_at.saturating_sub(now))
                        .render(locale),
                );
                ui.ctx().request_repaint_after(Duration::from_millis(100));
                return;
            }
        }
        let Some(mut quick) = self.quick.take() else {
            return;
        };
        ui.spacing_mut().item_spacing.y = QUICK_SECTION_GAP;
        let keys = ui.input_mut(|input| take_quick_keys(&mut input.events));
        let search = quick_search(ui, &mut quick.query, locale);
        if std::mem::take(&mut quick.focus_field) {
            search.request_focus();
        }
        if search.changed() {
            quick.selected = 0;
        }
        let vault = quick
            .session
            .as_ref()
            .or(self.vault.as_ref())
            .expect("quick vault checked");
        let records = vault.records();
        quick
            .record_filter
            .update(records, self.preferences.record_order, &quick.query);
        let rows = &quick.record_filter.indices;
        let chosen = apply_quick_keys(&mut quick.selected, rows.len(), &keys);
        let mut choice = chosen.and_then(|selected| rows.get(selected).copied());
        if let Some(message) = &quick.error {
            error(ui, message, locale);
        }
        let max_height = (ui.available_height() - QUICK_FOOTER_HEIGHT - QUICK_SECTION_GAP).max(0.0);
        ui.scope(|ui| {
            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                bar_width: 5.0,
                bar_inner_margin: 8.0,
                ..egui::style::ScrollStyle::solid()
            };
            let visuals = ui.visuals_mut();
            let fill = window::background(visuals.dark_mode);
            let muted = visuals.weak_text_color();
            visuals.extreme_bg_color = Color32::TRANSPARENT;
            visuals.widgets.inactive.bg_fill = fill.lerp_to_gamma(muted, 0.42);
            visuals.widgets.hovered.bg_fill = fill.lerp_to_gamma(muted, 0.65);
            visuals.widgets.active.bg_fill = muted;
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            ScrollArea::vertical()
                .max_height(max_height)
                .min_scrolled_height(0.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if rows.is_empty() {
                        caption(
                            ui,
                            if records.is_empty() {
                                locale.text("quick_no_records")
                            } else {
                                locale.text("no_matches")
                            },
                        );
                        return;
                    }
                    let clock = RecordClock::for_rows(ui, locale);
                    let layout = RecordRows::allocate(ui, rows.len());
                    if !keys.is_empty() {
                        ui.scroll_to_rect(layout.rect(quick.selected), None);
                    }
                    for position in layout.visible.clone() {
                        let index = rows[position];
                        let response = record_row(
                            ui,
                            layout.rect(position),
                            layout.id.with(index),
                            &records[index],
                            position == quick.selected,
                            clock,
                        );
                        if response.clicked() {
                            choice = Some(index);
                        }
                    }
                });
        });
        let (copy, close) = quick_controls(ui, !rows.is_empty(), locale);
        if copy.clicked() {
            choice = rows.get(quick.selected).copied();
        }
        self.quick = Some(quick);
        if close.clicked() || (close.has_focus() && keys.contains(&egui::Key::Enter)) {
            self.close_quick();
        } else if let Some(index) = choice
            && !waiting
        {
            self.copy_record(ui.ctx(), index);
        }
    }
}

fn take_quick_keys(events: &mut Vec<egui::Event>) -> Vec<egui::Key> {
    let mut keys = Vec::new();
    events.retain(|event| {
        if let egui::Event::Key {
            key: key @ (egui::Key::ArrowUp | egui::Key::ArrowDown | egui::Key::Enter),
            pressed: true,
            modifiers: egui::Modifiers::NONE,
            ..
        } = event
        {
            keys.push(*key);
            false
        } else {
            true
        }
    });
    keys
}

fn apply_quick_keys(selected: &mut usize, count: usize, keys: &[egui::Key]) -> Option<usize> {
    let last = count.saturating_sub(1);
    *selected = (*selected).min(last);
    for key in keys {
        match key {
            egui::Key::ArrowUp => *selected = selected.saturating_sub(1),
            egui::Key::ArrowDown => *selected = (*selected + 1).min(last),
            egui::Key::Enter => return (count > 0).then_some(*selected),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod qr_tests {
    use super::*;

    #[test]
    fn camera_preview_and_error_fit_above_the_dialog_footer() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "test-camera",
            egui::ColorImage::filled([1280, 720], Color32::BLACK),
            egui::TextureOptions::LINEAR,
        );
        let mut qr = QrImport::default();
        let message = "Версия экспорта Google Authenticator 3 не поддерживается";
        qr.errors
            .push(Message::new("migration_version").with("version", 3));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(440.0, 210.0));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("actions")
                    .exact_height(50.0)
                    .show(ctx, |ui| {
                        ui.label("Импортировать");
                    });
                egui::CentralPanel::default().show(ctx, |ui| {
                    qr_preview(ui, &qr, Some(&texture), Locale::from_code("ru"))
                });
            },
        );
        let error = output.shapes.iter().find(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == message)
        }).unwrap();
        assert!(
            error
                .clip_rect
                .expand(1.0)
                .contains_rect(error.shape.visual_bounding_rect())
        );
        let preview = output.shapes.iter().find(|clipped| {
            matches!(&clipped.shape, egui::Shape::Rect(rect) if rect.fill_texture_id() == texture.id())
        }).unwrap();
        let bounds = preview.shape.visual_bounding_rect();
        assert!(preview.clip_rect.expand(1.0).contains_rect(bounds));
        assert!((bounds.center().x - screen.center().x).abs() <= 1.0);
        assert!(error.shape.visual_bounding_rect().bottom() < bounds.top());
        assert!(bounds.bottom() <= screen.bottom() - 50.0);
    }
}

#[cfg(test)]
mod quick_tests {
    use super::*;
    use crate::app::{MainFocus, Quick};
    use egui::{Event, Key, Modifiers};

    fn sample_record(service: &str) -> Record {
        Record::from_base32(
            service,
            "test@example.com",
            "",
            "JBSWY3DPEHPK3PXP",
            tockpaste_core::Parameters::default(),
        )
        .unwrap()
    }

    #[test]
    fn alphabetical_view_leaves_manual_order_intact() {
        let records = [
            sample_record("Zulu"),
            sample_record("Енот"),
            sample_record("alpha"),
            sample_record("Ёлка"),
        ];
        let manual = visible_records(&records, RecordOrder::Manual, "");
        assert_eq!(manual, vec![0, 1, 2, 3]);
        assert_eq!(
            visible_records(&records, RecordOrder::Alphabetical, ""),
            vec![2, 0, 3, 1]
        );
        assert_eq!(visible_records(&records, RecordOrder::Manual, ""), manual);
        assert_eq!(
            visible_records(&records, RecordOrder::Alphabetical, "alpha"),
            vec![2]
        );
    }

    #[test]
    fn record_list_scrolls_to_an_offscreen_selection() {
        let ctx = egui::Context::default();
        let selected = 999;
        for scroll_to_selection in [true, false] {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.spacing_mut().item_spacing.y = ROW_GAP;
                    record_scroll_area()
                        .max_height(3.0 * ROW_HEIGHT)
                        .show(ui, |ui| {
                            let rows = RecordRows::allocate(ui, 1_000);
                            assert!(rows.visible.len() <= 6);
                            if scroll_to_selection {
                                assert!(!rows.visible.contains(&selected));
                                ui.scroll_to_rect(rows.rect(selected), None);
                            } else {
                                assert!(rows.visible.contains(&selected));
                            }
                        });
                });
            });
        }
    }

    #[test]
    fn both_record_row_layouts_show_the_countdown_across_code_renewal() {
        let record = Record::from_base32(
            "Example",
            "test@example.com",
            "",
            "JBSWY3DPEHPK3PXP",
            tockpaste_core::Parameters {
                period: 45,
                ..Default::default()
            },
        )
        .unwrap();
        let ctx = egui::Context::default();
        for (now, locale, label) in [(44, "ru", "1с"), (45, "ru", "45с"), (45, "en", "45s")] {
            let clock = RecordClock {
                unix_seconds: Some(now),
                locale: Locale::from_code(locale),
            };
            let frame = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rows = RecordRows::allocate(ui, 1);
                    record_row(ui, rows.rect(0), rows.id.with(0), &record, true, clock);
                    let mut selected = 0;
                    manual_records(
                        ui,
                        std::slice::from_ref(&record),
                        &[0],
                        &mut selected,
                        clock,
                    );
                });
            });
            assert_eq!(
                frame
                    .shapes
                    .iter()
                    .filter(|shape| matches!(&shape.shape, egui::epaint::Shape::Text(text) if text.galley.text() == label))
                    .count(),
                2
            );
        }
    }

    #[test]
    fn only_the_grip_drags_and_nearby_records_slide_into_place() {
        let ctx = egui::Context::default();
        let records = [
            sample_record("First"),
            sample_record("Second"),
            sample_record("Third"),
        ];
        let mut selected = 0;
        let mut time = 0.0;
        let mut render = |events: Vec<Event>| {
            time += 0.025;
            let mut first = egui::Rect::NOTHING;
            let mut result = None;
            let frame = ctx.run(
                egui::RawInput {
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.spacing_mut().item_spacing.y = ROW_GAP;
                        first = egui::Rect::from_min_size(
                            ui.next_widget_position(),
                            egui::vec2(ui.available_width(), ROW_HEIGHT),
                        );
                        result = manual_records(
                            ui,
                            &records,
                            &[0, 1, 2],
                            &mut selected,
                            RecordClock {
                                unix_seconds: Some(0),
                                locale: Locale::from_code("ru"),
                            },
                        );
                    });
                },
            );
            let second_text = frame
                .shapes
                .iter()
                .find_map(|shape| {
                    if let egui::epaint::Shape::Text(text) = &shape.shape
                        && text.galley.text() == "Second"
                    {
                        return Some(text.pos.y);
                    }
                    None
                })
                .unwrap();
            (first, result, second_text)
        };
        let (first, _, initial_y) = render(Vec::new());
        let body = first.center();
        let grip = grip_rect(first).center();
        let end = egui::pos2(body.x, first.bottom() + 2.0 * (ROW_HEIGHT + ROW_GAP) - 3.0);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(vec![Event::PointerMoved(body), button(body, true)]);
        render(vec![Event::PointerMoved(end)]);
        let (_, body_drop, stable_y) = render(vec![button(end, false)]);
        assert!(body_drop.is_none());
        assert_eq!(stable_y, initial_y);

        render(vec![Event::PointerMoved(grip), button(grip, true)]);
        render(vec![Event::PointerMoved(end)]);
        let (_, _, sliding_y) = render(Vec::new());
        assert!(sliding_y < initial_y && sliding_y > initial_y - ROW_HEIGHT - ROW_GAP);
        let (_, result, _) = render(vec![button(end, false)]);
        assert!(matches!(
            result,
            Some(RecordAction::Move { from: 0, to: 2 })
        ));
    }

    #[test]
    fn dragging_at_the_edges_scrolls_to_records_outside_the_viewport() {
        let records = (0..20)
            .map(|i| sample_record(&format!("Record {i}")))
            .collect::<Vec<_>>();
        let indices = (0..records.len()).collect::<Vec<_>>();
        let pitch = ROW_HEIGHT + ROW_GAP;

        for down in [true, false] {
            let ctx = egui::Context::default();
            let source = if down { 0 } else { records.len() - 2 };
            let mut selected = source;
            let mut time = 0.0;
            let mut initial_offset = Some(if down {
                0.0
            } else {
                pitch * records.len() as f32
            });
            let mut render = |events: Vec<Event>| {
                time += 0.025;
                let mut first = egui::Rect::NOTHING;
                let mut viewport = egui::Rect::NOTHING;
                let mut offset = 0.0;
                let mut action = None;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(420.0, 300.0),
                        )),
                        events,
                        time: Some(time),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.spacing_mut().item_spacing.y = ROW_GAP;
                            let mut scroll = record_scroll_area().max_height(3.0 * pitch);
                            if let Some(initial) = initial_offset.take() {
                                scroll = scroll.vertical_scroll_offset(initial);
                            }
                            let list = scroll.show(ui, |ui| {
                                first = egui::Rect::from_min_size(
                                    ui.next_widget_position(),
                                    egui::vec2(ui.available_width(), ROW_HEIGHT),
                                );
                                manual_records(
                                    ui,
                                    &records,
                                    &indices,
                                    &mut selected,
                                    RecordClock {
                                        unix_seconds: Some(0),
                                        locale: Locale::from_code("ru"),
                                    },
                                )
                            });
                            viewport = list.inner_rect;
                            offset = list.state.offset.y;
                            action = list.inner;
                        });
                    },
                );
                (first, viewport, offset, action)
            };

            render(Vec::new());
            let (first, viewport, before, _) = render(Vec::new());
            let start = grip_rect(first.translate(egui::vec2(0.0, source as f32 * pitch))).center();
            let end = egui::pos2(
                viewport.center().x,
                if down {
                    viewport.bottom() - 4.0
                } else {
                    viewport.top() + 4.0
                },
            );
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };

            render(vec![Event::PointerMoved(start), button(start, true)]);
            render(vec![Event::PointerMoved(end)]);
            for _ in 0..28 {
                render(Vec::new());
            }
            let (_, _, held, _) = render(Vec::new());
            assert!(if down { held - before } else { before - held } > 3.0 * pitch);

            let (_, _, released, action) = render(vec![button(end, false)]);
            assert_eq!(
                released, held,
                "scrolling stops when the button is released"
            );
            let Some(RecordAction::Move { from, to }) = action else {
                panic!("expected a drop after autoscrolling");
            };
            assert_eq!(from, source);
            assert!(if down {
                to > source + 3
            } else {
                to + 3 < source
            });
        }
    }

    #[test]
    fn switching_appearance_updates_the_window_and_input_palette() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        Appearance::Dark.apply(&ctx);
        let dark = &ctx.style().visuals;
        assert!(dark.dark_mode);
        assert_eq!(dark.panel_fill, window::background(true));
        assert_ne!(dark.extreme_bg_color, dark.panel_fill);
        Appearance::Light.apply(&ctx);
        let light = &ctx.style().visuals;
        assert!(!light.dark_mode);
        assert_eq!(light.panel_fill, window::background(false));
    }

    #[test]
    fn search_fields_center_the_hint_and_entered_text() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let search_hint = "Поиск записей";
        for (main_query, quick_query) in [("", ""), ("Сервис", "Аккаунт")] {
            let mut main = main_query.to_owned();
            let mut quick = quick_query.to_owned();
            let mut main_center = 0.0;
            let mut quick_center = 0.0;
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    main_center = ui
                        .add(input_field(&mut main).hint_text(search_hint))
                        .rect
                        .center()
                        .y;
                    quick_center = quick_search(ui, &mut quick, Locale::from_code("ru"))
                        .rect
                        .center()
                        .y;
                });
            });
            let labels = if main_query.is_empty() {
                [search_hint, "Поиск по сервису или аккаунту"]
            } else {
                [main_query, quick_query]
            };
            for (label, center) in labels.into_iter().zip([main_center, quick_center]) {
                let text = output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => Some(text),
                        _ => None,
                    })
                    .expect("search text should be drawn");
                let text_center = text.pos.y + text.galley.size().y / 2.0;
                assert!(
                    (text_center - center).abs() <= 0.5,
                    "{label}: text center {text_center}, field center {center}"
                );
            }
        }
    }

    #[test]
    fn labels_do_not_capture_text_selection_but_input_does() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut query = "Аккаунт".to_owned();
        let field_id = egui::Id::new("test-search");
        ctx.memory_mut(|memory| memory.request_focus(field_id));
        let output = ctx.run(
            egui::RawInput {
                events: vec![key_event(Key::A, Modifiers::COMMAND), Event::Copy],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(!ui.label("Записи").sense.senses_drag());
                    ui.add(input_field(&mut query).id(field_id));
                });
            },
        );
        assert!(
            output
                .platform_output
                .commands
                .contains(&egui::OutputCommand::CopyText(query))
        );
    }

    fn key_event(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn enter_uses_the_selection_at_its_position_in_the_key_sequence() {
        let mut events = vec![
            key_event(Key::ArrowDown, Modifiers::NONE),
            key_event(Key::ArrowDown, Modifiers::NONE),
            key_event(Key::Enter, Modifiers::NONE),
            key_event(Key::ArrowUp, Modifiers::NONE),
            key_event(Key::ArrowUp, Modifiers::SHIFT),
        ];
        let keys = take_quick_keys(&mut events);
        assert_eq!(events, vec![key_event(Key::ArrowUp, Modifiers::SHIFT)]);
        let mut selected = 0;
        assert_eq!(apply_quick_keys(&mut selected, 3, &keys), Some(2));
        assert_eq!(apply_quick_keys(&mut selected, 0, &[Key::Enter]), None);
        assert_eq!(
            apply_quick_keys(&mut selected, 1, &[Key::ArrowUp, Key::Enter]),
            Some(0)
        );
    }

    #[test]
    fn losing_focus_closes_the_panel_after_initial_activation() {
        let mut quick = Quick::default();
        assert!(!quick.lost_focus(false, &[Event::WindowFocused(false)]));
        assert!(!quick.lost_focus(true, &[Event::WindowFocused(true)]));
        assert!(quick.lost_focus(
            true,
            &[Event::WindowFocused(false), Event::WindowFocused(true)]
        ));
    }

    #[test]
    fn closing_the_main_window_can_restore_the_panel_without_dismissing_it() {
        let now = Instant::now();
        let mut quick = Quick::default();
        assert!(!quick.lost_focus(true, &[Event::WindowFocused(true)]));
        assert_eq!(
            quick.dismiss_on_focus_change(
                false,
                &[Event::WindowFocused(false)],
                MainFocus::Focused { pointer_down: true },
                now,
            ),
            (false, true),
        );
        assert_eq!(
            quick.dismiss_on_focus_change(
                false,
                &[],
                MainFocus::Focused { pointer_down: true },
                now + Duration::from_secs(1),
            ),
            (false, true),
        );
        quick.refocus();
        assert_eq!(
            quick.dismiss_on_focus_change(false, &[], MainFocus::Hidden, now),
            (false, false)
        );
        assert_eq!(
            quick.dismiss_on_focus_change(true, &[], MainFocus::Hidden, now),
            (false, false)
        );
        assert_eq!(
            quick.dismiss_on_focus_change(
                false,
                &[Event::WindowFocused(false)],
                MainFocus::Hidden,
                now,
            ),
            (true, false),
        );
    }
}
