use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, Align, Button, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea,
    TextEdit, Ui, Vec2,
};
use tockpaste_core::{Algorithm, Record};
use zeroize::Zeroizing;

use crate::app::{
    Dialog, ImportSource, Page, PasswordEntry, RecordDraft, TockPaste, UnlockTarget, display_path,
    file_label,
};
use crate::locale::{Locale, Message};
use crate::palette::Palette;
use crate::preferences::{CodeDisplay, RecordOrder};
use crate::window;

pub(crate) mod icons;
mod licenses;
pub(crate) use licenses::Licenses;
mod menu;
mod qr;
mod settings;
pub(crate) use settings::SettingsSection;
#[cfg(windows)]
pub(crate) mod tray;
use icons::{ActionIcon, semibold};
use menu::Item;

const INSET: i8 = 14;
const CONTROL_HEIGHT: f32 = 40.0;
const FIELD_PADDING: i8 = 10;
const ROW_HEIGHT: f32 = 58.0;
const ROW_GAP: f32 = 3.0;
const QUICK_SEARCH_HEIGHT: f32 = 46.0;
const QUICK_SECTION_GAP: f32 = 10.0;
const QUICK_FOOTER_HEIGHT: f32 = 42.0;
const QUICK_FOOTER_TOP_PADDING: i8 = 6;

#[cfg(test)]
pub fn configure_style(ctx: &egui::Context) {
    configure_localized_style(ctx, Locale::from_code("en"));
}

pub fn configure_localized_style(ctx: &egui::Context, locale: Locale) {
    icons::configure(ctx, locale.code());
    apply_palette(ctx, Palette::current(ctx));
}

fn apply_palette(ctx: &egui::Context, palette: Palette) {
    palette.install(ctx);
    ctx.all_styles_mut(|style| {
        style.animation_time = if window::motion_enabled() { 0.15 } else { 0.0 };
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = egui::vec2(8.0, 12.0);
        style.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 5.0,
            bar_inner_margin: 10.0,
            bar_outer_margin: 2.0,
            handle_min_length: 26.0,
            ..egui::style::ScrollStyle::solid()
        };
        style.spacing.button_padding = egui::vec2(12.0, 8.0);
        style.spacing.interact_size.y = 36.0;
        style.spacing.text_edit_width = 330.0;
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
        let dark = style.visuals.dark_mode;
        let colors = palette.colors(dark);
        let paper = colors.surface;
        let accent = colors.accent;
        let foreground = colors.text;
        let border = paper.lerp_to_gamma(foreground, 0.14);
        let selected = paper.lerp_to_gamma(accent, 0.10);
        let visuals = &mut style.visuals;
        // Avoid egui's extra edge coverage on dark backgrounds. Icons and
        // text share this atlas and are rasterized at the monitor's DPI.
        visuals.text_options.alpha_from_coverage = if dark {
            egui::epaint::AlphaFromCoverage::Gamma(0.90)
        } else {
            egui::epaint::AlphaFromCoverage::Linear
        };
        visuals.panel_fill = colors.background;
        visuals.window_fill = paper;
        visuals.window_corner_radius = CornerRadius::same(window::PANEL_RADIUS);
        visuals.menu_corner_radius = CornerRadius::same(window::PANEL_RADIUS);
        visuals.extreme_bg_color = paper.lerp_to_gamma(foreground, 0.055);
        visuals.override_text_color = Some(foreground);
        visuals.hyperlink_color = accent;
        visuals.weak_text_color = Some(colors.muted);
        visuals.error_fg_color = if dark {
            Color32::from_rgb(255, 151, 136)
        } else {
            Color32::from_rgb(172, 44, 36)
        };
        visuals.selection.bg_fill = selected;
        visuals.selection.stroke = egui::Stroke::new(1.0_f32, accent);
        visuals.window_stroke = egui::Stroke::new(1.0_f32, border);
        visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
        let widgets = &mut style.visuals.widgets;
        widgets.noninteractive.bg_stroke.color = border;
        widgets.noninteractive.fg_stroke.color = foreground;
        widgets.noninteractive.corner_radius = CornerRadius::same(9);
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            state.corner_radius = CornerRadius::same(9);
            state.fg_stroke.color = foreground;
            state.expansion = 0.0;
        }
        widgets.inactive.bg_fill = paper.lerp_to_gamma(foreground, 0.21);
        widgets.inactive.weak_bg_fill = paper;
        widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border);
        for state in [&mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
            state.bg_fill = selected;
            state.weak_bg_fill = selected;
            state.bg_stroke = egui::Stroke::new(1.0_f32, accent);
        }
    });
}

pub fn quick_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("tockpaste-quick")
}

pub fn dialog_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("tockpaste-dialog")
}

fn primary_text_color(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        ui.visuals().panel_fill
    } else {
        ui.visuals().window_fill
    }
}

fn primary_button(ui: &Ui, label: &str) -> Button<'static> {
    Button::new(
        RichText::new(label.to_owned())
            .color(primary_text_color(ui))
            .font(semibold(14.0)),
    )
    .fill(ui.visuals().selection.stroke.color)
    .stroke(egui::Stroke::NONE)
    .corner_radius(CornerRadius::same(9))
}

fn primary(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(primary_button(ui, label))
}

fn icon_button(ui: &mut Ui, icon: ActionIcon, label: &str) -> egui::Response {
    icon_button_with(ui, icon, label, Button::new(egui::Atoms::default()))
}

fn title_icon_button(ui: &mut Ui, icon: ActionIcon, label: &str) -> egui::Response {
    let button = Button::new(egui::Atoms::default())
        .stroke(egui::Stroke::NONE)
        .corner_radius(7);
    icon_button_with(ui, icon, label, button)
}

fn icon_button_with(
    ui: &mut Ui,
    icon: ActionIcon,
    label: &str,
    button: Button<'_>,
) -> egui::Response {
    let response = ui.add(
        button
            .frame_when_inactive(false)
            .min_size(Vec2::splat(36.0)),
    );
    icon.paint(
        ui.painter(),
        response.rect.center(),
        16.0,
        ui.visuals().text_color(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    response.on_hover_text(label)
}

fn action_button(ui: &mut Ui, icon: ActionIcon, label: &str) -> egui::Response {
    let response = ui.add(Button::new((icon.text(), RichText::new(label).size(14.0))));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    response
}

fn waiting_label(locale: Locale, seconds: u64) -> String {
    Message::new("waiting_for_code")
        .with("seconds", seconds.to_string())
        .render(locale)
        .into_owned()
}

#[derive(Clone, Copy)]
enum CopyState {
    Ready,
    Waiting(u64),
    Copied,
}

fn copy_code_button(ui: &mut Ui, locale: Locale, state: CopyState) -> bool {
    let color = primary_text_color(ui);
    let colors = Palette::current(ui.ctx()).colors(ui.visuals().dark_mode);
    let copied = matches!(state, CopyState::Copied);
    let active = ui.ctx().animate_bool(ui.id().with("copy-success"), copied);
    let fill = colors.accent.lerp_to_gamma(colors.secondary, active);
    let waiting;
    let (label, icon) = match state {
        CopyState::Ready => (locale.text("copy_code"), Some(ActionIcon::Copy)),
        CopyState::Copied => (locale.text("code_copied"), Some(ActionIcon::Check)),
        CopyState::Waiting(seconds) => {
            waiting = waiting_label(locale, seconds);
            (waiting.as_str(), None)
        }
    };
    let text = RichText::new(label).color(color).font(semibold(14.0));
    let button = match icon {
        Some(icon) => Button::new((icon.text().color(color), text)),
        None => Button::new(text).sense(egui::Sense::hover()),
    }
    .fill(fill)
    .stroke(egui::Stroke::NONE)
    .corner_radius(10);
    let response = ui.add_sized([ui.available_width(), 44.0], button);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled() && icon.is_some(),
            label,
        )
    });
    icon.is_some() && response.clicked()
}

#[derive(Clone, Copy)]
enum VaultMenuAction {
    Create,
    Open,
    Backup,
    #[cfg(target_os = "linux")]
    Quit,
}

fn vault_items(locale: Locale, unlocked: bool) -> Vec<Item<'static, VaultMenuAction>> {
    let mut items = vec![
        Item::new(
            VaultMenuAction::Create,
            ActionIcon::Add,
            locale.text("create_vault"),
        ),
        Item::new(
            VaultMenuAction::Open,
            ActionIcon::Folder,
            locale.text(if unlocked {
                "open_another"
            } else {
                "open_vault"
            }),
        ),
    ];
    if unlocked {
        items.push(Item::new(
            VaultMenuAction::Backup,
            ActionIcon::Download,
            locale.text("save_backup_title"),
        ));
    }
    #[cfg(target_os = "linux")]
    items.push(Item::new(VaultMenuAction::Quit, ActionIcon::Exit, locale.text("exit")).group());
    items
}

fn heading(ui: &mut Ui, value: &str) {
    ui.label(RichText::new(value).font(semibold(22.0)));
}

fn caption(ui: &mut Ui, value: impl Into<String>) {
    ui.label(RichText::new(value.into()).size(13.5).weak());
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

fn disclosure(ui: &mut Ui, label: &str, open: bool) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), open, label)
    });
    let state = ui.style().interact(&response);
    let fill = if open {
        ui.visuals().selection.bg_fill
    } else {
        state.weak_bg_fill
    };
    ui.painter().rect(
        rect,
        window::PANEL_RADIUS,
        fill,
        state.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let color = ui.visuals().text_color();
    let text =
        ui.painter()
            .layout_no_wrap(label.to_owned(), egui::FontId::proportional(14.0), color);
    let left = rect.center().x - (text.size().x + 23.0) * 0.5;
    let c = egui::pos2(left + 8.0, rect.center().y);
    let dy = if open { -2.0 } else { 2.0 };
    ui.painter().line(
        vec![
            c + egui::vec2(-4.0, -dy),
            c + egui::vec2(0.0, dy),
            c + egui::vec2(4.0, -dy),
        ],
        egui::Stroke::new(1.4_f32, color),
    );
    ui.painter().galley(
        egui::pos2(left + 23.0, c.y - text.size().y * 0.5),
        text,
        color,
    );
    response.clicked()
}

fn release_link(ui: &mut Ui, locale: Locale, release: &crate::updates::Release) {
    let text = Message::new("updates_available")
        .with("version", release.version.to_string())
        .render(locale);
    ui.hyperlink_to(text.as_ref(), &release.url);
}

const RECORD_WIDTH: f32 = 508.0;

fn record_dialog_size(draft: &RecordDraft) -> [f32; 2] {
    let height = if draft.has_secret() {
        if draft.advanced { 504.0 } else { 380.0 }
    } else {
        match draft.source {
            ImportSource::Manual => {
                if draft.advanced {
                    636.0
                } else {
                    516.0
                }
            }
            ImportSource::Link => 282.0,
            ImportSource::Qr if draft.qr.has_results() => 592.0,
            ImportSource::Qr => 522.0,
        }
    };
    [RECORD_WIDTH, height]
}

fn dialog_body_panel(ctx: &egui::Context, dialog: &Dialog) -> Frame {
    let panel = dialog_panel(ctx, false);
    match dialog {
        Dialog::Password { .. } => panel.inner_margin(Margin::symmetric(20, 14)),
        Dialog::Record(draft) if !draft.has_secret() => match draft.source {
            ImportSource::Link => panel.inner_margin(Margin {
                left: 24,
                right: 24,
                top: 16,
                bottom: 9,
            }),
            ImportSource::Qr | ImportSource::Manual => {
                panel.inner_margin(Margin::symmetric(24, 16))
            }
        },
        _ => panel,
    }
}

fn dialog_panel(ctx: &egui::Context, footer: bool) -> Frame {
    let inset = window::frame_inset(ctx);
    let edge = if footer { 0 } else { window::PANEL_RADIUS };
    let bottom = if footer { window::PANEL_RADIUS } else { 0 };
    Frame::new()
        .fill(ctx.global_style().visuals.window_fill)
        .corner_radius(CornerRadius {
            nw: edge,
            ne: edge,
            sw: bottom,
            se: bottom,
        })
        .inner_margin(Margin::symmetric(24, if footer { 18 } else { 21 }))
        .outer_margin(Margin {
            left: 9 + inset,
            right: 9 + inset,
            top: 0,
            bottom: if footer { 9 + inset } else { 0 },
        })
}

fn error(ui: &mut Ui, value: &Message, locale: Locale) {
    ui.colored_label(ui.visuals().error_fg_color, value.render(locale).as_ref());
}

fn otp_parameters(
    parameters: tockpaste_core::Parameters,
    locale: Locale,
) -> std::borrow::Cow<'static, str> {
    Message::new("otp_parameters")
        .with("algorithm", parameters.algorithm.label().to_string())
        .with("digits", parameters.digits.to_string())
        .with("period", parameters.period.to_string())
        .render(locale)
}

fn surface(ui: &Ui) -> Frame {
    Frame::new()
        .fill(ui.visuals().window_fill)
        .corner_radius(CornerRadius::same(window::PANEL_RADIUS))
        .inner_margin(Margin::same(INSET))
}

fn input_field(value: &mut String) -> TextEdit<'_> {
    TextEdit::singleline(value)
        .vertical_align(Align::Center)
        .margin(Margin::symmetric(FIELD_PADDING, 8))
        .min_size(egui::vec2(0.0, CONTROL_HEIGHT))
}

fn quick_search(ui: &mut Ui, query: &mut String, locale: Locale) -> egui::Response {
    let response = search_field(ui, query, locale.text("search_short"), QUICK_SEARCH_HEIGHT);
    let center = egui::pos2(response.rect.right() - 28.0, response.rect.center().y);
    keycap(ui, center, "Esc");
    response
}

fn search_field(ui: &mut Ui, query: &mut String, hint: &str, height: f32) -> egui::Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        let muted = visuals.weak_text_color();
        let border = visuals.widgets.noninteractive.bg_stroke.color;
        let focus_border = border.lerp_to_gamma(visuals.selection.stroke.color, 0.45);
        let fill = visuals.window_fill;
        visuals.selection.stroke.color = focus_border;
        visuals.widgets.hovered.bg_stroke.color = focus_border;
        visuals.widgets.active.bg_stroke.color = focus_border;
        let response = ui.add(
            TextEdit::singleline(query)
                .vertical_align(Align::Center)
                .hint_text(RichText::new(hint).color(muted))
                .background_color(fill)
                .margin(Margin {
                    left: 38,
                    right: if height == QUICK_SEARCH_HEIGHT {
                        54
                    } else {
                        FIELD_PADDING
                    },
                    ..Margin::symmetric(FIELD_PADDING, 7)
                })
                .min_size(egui::vec2(0.0, height))
                .desired_width(f32::INFINITY),
        );
        let center = egui::pos2(response.rect.left() + 17.0, response.rect.center().y);
        ActionIcon::Search.paint(ui.painter(), center, 16.0, muted);
        response
    })
    .inner
}

fn arrow_paths(center: egui::Pos2, scale: f32, up: bool) -> [[egui::Pos2; 3]; 2] {
    let cx = (center.x * scale).round();
    let cy = (center.y * scale).round();
    let direction = if up { -1.0 } else { 1.0 };
    let point = |x: f32, y: f32| egui::pos2((cx + x) / scale, (cy + direction * y) / scale);
    let reach = (5.0 * scale).round();
    let wing = (4.0 * scale).round();
    let tip = reach - 0.5;
    [
        [point(0.0, -reach - 0.5), point(0.0, 0.0), point(0.0, tip)],
        [
            point(-wing, tip - wing),
            point(0.0, tip),
            point(wing, tip - wing),
        ],
    ]
}

fn keycap(ui: &Ui, center: egui::Pos2, label: &str) {
    let font = egui::FontId::proportional(12.0);
    let color = ui.visuals().weak_text_color();
    let text = (!matches!(label, "↑" | "↓"))
        .then(|| ui.painter().layout_no_wrap(label.to_owned(), font, color));
    let width = text
        .as_ref()
        .map_or(22.0, |t| (t.size().x + 12.0).max(22.0));
    let rect = egui::Rect::from_center_size(center, egui::vec2(width, 22.0));
    ui.painter().rect(
        rect,
        5,
        ui.visuals().window_fill,
        ui.visuals().widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    if let Some(text) = text {
        ui.painter().galley(center - text.size() / 2.0, text, color);
    } else {
        // Paths share one pixel-aligned axis. Individual line segments would
        // snap the vertical shaft independently of the diagonals.
        for path in arrow_paths(center, ui.ctx().pixels_per_point(), label == "↑") {
            ui.painter()
                .line(path.to_vec(), egui::Stroke::new(1.6_f32, color));
        }
    }
}

fn quick_controls(ui: &mut Ui, can_copy: bool, pending: bool, locale: Locale) -> egui::Response {
    Frame::new()
        .inner_margin(Margin {
            top: QUICK_FOOTER_TOP_PADDING,
            ..Margin::ZERO
        })
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y =
                QUICK_FOOTER_HEIGHT - f32::from(QUICK_FOOTER_TOP_PADDING);
            ui.spacing_mut().button_padding = egui::vec2(6.0, 3.0);
            ui.horizontal(|ui| {
                if ui.available_width() >= 360.0 {
                    let (arrows, _) =
                        ui.allocate_exact_size(egui::vec2(54.0, 24.0), egui::Sense::hover());
                    keycap(ui, arrows.center() - egui::vec2(14.0, 0.0), "↑");
                    keycap(ui, arrows.center() + egui::vec2(14.0, 0.0), "↓");
                    caption(ui, locale.text("quick_select"));
                    ui.add_space(12.0);
                }
                ui.add_enabled_ui(can_copy, |ui| {
                    let (enter, _) =
                        ui.allocate_exact_size(egui::vec2(44.0, 24.0), egui::Sense::hover());
                    keycap(ui, enter.center(), if pending { "Esc" } else { "Enter" });
                    caption(
                        ui,
                        locale.text(if pending { "cancel" } else { "copy_code" }),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    icon_button(ui, ActionIcon::Settings, locale.text("settings"))
                })
                .inner
            })
            .inner
        })
        .inner
}

#[cfg(not(windows))]
pub fn show_copy_toast(
    ctx: &egui::Context,
    shown: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    anchor: Option<egui::Pos2>,
    locale: Locale,
    result: Result<&Message, &Message>,
    transparency: u8,
) {
    let failed = result.is_err();
    let message = result.unwrap_or_else(|error| error).render(locale);
    let label = message.as_ref();
    let screen_width = if ctx.embed_viewports() {
        ctx.content_rect().width()
    } else {
        ctx.input(|i| i.viewport().monitor_size.map_or(540.0, |size| size.x))
    };
    let max_width = (screen_width - 24.0).clamp(120.0, 516.0);
    let label_size = ctx.fonts_mut(|fonts| {
        fonts
            .layout(
                label.into(),
                egui::FontId::proportional(14.0),
                Color32::WHITE,
                max_width - 60.0,
            )
            .size()
    });
    let size = egui::vec2(
        (label_size.x.ceil() + 60.0).max(178.0).min(max_width),
        (label_size.y.ceil() + 24.0).max(46.0),
    );
    if ctx.embed_viewports() {
        let rect = egui::Align2::CENTER_BOTTOM
            .align_size_within_rect(size, ctx.content_rect())
            .translate(egui::vec2(0.0, -32.0));
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("copy-toast"));
        paint_copy_toast(
            &ctx.layer_painter(layer),
            &ctx.global_style().visuals,
            rect,
            label,
            failed,
            transparency,
        );
        return;
    }
    let title = format!("TockPaste · {label}");
    #[cfg(target_os = "linux")]
    let transparent = crate::platform::composited();
    #[cfg(not(target_os = "linux"))]
    let transparent = true;
    let viewport = window::viewport(&title, Palette::current(ctx))
        .with_inner_size(size)
        .with_resizable(false)
        .with_taskbar(false)
        .with_window_type(egui::X11WindowType::Notification)
        .with_always_on_top()
        .with_transparent(transparent)
        .with_mouse_passthrough(true)
        .with_active(false)
        .with_visible(false);
    let viewport = match anchor {
        Some(bottom) => viewport.with_position(bottom - egui::vec2(size.x / 2.0, size.y + 32.0)),
        None => viewport,
    };
    let id = egui::ViewportId::from_hash_of("copy-toast");
    let first = !shown.load(std::sync::atomic::Ordering::Relaxed);
    let shown = shown.clone();
    ctx.show_viewport_deferred(id, viewport, move |root_ui, _| {
        let ctx = &root_ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show_inside(root_ui, |ui| {
                paint_copy_toast(
                    ui.painter(),
                    ui.visuals(),
                    ui.max_rect(),
                    message.as_ref(),
                    failed,
                    transparency,
                );
            });
        if !shown.swap(true, std::sync::atomic::Ordering::Relaxed) {
            #[cfg(target_os = "linux")]
            crate::platform::skip_taskbar(&title);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        }
    });
    if first {
        ctx.request_repaint_of(id);
    }
}

#[cfg(not(windows))]
fn paint_copy_toast(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    rect: egui::Rect,
    label: &str,
    failed: bool,
    transparency: u8,
) {
    #[cfg(target_os = "linux")]
    if !crate::platform::composited() {
        painter.rect_filled(rect, 0, visuals.window_fill);
    }
    painter.rect(
        rect.shrink(2.0),
        CornerRadius::same(21),
        visuals
            .window_fill
            .gamma_multiply(window::background_opacity(transparency)),
        visuals.widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let text_color = visuals.text_color();
    let text = painter.layout(
        label.to_owned(),
        egui::FontId::proportional(14.0),
        text_color,
        (rect.width() - 60.0).max(1.0),
    );
    let center = rect.center();
    let icon = center - egui::vec2((text.size().x + 8.0) / 2.0, 0.0);
    let accent = if failed {
        visuals.error_fg_color
    } else {
        Palette::current(painter.ctx())
            .colors(visuals.dark_mode)
            .secondary
    };
    painter.circle_filled(icon, 10.0, accent.gamma_multiply(0.15));
    let stroke = egui::Stroke::new(1.5_f32, accent);
    if failed {
        for dy in [-3.5, 3.5] {
            let delta = egui::vec2(3.5, dy);
            painter.line_segment([icon - delta, icon + delta], stroke);
        }
    } else {
        painter.add(egui::Shape::line(
            vec![
                icon + egui::vec2(-4.0, 0.0),
                icon + egui::vec2(-1.0, 3.0),
                icon + egui::vec2(4.0, -3.0),
            ],
            stroke,
        ));
    }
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
    let underneath =
        egui::Rect::from_center_size(egui::pos2(320.0, 425.0), egui::vec2(230.0, 65.0));
    let clicked = std::cell::Cell::new(false);
    let locale = Locale::from_code("en");
    let shown = Default::default();
    let render = |events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |root_ui| {
                let ctx = &root_ui.ctx().clone();
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
                    clicked.set(ui.put(underneath, Button::new("Action")).clicked());
                });
                show_copy_toast(
                    ctx,
                    &shown,
                    None,
                    locale,
                    Ok(&Message::new("code_copied")),
                    20,
                );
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
    assert!(bounds.bottom() < screen.bottom() - f32::from(window::GUTTER));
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

#[cfg(not(windows))]
#[test]
fn persistent_copy_notice_and_errors_fit_a_narrow_screen() {
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 360.0));
    let shown = Default::default();
    for locale in Locale::available() {
        for result in [
            Ok(Message::new("code_copied_persistent")),
            Err(Message::new("clipboard_unavailable")),
        ] {
            let label = result.as_ref().unwrap_or_else(|error| error).render(locale);
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |root_ui| {
                    let ctx = &root_ui.ctx().clone();
                    show_copy_toast(ctx, &shown, None, locale, result.as_ref(), 20);
                },
            );
            let texts = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(texts.len(), 1);
            assert_eq!(texts[0].galley.text(), label.as_ref());
            assert!(screen.contains_rect(egui::Rect::from_min_size(
                texts[0].pos,
                texts[0].galley.size()
            )));
        }
    }
}

fn sensitive_input(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    masked: bool,
    right_padding: i8,
) -> egui::Response {
    let mut output = input_field(value)
        .margin(Margin {
            right: right_padding,
            ..Margin::symmetric(FIELD_PADDING, 8)
        })
        .hint_text(hint)
        .password(masked)
        .desired_width(f32::INFINITY)
        .show(ui);
    output.state.clear_undoer();
    output.state.store(ui.ctx(), output.response.id);
    output.response.response
}

fn visibility_button(ui: &mut Ui, center: egui::Pos2, visible: bool, hint: &str) -> bool {
    let icon = if visible {
        ActionIcon::EyeOff
    } else {
        ActionIcon::Eye
    };
    let toggle = ui.place(
        egui::Rect::from_center_size(center, Vec2::splat(32.0)),
        Button::new(icon.text().color(ui.visuals().weak_text_color()))
            .frame(false)
            .min_size(Vec2::splat(32.0)),
    );
    toggle
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), hint));
    toggle.on_hover_text(hint).clicked()
}

fn password(
    ui: &mut Ui,
    field: &mut PasswordEntry,
    label: &str,
    focus: &mut bool,
    locale: Locale,
) -> bool {
    labeled_field(ui, label, |ui| {
        let response = sensitive_input(ui, &mut field.value, "", !field.reveal, 42);
        if std::mem::take(focus) {
            response.request_focus();
        }
        let entered =
            response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let hint = locale.text(if field.reveal {
            "hide_password"
        } else {
            "show_password"
        });
        let center = egui::pos2(response.rect.right() - 21.0, response.rect.center().y);
        if visibility_button(ui, center, field.reveal, hint) {
            field.reveal = !field.reveal;
            response.request_focus();
        }
        entered
    })
}

#[derive(Clone, Copy, Default)]
struct RowStyle {
    selected: bool,
    waiting: Option<u64>,
    hovered: bool,
    pressed: bool,
    focused: bool,
    grip: bool,
    grip_hovered: bool,
    lifted: bool,
}

impl RowStyle {
    fn interactive(body: &egui::Response) -> Self {
        // A scroll area may take hover away while the mouse is held down.
        let pressed = body.enabled()
            && body.contains_pointer()
            && body.ctx.input(|input| {
                input.pointer.primary_down()
                    && input
                        .pointer
                        .press_origin()
                        .is_some_and(|p| body.interact_rect.contains(p))
            });
        Self {
            hovered: body.hovered() || pressed,
            pressed,
            focused: body.has_focus(),
            ..Default::default()
        }
    }
}

const GRIP_WIDTH: f32 = 26.0;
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
    waiting: Option<u64>,
) -> egui::Response {
    let response = ui.interact(rect, id, egui::Sense::click());
    describe_record_row(&response, record, selected, clock, waiting);
    let style = RowStyle {
        selected,
        waiting,
        ..RowStyle::interactive(&response)
    };
    paint_record_row(ui, id, rect, record, style, clock);
    response
}

fn describe_record_row(
    response: &egui::Response,
    record: &Record,
    selected: bool,
    clock: RecordClock,
    waiting: Option<u64>,
) {
    response.widget_info(|| {
        let mut label = format!("{} · {}", record.display_name(), record.account());
        if let Some(seconds) = waiting {
            label.push_str(" · ");
            label.push_str(&waiting_label(clock.locale, seconds));
        } else if let Some(seconds) = clock.remaining(record) {
            label.push_str(" · ");
            label.push_str(
                &Message::new("code_renews_in")
                    .with("seconds", seconds.to_string())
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
    id: egui::Id,
    rect: egui::Rect,
    record: &Record,
    style: RowStyle,
    clock: RecordClock,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let accent = ui.visuals().selection.stroke.color;
    let duration = ui.style().animation_time;
    let animate = |key: &str, active, speed| {
        ui.ctx()
            .animate_bool_with_time(id.with(key), active, duration * speed)
    };
    let hover = animate("hover", style.hovered || style.grip_hovered, 0.6);
    let press = animate("press", style.pressed, 0.4);
    let selection = animate("selection", style.selected, 1.0);
    let highlight = if style.lifted { 1.0 } else { selection };
    if style.lifted {
        painter.rect_filled(
            rect.translate(egui::vec2(0.0, 3.0)),
            8,
            Color32::from_black_alpha(46),
        );
    }
    let opacity = animate(
        "background",
        style.hovered || style.grip_hovered || style.selected || style.lifted,
        0.6,
    )
    .max(highlight);
    if opacity > 0.0 {
        let fill = ui
            .visuals()
            .window_fill
            .lerp_to_gamma(ui.visuals().selection.bg_fill, highlight)
            .lerp_to_gamma(accent, 0.08 * press);
        painter.rect_filled(rect, 11, fill.gamma_multiply(opacity));
    }
    if highlight > 0.0 {
        painter.rect_stroke(
            rect,
            11,
            egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.18 * highlight)),
            egui::StrokeKind::Inside,
        );
    }
    if selection > 0.0 {
        painter.rect_filled(
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 2.0, rect.center().y),
                egui::vec2(3.0, 12.0 + 17.0 * selection),
            ),
            2,
            accent.gamma_multiply(selection),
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
        egui::pos2(rect.left() + 30.0, rect.center().y),
        Vec2::splat(36.0),
    );
    record_mark(ui, badge, record);
    // Keep the text and countdown stationary as the reorder handle appears.
    let quick_selected =
        style.selected && style.waiting.is_none() && ui.ctx().viewport_id() == quick_id();
    if quick_selected {
        let c = egui::pos2(rect.right() - 19.0, rect.center().y);
        let stroke = egui::Stroke::new(1.45_f32, ui.visuals().text_color());
        ui.painter().line(
            vec![
                c + egui::vec2(5.0, -5.0),
                c + egui::vec2(5.0, 2.0),
                c + egui::vec2(-5.0, 2.0),
            ],
            stroke,
        );
        ui.painter().line(
            vec![
                c + egui::vec2(-1.0, -2.0),
                c + egui::vec2(-5.0, 2.0),
                c + egui::vec2(-1.0, 6.0),
            ],
            stroke,
        );
    }
    let mut text_right = rect.right()
        - if quick_selected {
            36.0
        } else if style.grip {
            GRIP_WIDTH
        } else {
            8.0
        };
    if let Some(seconds) = style.waiting {
        let text =
            painter.layout_no_wrap(waiting_label(clock.locale, seconds), semibold(13.0), accent);
        let size = egui::vec2(text.size().x + 20.0, 28.0);
        let badge = egui::Rect::from_center_size(
            egui::pos2(text_right - size.x * 0.5 - 4.0, rect.center().y),
            size,
        );
        painter.rect_filled(badge, 8, accent.gamma_multiply(0.10));
        painter.galley(badge.center() - text.size() * 0.5, text, accent);
        text_right = badge.left() - 8.0;
    } else if let Some(seconds) = clock.remaining(record) {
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
        );
        text_right = countdown.left() - 8.0;
    }
    let text_width = (text_right - rect.left() - 60.0).max(0.0);
    for (text, font, offset, color) in [
        (
            record.display_name(),
            semibold(14.0),
            8.0,
            ui.visuals().text_color(),
        ),
        (
            record.account(),
            egui::FontId::proportional(13.0),
            30.0,
            ui.visuals().weak_text_color(),
        ),
    ] {
        let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
        job.wrap.max_width = text_width;
        job.wrap.max_rows = 1;
        painter.galley(
            rect.left_top() + egui::vec2(60.0, offset),
            painter.layout_job(job),
            color,
        );
    }
    if style.grip && (hover > 0.0 || style.lifted || style.focused) {
        let center = grip_rect(rect).center();
        let color = if style.grip_hovered || style.lifted {
            accent
        } else if style.focused {
            ui.visuals().weak_text_color()
        } else {
            ui.visuals().weak_text_color().gamma_multiply(hover)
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
) {
    let style = painter.ctx().global_style();
    let accent = if seconds <= 3 {
        style.visuals.error_fg_color
    } else {
        Palette::current(painter.ctx())
            .colors(style.visuals.dark_mode)
            .secondary
    };
    let text_color = if seconds <= 3 {
        accent
    } else {
        style.visuals.weak_text_color()
    };
    let suffix = locale.text("seconds_suffix").trim();
    // Keep the unit, ones digit and ring anchored independently of the digit count.
    let unit = painter.text(
        rect.right_center() - egui::vec2(3.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        suffix,
        egui::FontId::proportional(13.0),
        text_color,
    );
    painter.text(
        unit.left_center(),
        egui::Align2::RIGHT_CENTER,
        seconds,
        egui::FontId::monospace(13.0),
        text_color,
    );
    let center = unit.left_center() - egui::vec2(33.0, 0.0);
    let radius = 6.0;
    let width = 2.0_f32;
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(width, accent.gamma_multiply(0.25)),
    );
    let fraction = seconds as f32 / period as f32;
    let sweep = TAU
        * painter.ctx().animate_value_with_time(
            egui::Id::new(("period-ring", period)),
            fraction,
            if seconds == period {
                0.0
            } else {
                style.animation_time
            },
        );

    let steps = ((sweep / TAU * 24.0).ceil() as usize).max(1);
    let points = (0..=steps)
        .map(|step| center + Vec2::angled(sweep * step as f32 / steps as f32 - FRAC_PI_2) * radius)
        .collect();
    painter.line(points, egui::Stroke::new(width, accent));
}

fn grip_rect(rect: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2(rect.right() - GRIP_WIDTH, rect.top()),
        rect.right_bottom(),
    )
}

fn visible_records(records: &[Record], order: RecordOrder, query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut indices: Vec<_> = if query.is_empty() {
        (0..records.len()).collect()
    } else {
        (0..records.len())
            .filter(|&i| records[i].matches_lowercase(&query))
            .collect()
    };
    if order == RecordOrder::Alphabetical {
        let key = |value: &str| {
            let mut key = value.to_lowercase();
            // The two Cyrillic letters occupy the same number of UTF-8 bytes.
            let mut start = 0;
            while let Some(offset) = key[start..].find('ё') {
                let pos = start + offset;
                start = pos + 'ё'.len_utf8();
                key.replace_range(pos..start, "е");
            }
            key
        };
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

#[derive(Clone, Copy)]
enum RecordAction {
    Copy,
    ToggleCode,
    Edit,
    Remove,
    Add,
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
        describe_record_row(&body, &records[index], *selected == index, clock, None);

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
        let accent = ui.visuals().selection.stroke.color;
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
            body.id,
            rect.translate(egui::vec2(0.0, delta)),
            &records[index],
            RowStyle {
                selected: *selected == index,
                grip: true,
                grip_hovered: drag.is_none() && grip.hovered(),
                ..if drag.is_none() {
                    RowStyle::interactive(&body)
                } else {
                    RowStyle::default()
                }
            },
            clock,
        );
    }

    let (source, target, inside, floating_top, _) = drag?;
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let source_rect = layout.rect(source);
    paint_record_row(
        ui,
        layout.id.with(indices[source]).with("lifted"),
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

fn record_columns(ui: &mut Ui, contents: impl FnOnce(&mut [Ui; 2])) {
    let (bounds, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
    let split = bounds.left() + ((bounds.width() - 12.0) * 0.45).round();
    let mut list = bounds;
    list.max.x = split;
    let mut detail = bounds;
    detail.min.x = split + 12.0;
    let mut columns =
        [list, detail].map(|rect| ui.new_child(egui::UiBuilder::new().max_rect(rect)));
    contents(&mut columns);
}

fn record_scroll_area() -> ScrollArea {
    // Autoscroll supplies a frame-by-frame delta, with no pending target after a drop.
    ScrollArea::vertical()
        .id_salt("records")
        .auto_shrink([false, false])
        .animated(false)
}

fn record_mark(ui: &Ui, rect: egui::Rect, record: &Record) {
    let dark = ui.visuals().dark_mode;
    let service = record.service().trim();
    let (label, slot) = match service {
        s if s.eq_ignore_ascii_case("google") => ("G".into(), 0),
        s if s.eq_ignore_ascii_case("github") => ("GH".into(), 1),
        s if s.eq_ignore_ascii_case("microsoft") => ("M".into(), 2),
        s if s.eq_ignore_ascii_case("proton") || s.eq_ignore_ascii_case("proton mail") => {
            ("P".into(), 3)
        }
        s if s.eq_ignore_ascii_case("openai") => ("AI".into(), 4),
        _ => {
            let hash = service
                .bytes()
                .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b.into()));
            let label: String = service
                .chars()
                .take(1)
                .flat_map(char::to_uppercase)
                .take(2)
                .collect();
            (label, hash % 5)
        }
    };
    let palette = Palette::current(ui.ctx());
    let ink = match slot {
        0 => palette.colors(dark).secondary,
        1 => ui.visuals().text_color(),
        2 => ui.visuals().selection.stroke.color,
        _ if palette == Palette::Graphite => ui.visuals().weak_text_color(),
        3 if dark => Color32::from_rgb(241, 170, 185),
        3 => Color32::from_rgb(143, 57, 83),
        _ if dark => Color32::from_rgb(174, 211, 165),
        _ => Color32::from_rgb(61, 102, 57),
    };
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        rect.width() * 0.30,
        ui.visuals().window_fill.lerp_to_gamma(ink, 0.11),
    );
    let size = rect.width()
        * if label.chars().count() > 1 {
            0.38
        } else {
            0.48
        };
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        semibold(size),
        ink,
    );
}

fn record_detail(
    ui: &mut Ui,
    record: &Record,
    clock: RecordClock,
    copy_state: CopyState,
    display: CodeDisplay,
    revealed: bool,
) -> Option<RecordAction> {
    let mut action: Option<RecordAction> = None;
    let locale = clock.locale;
    let settings = record.parameters();
    let compact = ui.ctx().content_rect().height() < 550.0;
    ui.spacing_mut().item_spacing = egui::vec2(6.0, if compact { 4.0 } else { 9.0 });
    ui.spacing_mut().button_padding = egui::vec2(8.0, 6.0);
    ui.horizontal(|ui| {
        caption(ui, locale.text("record_details"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let more = icon_button(ui, ActionIcon::More, locale.text("more_actions"));
            let items = [
                Item::new(
                    RecordAction::Copy,
                    ActionIcon::Copy,
                    locale.text("copy_code"),
                ),
                Item::new(
                    RecordAction::Edit,
                    ActionIcon::Edit,
                    locale.text("edit_entry"),
                ),
                Item::new(
                    RecordAction::Remove,
                    ActionIcon::Delete,
                    locale.text("delete"),
                )
                .group()
                .destructive(),
            ];
            action = menu::popup(ui, &more, &items, egui::RectAlign::BOTTOM_END, 202.0);
            if icon_button(ui, ActionIcon::Edit, locale.text("edit_record")).clicked() {
                action = Some(RecordAction::Edit);
            }
        });
    });
    ui.vertical_centered(|ui| {
        let (mark, _) = ui.allocate_exact_size(
            Vec2::splat(if compact { 44.0 } else { 60.0 }),
            egui::Sense::hover(),
        );
        record_mark(ui, mark, record);
        heading(ui, record.display_name());
        caption(ui, record.account());
        if record.display_name() != record.service() {
            caption(
                ui,
                Message::new("record_service")
                    .with("service", record.service())
                    .render(locale),
            );
        }
    });
    if !compact {
        ui.add_space(6.0);
    }
    let (mask, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(mask, 10, ui.visuals().extreme_bg_color);
    let visible = display == CodeDisplay::Always || (display == CodeDisplay::OnDemand && revealed);
    // Paint individual digits to keep complete codes out of egui's text layout cache.
    let code = clock
        .unix_seconds
        .filter(|_| visible)
        .map(|now| record.code_at(now));
    for i in 0..settings.digits {
        let x = 20.0 + f32::from(i) * 15.0 + if i >= settings.digits / 2 { 10.0 } else { 0.0 };
        let center = egui::pos2(mask.left() + x, mask.center().y);
        let color = ui.visuals().selection.stroke.color;
        if let Some(code) = &code {
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                char::from(code.as_bytes()[usize::from(i)]),
                semibold(21.0),
                color,
            );
        } else {
            ui.painter().circle_filled(center, 4.3, color);
        }
    }
    let mut right = mask.right() - 12.0;
    if display == CodeDisplay::OnDemand {
        let center = egui::pos2(mask.right() - 22.0, mask.center().y);
        let hint = locale.text(if revealed { "hide_code" } else { "show_code" });
        if visibility_button(ui, center, revealed, hint) {
            action = Some(RecordAction::ToggleCode);
        }
        right -= 32.0;
    }
    if let Some(seconds) = clock.remaining(record) {
        let countdown = egui::Rect::from_center_size(
            egui::pos2(right - COUNTDOWN_WIDTH * 0.5, mask.center().y),
            egui::vec2(COUNTDOWN_WIDTH, 24.0),
        );
        paint_countdown(ui.painter(), countdown, seconds, settings.period, locale);
    }
    if copy_code_button(ui, locale, copy_state) {
        action = Some(RecordAction::Copy);
    }
    if !compact {
        ui.add_space(6.0);
    }
    let digits = Message::new("otp_digits")
        .with("digits", settings.digits.to_string())
        .render(locale);
    let parameters = format!(
        "{digits} · {}{}",
        settings.period,
        locale.text("seconds_suffix")
    );
    for (key, value) in [
        ("record_type", "TOTP"),
        ("algorithm", settings.algorithm.label()),
        ("parameters", &parameters),
    ] {
        ui.spacing_mut().interact_size.y = if compact { 24.0 } else { 36.0 };
        ui.horizontal(|ui| {
            caption(ui, locale.text(key));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(value).size(14.0));
            });
        });
    }
    action
}

fn empty_state(
    ui: &mut Ui,
    title: &str,
    detail: &str,
    action: &str,
    secondary: Option<&str>,
) -> (bool, bool) {
    ui.add_space(((ui.available_height() - 284.0) * 0.46).max(0.0));
    ui.vertical_centered(|ui| {
        ui.set_max_width(408.0);
        surface(ui)
            .inner_margin(26)
            .show(ui, |ui| {
                ui.set_width(350.0);
                window::app_mark(ui, 64.0);
                heading(ui, title);
                caption(ui, detail);
                ui.add_space(4.0);
                let confirm = ui
                    .add_sized(
                        [ui.available_width(), CONTROL_HEIGHT],
                        primary_button(ui, action),
                    )
                    .clicked();
                let open = secondary.is_some_and(|label| {
                    ui.add_sized(
                        [ui.available_width(), CONTROL_HEIGHT],
                        Button::new((ActionIcon::Folder.text(), label)),
                    )
                    .clicked()
                });
                (confirm, open)
            })
            .inner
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
    pub fn render_main(&mut self, root_ui: &mut egui::Ui) {
        let ctx = &root_ui.ctx().clone();
        let locale = self.locale();
        self.root_frame
            .paint_shell(ctx, self.preferences.transparency);
        let modal_open = self.dialog.is_some();
        let moving = self.saving_records() && !modal_open;
        let brand = if self.page == Page::Settings {
            locale.text("settings")
        } else {
            "TockPaste"
        };
        let close = window::title_bar(root_ui, locale, brand, true, !modal_open, |ui| {
            if moving {
                busy_spinner(ui);
                if ui.button(locale.text("cancel")).clicked()
                    || ui.input(|input| input.key_pressed(egui::Key::Escape))
                {
                    self.cancel_record_save();
                    ctx.request_repaint();
                }
                if title_icon_button(ui, ActionIcon::Lock, locale.text("lock")).clicked() {
                    self.lock();
                }
                return;
            }
            ui.add_enabled_ui(!modal_open, |ui| {
                let spacing = ui.spacing_mut();
                spacing.item_spacing.x = 6.0;
                spacing.button_padding = egui::vec2(9.0, 7.0);
                spacing.icon_spacing = 7.0;
                let in_settings = self.page == Page::Settings;
                let (settings_icon, settings_label) = if in_settings {
                    (ActionIcon::Back, locale.text("back_to_records"))
                } else {
                    (ActionIcon::Settings, locale.text("settings"))
                };
                if title_icon_button(ui, settings_icon, settings_label).clicked() {
                    if self.quick.is_none() {
                        self.pending_copy = None;
                    }
                    self.platform.cancel_hotkey_capture();
                    self.page = if in_settings {
                        Page::Entries
                    } else {
                        Page::Settings
                    };
                    self.flash = None;
                }
                if self.vault.is_some()
                    && title_icon_button(ui, ActionIcon::Lock, locale.text("lock")).clicked()
                {
                    self.lock();
                }
                let shortcut =
                    if self.platform.hotkey_error().is_none() && !self.hotkey_label().is_empty() {
                        format!("{} · {}", locale.text("find_and_copy"), self.hotkey_label())
                    } else {
                        locale.text("find_and_copy").to_owned()
                    };
                if title_icon_button(ui, ActionIcon::Search, &shortcut).clicked() {
                    self.open_quick(ctx);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add_space(6.0);
                    self.vault_menu(ui, locale);
                    window::drag_area(ui, ui.available_rect_before_wrap(), true);
                });
            });
        });
        if close {
            self.close_main(ctx);
        }
        let inset = window::frame_inset(ctx);
        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin {
                left: 14 + inset,
                right: 12 + inset,
                top: 0,
                bottom: 12 + inset,
            }))
            .show_inside(root_ui, |ui| {
                #[cfg(windows)]
                if self.platform.session_lock_unavailable() {
                    error(ui, &Message::new("session_lock_unavailable"), locale);
                }
                if let Some(warning) = self.preferences.warning() {
                    error(ui, &warning, locale);
                }
                if self
                    .vault
                    .as_ref()
                    .is_some_and(|vault| vault.sync_unconfirmed())
                {
                    error(ui, &Message::new("storage_sync_unconfirmed"), locale);
                }
                ui.add_enabled_ui(!modal_open && !moving, |ui| {
                    if self.page == Page::Entries
                        && let Some(updates) = &mut self.updates
                        && !updates.dismissed
                        && let Some(release) = &updates.available
                    {
                        ui.horizontal(|ui| {
                            ui.label(ActionIcon::Download.text());
                            release_link(ui, locale, release);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .small_button("×")
                                    .on_hover_text(locale.text("close"))
                                    .clicked()
                                {
                                    updates.dismissed = true;
                                }
                            });
                        });
                    }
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
            self.show_notice(ctx, locale);
            window::resize_main(ctx);
        } else if ctx.input(|input| input.pointer.any_pressed()) {
            ctx.send_viewport_cmd_to(dialog_id(), egui::ViewportCommand::Focus);
        }
    }

    fn show_notice(&mut self, ctx: &egui::Context, locale: Locale) {
        let id = egui::Id::new("main-notice");
        let Some((message, is_error)) = self.password_notice.as_ref().or(self.flash.as_ref())
        else {
            ctx.data_mut(|data| data.remove::<(egui::Id, Instant)>(id));
            return;
        };
        let text = message.render(locale);
        let key = id.with((&text, is_error));
        let expires = ctx.data_mut(|data| {
            let deadline = || (key, Instant::now() + Duration::from_secs(4));
            let timer = data.get_temp_mut_or_insert_with(id, deadline);
            if timer.0 != key {
                *timer = deadline();
            }
            timer.1
        });
        let remaining = expires.saturating_duration_since(Instant::now());
        // A session lock may hide the screen for longer than the ordinary toast lifetime.
        let dismissible = *is_error || self.password_notice.is_some();
        let mut close = !dismissible && remaining.is_zero();
        if !close {
            if !dismissible {
                ctx.request_repaint_after(remaining);
            }
            egui::Area::new(id)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -18.0])
                .movable(false)
                .show(ctx, |ui| {
                    Frame::popup(ui.style())
                        .corner_radius(window::PANEL_RADIUS)
                        .inner_margin(Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.set_max_width((ctx.content_rect().width() - 72.0).min(540.0));
                            ui.horizontal_wrapped(|ui| {
                                let (icon, color) = if *is_error {
                                    (ActionIcon::Info, ui.visuals().error_fg_color)
                                } else {
                                    (
                                        ActionIcon::Check,
                                        Palette::current(ui.ctx())
                                            .colors(ui.visuals().dark_mode)
                                            .secondary,
                                    )
                                };
                                ui.label(icon.text().color(color));
                                ui.add(egui::Label::new(text.as_ref()).wrap());
                                if dismissible {
                                    close = ui.button(locale.text("close")).clicked();
                                }
                            });
                        });
                });
        }
        if close {
            ctx.data_mut(|data| data.remove::<(egui::Id, Instant)>(id));
            if self.password_notice.take().is_none() {
                self.flash = None;
            }
            ctx.request_repaint();
        }
    }

    fn vault_menu(&mut self, ui: &mut Ui, locale: Locale) {
        let filename = self
            .path
            .as_deref()
            .map(file_label)
            .unwrap_or_else(|| locale.text("file").into());
        let name = filename.strip_suffix(".tockpaste").unwrap_or(&filename);
        let trigger = ui.add(
            Button::new((
                RichText::new(name).size(14.0),
                ActionIcon::ChevronDown.text(),
            ))
            .truncate()
            .frame_when_inactive(false)
            .stroke(egui::Stroke::NONE)
            .corner_radius(9),
        );
        trigger.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                ui.is_enabled(),
                format!("{} · {filename}", locale.text("select_vault")),
            )
        });
        let items = vault_items(locale, self.vault.is_some());
        match menu::popup(ui, &trigger, &items, egui::RectAlign::BOTTOM_START, 210.0) {
            Some(VaultMenuAction::Create) => self.pick_create(),
            Some(VaultMenuAction::Open) => self.pick_open(),
            Some(VaultMenuAction::Backup) => self.backup(),
            #[cfg(target_os = "linux")]
            Some(VaultMenuAction::Quit) => self.quit(ui.ctx()),
            None => {
                if !egui::Popup::is_any_open(ui.ctx()) {
                    trigger
                        .on_hover_text(self.path.as_deref().map(display_path).unwrap_or(filename));
                }
            }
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
        let clock = RecordClock::for_rows(ui, locale);
        record_columns(ui, |columns| {
            let Some(vault) = self.vault.as_ref() else {
                return;
            };
            let records = vault.records();
            let mut action = None;
            let no_matches = {
                let ui = &mut columns[0];
                ui.add_space(9.0);
                ui.horizontal(|ui| {
                    ui.add_space(5.0);
                    ui.spacing_mut().item_spacing.x = 9.0;
                    heading(ui, locale.text("records"));
                    ui.label(RichText::new(count.to_string()).weak())
                        .on_hover_text(
                            Message::new("record_count")
                                .with("count", count.to_string())
                                .render(locale)
                                .as_ref(),
                        );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(5.0);
                        if action_button(ui, ActionIcon::Add, locale.text("add_short"))
                            .on_hover_text(locale.text("add_record"))
                            .clicked()
                        {
                            action = Some(RecordAction::Add);
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = CONTROL_HEIGHT;
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let order_icon = match self.preferences.record_order {
                            RecordOrder::Manual => ActionIcon::Manual,
                            RecordOrder::Alphabetical => ActionIcon::Alphabetical,
                        };
                        let order_button = icon_button(ui, order_icon, locale.text("record_order"));
                        let orders =
                            [RecordOrder::Manual, RecordOrder::Alphabetical].map(|order| {
                                Item::option(
                                    order,
                                    order.label(locale),
                                    order == self.preferences.record_order,
                                )
                            });
                        if let Some(order) = menu::popup(
                            ui,
                            &order_button,
                            &orders,
                            egui::RectAlign::BOTTOM_END,
                            174.0,
                        ) {
                            self.preferences.record_order = order;
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            search_field(
                                ui,
                                &mut self.query,
                                locale.text("search_records"),
                                CONTROL_HEIGHT,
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
                    if self.preferences.record_order == RecordOrder::Manual {
                        action = manual_records(ui, records, indices, &mut self.selected, clock)
                            .or(action.take());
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
                                None,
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
            let height = ui.available_height();
            let display = self
                .preferences
                .code_display
                .for_access(vault.access_mode());
            if no_matches
                || display != CodeDisplay::OnDemand
                || self.revealed_code.as_ref().is_some_and(|grant| {
                    !grant.valid_for(
                        self.selected,
                        &records[self.selected],
                        vault.access_mode(),
                        clock.unix_seconds,
                    )
                })
            {
                self.revealed_code = None;
            }
            if self.quick.is_none()
                && (no_matches
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    || self
                        .pending_copy
                        .is_some_and(|wait| wait.index != self.selected))
            {
                self.pending_copy = None;
            }
            let copied = self.copied.is_some_and(|(index, until)| {
                let left = until.saturating_duration_since(Instant::now());
                if index == self.selected && !left.is_zero() {
                    request_timed_repaint(ui, left);
                    true
                } else {
                    false
                }
            });
            let copy_state = if self.quick.is_none()
                && let Some(wait) = self.pending_copy
            {
                CopyState::Waiting(wait.seconds_left(clock.unix_seconds))
            } else if copied {
                CopyState::Copied
            } else {
                CopyState::Ready
            };
            ScrollArea::vertical()
                .id_salt("record-detail")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let pad = (ui.available_width() * 0.065).round().clamp(16.0, 34.0) as i8;
                    surface(ui)
                        .inner_margin(Margin::symmetric(pad, 18))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.set_min_height((height - 36.0).max(0.0));
                            if no_matches {
                                caption(ui, locale.text("record_details_empty"));
                            } else {
                                action = record_detail(
                                    ui,
                                    &records[self.selected],
                                    clock,
                                    copy_state,
                                    display,
                                    self.revealed_code.is_some(),
                                )
                                .or(action.take());
                            }
                        });
                });
            match action {
                Some(RecordAction::Add) => {
                    self.set_dialog(Dialog::Record(Box::new(RecordDraft::new())))
                }
                Some(RecordAction::Copy) => self.copy_from_main(ui.ctx(), self.selected),
                Some(RecordAction::ToggleCode) => self.toggle_code(ui.ctx()),
                Some(RecordAction::Edit) => self.set_dialog(Dialog::Record(Box::new(
                    RecordDraft::edit(self.selected, &records[self.selected]),
                ))),
                Some(RecordAction::Remove) => self.set_dialog(Dialog::Remove(self.selected)),
                Some(RecordAction::Move { from, to }) => {
                    if let Err(message) = self.move_record(ui.ctx(), from, to) {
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
        if self.quick.is_none() {
            self.poll_copy(ui.ctx());
        }
    }

    pub fn render_dialog(&mut self, root: &egui::Context) {
        let locale = self.locale();
        #[cfg(windows)]
        if std::mem::take(&mut self.try_dialog_hello) {
            let request = match self.dialog.as_ref() {
                Some(Dialog::Unlock(_)) => self.path.clone(),
                Some(Dialog::Open { path, .. }) => Some(path.clone()),
                _ => None,
            };
            if let Some(path) = request
                && self.hello_configured(Some(&path))
            {
                self.hello_unlock(root, UnlockTarget::Dialog, path);
            }
        }
        if self.hello_pending(UnlockTarget::Dialog) {
            return;
        }
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        // Commit the source before sizing the viewport. The click frame still
        // paints the old body, footer and selection as one complete layout.
        if let Dialog::Record(draft) = &mut dialog
            && let Some(source) = draft.pending_source.take()
            && !draft.has_secret()
        {
            draft.source = source;
            draft.input = Zeroizing::default();
            draft.qr = Default::default();
            self.dialog_error = None;
        }
        let (heading, mut size) = match &dialog {
            Dialog::Unlock(_) => (locale.text("unlock_vault"), [462.0, 372.0]),
            Dialog::ConfirmSession(_) => (locale.text("access_mode"), [508.0, 376.0]),
            Dialog::Open { .. } => (locale.text("open_vault"), [476.0, 380.0]),
            Dialog::Create { .. } => (locale.text("create_vault"), [476.0, 465.0]),
            Dialog::Record(draft) => {
                let key = if draft.edit_index.is_some() {
                    "edit_entry"
                } else if draft.has_secret() || draft.qr.has_results() {
                    "review_import"
                } else {
                    "new_record"
                };
                (locale.text(key), record_dialog_size(draft))
            }
            Dialog::Remove(_) => (locale.text("delete_record_question"), [496.0, 350.0]),
            Dialog::Password { .. } => {
                let hello = self.hello_configured(self.path.as_deref());
                (
                    locale.text("change_master_password"),
                    [480.0, if hello { 466.0 } else { 422.0 }],
                )
            }
            #[cfg(windows)]
            Dialog::EnableHello(_) => (locale.text("hello_setup"), [508.0, 376.0]),
        };
        let initial_size = size;
        if let Some(message) = &self.dialog_error {
            let text = message.render(locale);
            let height = root.fonts_mut(|font| {
                font.layout(
                    text.into_owned(),
                    egui::FontId::proportional(14.0),
                    Color32::PLACEHOLDER,
                    size[0] - 66.0,
                )
                .size()
                .y
            });
            size[1] += height + 12.0;
        }
        let title = format!("TockPaste · {heading}");
        let mut closed = false;
        let busy = self.busy();
        let can_cancel = !busy || self.saving_records();
        if root.embed_viewports() {
            let ctx = root;
            let result = egui::Modal::new(egui::Id::new("dialog-embedded")).show(ctx, |ui| {
                ui.set_width(size[0].min(ctx.content_rect().width() - 48.0).max(0.0));
                ui.push_id("form", |ui| {
                    let entered = self.dialog_form(ui, &mut dialog, heading, busy);
                    let (submit, cancel) = self.dialog_actions(ui, &dialog, busy);
                    closed = can_cancel && cancel;
                    if !closed && !busy && (submit || entered) {
                        self.submit_dialog(ctx, &mut dialog);
                    }
                });
            });
            closed |= can_cancel && result.should_close();
        } else {
            root.show_viewport_immediate(
                dialog_id(),
                self.dialog_frame
                    .dialog_viewport(root, dialog_id(), &title, size),
                |root_ui, _| {
                    let ctx = &root_ui.ctx().clone();
                    self.dialog_frame.child(ctx, &title, Some(&self.root_frame));
                    self.dialog_frame
                        .paint_shell(ctx, self.preferences.transparency);
                    if ctx.input(|input| input.viewport().close_requested()) {
                        if !can_cancel {
                            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                        } else {
                            closed = true;
                            return;
                        }
                    }
                    let caption = match &dialog {
                        Dialog::Remove(_) => locale.text("remove_entry"),
                        Dialog::Unlock(_) => "TockPaste",
                        _ => heading,
                    };
                    if window::title_bar(root_ui, locale, caption, false, can_cancel, |_| {}) {
                        closed = true;
                        return;
                    }
                    // A tall validation error must not reserve footer space
                    // for the next form using this same native viewport.
                    let footer = egui::Id::new((
                        "dialog-actions",
                        std::mem::discriminant(&dialog),
                        self.dialog_error.is_some(),
                    ));
                    let (submit, cancel) = egui::Panel::bottom(footer)
                        .show_separator_line(false)
                        .frame(dialog_panel(ctx, true))
                        .show_inside(root_ui, |ui| self.dialog_actions(ui, &dialog, busy))
                        .inner;
                    let entered = egui::CentralPanel::default()
                        .frame(dialog_body_panel(ctx, &dialog))
                        .show_inside(root_ui, |ui| {
                            self.dialog_frame.fade_in(ui);
                            self.dialog_form(ui, &mut dialog, heading, busy)
                        })
                        .inner;
                    closed = can_cancel
                        && (cancel || ctx.input(|input| input.key_pressed(egui::Key::Escape)));
                    if !closed && !busy && (submit || entered) {
                        self.submit_dialog(ctx, &mut dialog);
                    }
                },
            );
        }
        if closed {
            self.cancel_record_save();
            self.dialog_error = None;
            root.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        } else {
            if let Dialog::Record(draft) = &dialog
                && (draft.pending_source.is_some() || record_dialog_size(draft) != initial_size)
            {
                root.request_repaint();
            }
            self.dialog = Some(dialog);
        }
    }

    fn dialog_actions(&self, ui: &mut Ui, dialog: &Dialog, busy: bool) -> (bool, bool) {
        let locale = self.locale();
        if let Some(message) = &self.dialog_error {
            error(ui, message, locale);
        }
        let qr_import = match dialog {
            Dialog::Record(draft) if !draft.has_secret() && draft.source == ImportSource::Qr => {
                Some(&draft.qr)
            }
            _ => None,
        };
        if matches!(dialog, Dialog::Unlock(_)) && !busy && !ui.ctx().embed_viewports() {
            let button = Button::new((
                ActionIcon::Lock.text().color(primary_text_color(ui)),
                RichText::new(locale.text("unlock"))
                    .font(semibold(15.0))
                    .color(primary_text_color(ui)),
            ))
            .fill(ui.visuals().selection.stroke.color)
            .stroke(egui::Stroke::NONE);
            let submit = ui.add_sized([ui.available_width(), 42.0], button).clicked();
            return (submit, false);
        }
        let label = match dialog {
            Dialog::Unlock(_) => locale.text("unlock"),
            Dialog::ConfirmSession(_) => locale.text("continue"),
            Dialog::Open { .. } => locale.text("open"),
            Dialog::Create { .. } => locale.text("create"),
            Dialog::Remove(_) => locale.text("delete"),
            Dialog::Password { .. } => locale.text("change_password"),
            #[cfg(windows)]
            Dialog::EnableHello(_) => locale.text("continue"),
            Dialog::Record(draft) if !draft.has_secret() && draft.source == ImportSource::Link => {
                locale.text("review")
            }
            _ if qr_import.is_some() => locale.text("import"),
            _ => locale.text("save"),
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let action = if matches!(dialog, Dialog::Remove(_)) {
                Button::new(
                    RichText::new(label)
                        .color(ui.visuals().window_fill)
                        .font(semibold(14.0)),
                )
                .fill(ui.visuals().error_fg_color)
                .stroke(egui::Stroke::NONE)
            } else {
                primary_button(ui, label)
            };
            let submit = ui
                .add_enabled(
                    !busy
                        && qr_import.is_none_or(|qr| qr.can_submit(ui.ctx().cumulative_frame_nr())),
                    action.min_size(egui::vec2(108.0, 38.0)),
                )
                .clicked();
            let cancel = ui
                .add_enabled(
                    !busy || self.saving_records(),
                    Button::new(locale.text("cancel")).min_size(egui::vec2(92.0, 38.0)),
                )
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
        let emblem = match dialog {
            Dialog::Unlock(_) => Some(ActionIcon::Lock),
            Dialog::Remove(_) => Some(ActionIcon::Delete),
            _ => None,
        };
        if let Some(icon) = emblem
            && ui.available_height() >= 170.0
        {
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let color = if matches!(dialog, Dialog::Remove(_)) {
                    ui.visuals().error_fg_color
                } else {
                    ui.visuals().selection.stroke.color
                };
                let (badge, _) = ui.allocate_exact_size(Vec2::splat(52.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(badge, 16, color.gamma_multiply(0.13));
                icon.paint(ui.painter(), badge.center(), 26.0, color);
                if let Dialog::Unlock(_) = dialog
                    && let Some(path) = self.path.as_deref()
                {
                    let filename = file_label(path);
                    let name = filename.strip_suffix(".tockpaste").unwrap_or(&filename);
                    ui.add(egui::Label::new(RichText::new(name).font(semibold(22.0))).truncate())
                        .on_hover_text(display_path(path));
                    caption(ui, locale.text("vault_locked"));
                } else {
                    heading(ui, title);
                }
            });
        } else if emblem.is_some() || ui.ctx().embed_viewports() {
            heading(ui, title);
        }
        if let Dialog::Record(draft) = dialog
            && !draft.has_secret()
        {
            Self::record_source(ui, draft, locale, busy);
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
                    Dialog::Unlock(field) => password(
                        ui,
                        field,
                        locale.text("master_password"),
                        &mut self.focus_dialog,
                        locale,
                    ),
                    Dialog::ConfirmSession(field) => {
                        caption(ui, locale.text("confirm_session_hint"));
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
                    Dialog::Record(draft) => Self::record_fields(ui, draft, locale),
                    Dialog::Remove(index) => {
                        if let Some(record) = self
                            .vault
                            .as_ref()
                            .and_then(|vault| vault.records().get(*index))
                        {
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        record.display_name(),
                                        record.account()
                                    ))
                                    .font(semibold(15.0)),
                                );
                                caption(ui, locale.text("delete_record_hint"));
                            });
                        }
                        false
                    }
                    Dialog::Password {
                        current,
                        new,
                        repeat,
                        keep_hello,
                    } => {
                        ui.spacing_mut().item_spacing.y = 8.0;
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
                            let label = locale.text("hello_keep");
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(label).size(14.0));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    settings::switch(ui, keep_hello, true, label);
                                });
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = 20.0;
                            ui.label(
                                ActionIcon::Info
                                    .text()
                                    .color(ui.visuals().weak_text_color()),
                            );
                            caption(ui, locale.text("change_password_hint"));
                        });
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

    fn submit_dialog(&mut self, ctx: &egui::Context, dialog: &mut Dialog) {
        let result = match dialog {
            Dialog::ConfirmSession(field) => {
                if field.value.is_empty() {
                    Err(Message::new("enter_password"))
                } else {
                    self.confirm_session(ctx, std::mem::take(field).value);
                    Ok(())
                }
            }
            Dialog::Unlock(field) => {
                if field.value.is_empty() {
                    Err(Message::new("enter_password"))
                } else {
                    self.unlock(ctx, std::mem::take(field).value);
                    Ok(())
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
                    Ok(())
                }
            }
            Dialog::Create {
                path,
                password: field,
                repeat,
            } => check_password_pair(field, repeat).map(|()| {
                *repeat = PasswordEntry::default();
                self.create(ctx, path.clone(), std::mem::take(field).value);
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
                    })
                }
            }
            #[cfg(windows)]
            Dialog::EnableHello(field) => {
                if field.value.is_empty() {
                    Err(Message::new("enter_password"))
                } else {
                    self.enable_hello(ctx, std::mem::take(field).value);
                    Ok(())
                }
            }
            Dialog::Remove(index) => self.remove(ctx, *index),
            Dialog::Record(draft) if !draft.has_secret() && draft.source == ImportSource::Link => {
                Record::from_uri(&draft.input)
                    .map_err(Message::from)
                    .map(|record| {
                        draft.load_record(record);
                        self.dialog_error = None;
                    })
            }
            Dialog::Record(draft) if !draft.has_secret() && draft.source == ImportSource::Qr => {
                if draft.pending_source.is_none() && draft.qr.can_submit(ctx.cumulative_frame_nr())
                {
                    self.save_import(ctx, &draft.qr.records)
                } else {
                    Ok(())
                }
            }
            Dialog::Record(draft) => self.save_record(ctx, draft),
        };
        if let Err(error) = result {
            self.dialog_error = Some(error);
        }
    }

    fn record_source(ui: &mut Ui, draft: &mut RecordDraft, locale: Locale, busy: bool) {
        let choices = [
            (
                ImportSource::Manual,
                locale.text("record_source_manual"),
                Some(ActionIcon::Key),
            ),
            (
                ImportSource::Link,
                locale.text("record_source_link"),
                Some(ActionIcon::Link),
            ),
            (
                ImportSource::Qr,
                locale.text("record_source_qr"),
                Some(ActionIcon::Qr),
            ),
        ];
        let source = ui
            .add_enabled_ui(!busy, |ui| menu::segments(ui, draft.source, &choices))
            .inner;
        if draft.source != source {
            draft.pending_source = Some(source);
        }
        // The compact link form already has a full item gap above its only field.
        if draft.source != ImportSource::Link {
            ui.add_space(4.0);
        }
    }

    fn record_fields(ui: &mut Ui, draft: &mut RecordDraft, locale: Locale) -> bool {
        if !draft.has_secret() && draft.source == ImportSource::Link {
            return labeled_field(ui, locale.text("otpauth_link"), |ui| {
                sensitive_input(
                    ui,
                    &mut draft.input,
                    "otpauth://totp/…",
                    true,
                    FIELD_PADDING,
                )
                .lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
            });
        }
        text_field(ui, locale.text("service"), &mut draft.service);
        text_field(ui, locale.text("account"), &mut draft.account);
        if !draft.has_secret() {
            labeled_field(ui, locale.text("base32_secret"), |ui| {
                sensitive_input(ui, &mut draft.input, "", true, FIELD_PADDING);
            });
        }
        ui.add_space(4.0);
        let expanded = draft.advanced;
        if disclosure(ui, locale.text("record_advanced"), expanded) {
            draft.advanced = !draft.advanced;
        }
        if expanded {
            text_field(ui, locale.text("record_title"), &mut draft.title);
            ui.horizontal_wrapped(|ui| {
                let algorithms = [Algorithm::Sha1, Algorithm::Sha256, Algorithm::Sha512]
                    .map(|v| Item::option(v, v.label(), v == draft.parameters.algorithm));
                if let Some(new) =
                    menu::dropdown(ui, draft.parameters.algorithm.label(), &algorithms, 116.0)
                {
                    draft.parameters.algorithm = new;
                }
                let digits = [
                    Item::option(6, "6", draft.parameters.digits == 6),
                    Item::option(8, "8", draft.parameters.digits == 8),
                ];
                let label = Message::new("otp_digits")
                    .with("digits", draft.parameters.digits.to_string())
                    .render(locale);
                if let Some(new) = menu::dropdown(ui, &label, &digits, 116.0) {
                    draft.parameters.digits = new;
                }
                ui.add(
                    egui::DragValue::new(&mut draft.parameters.period)
                        .range(5..=300)
                        .suffix(locale.text("seconds_suffix")),
                );
            });
        }
        false
    }

    fn quick_height(&self) -> f32 {
        #[cfg(windows)]
        if self.platform.session_lock_unavailable() {
            return self.quick_body_height() + 60.0;
        }
        self.quick_body_height()
    }

    fn quick_body_height(&self) -> f32 {
        if self.path.is_none() {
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
                [480.0, self.quick_height()],
            )
            .with_always_on_top(),
        )
    }

    pub fn paint_quick(&mut self, root_ui: &mut egui::Ui, class: egui::ViewportClass) -> bool {
        let ctx = &root_ui.ctx().clone();
        let locale = self.locale();
        let native = class != egui::ViewportClass::EmbeddedWindow;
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
            if native {
                self.quick_frame
                    .paint_shell(ctx, self.preferences.transparency);
            }
            if starting_hello || self.hello_pending(UnlockTarget::Quick) {
                if native {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show_inside(root_ui, |ui| {
                            ui.centered_and_justified(busy_spinner);
                        });
                }
            } else if native {
                egui::CentralPanel::default()
                    .frame(
                        Frame::new().inner_margin(Margin::same(INSET + window::frame_inset(ctx))),
                    )
                    .show_inside(root_ui, |ui| {
                        self.quick_frame.fade_in(ui);
                        self.quick_content(ui);
                    });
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
            self.hello_unlock(ctx, UnlockTarget::Quick, path);
        }
        false
    }

    pub(crate) fn open_settings(&mut self, ctx: &egui::Context) {
        if matches!(self.dialog, Some(Dialog::Unlock(_))) && !self.busy() {
            self.dialog = None;
            self.dialog_error = None;
        }
        if self.dialog.is_some() {
            self.show_root(ctx);
            ctx.send_viewport_cmd_to(dialog_id(), egui::ViewportCommand::Focus);
            return;
        }
        self.close_quick();
        self.platform.cancel_hotkey_capture();
        self.page = Page::Settings;
        self.flash = None;
        self.show_root(ctx);
    }

    fn quick_content(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        #[cfg(windows)]
        if self.platform.session_lock_unavailable() {
            error(ui, &Message::new("session_lock_unavailable"), locale);
        }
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
            ui.horizontal(|ui| {
                if primary(ui, locale.text("open_app")).clicked() {
                    self.show_root(ui.ctx());
                    self.close_quick();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, ActionIcon::Settings, locale.text("settings")).clicked() {
                        self.open_settings(ui.ctx());
                    }
                });
            });
            return;
        }
        if self.quick_vault().is_none() {
            let busy = self.busy();
            let quick = self.quick.as_mut().expect("quick shown");
            ui.horizontal(|ui| {
                window::app_mark(ui, 36.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new(locale.text("quick_unlock")).font(semibold(17.0)));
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
            let (submit, settings) = ui
                .horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let settings =
                            icon_button(ui, ActionIcon::Settings, locale.text("settings"))
                                .clicked();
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
                        (clicked, settings)
                    })
                    .inner
                })
                .inner;
            if settings {
                self.open_settings(ui.ctx());
            } else if (enter || submit) && !busy && !quick.password.value.is_empty() {
                self.quick_unlock(ui.ctx());
            }
            return;
        }
        if !waiting && self.finish_code_request(ui.ctx()) {
            ui.ctx().request_repaint();
            return;
        }
        let Some(quick) = self.quick.as_mut() else {
            return;
        };
        ui.spacing_mut().item_spacing.y = QUICK_SECTION_GAP;
        let keys = ui.input_mut(|input| take_quick_keys(&mut input.events));
        let search = quick_search(ui, &mut quick.query, locale);
        if std::mem::take(&mut quick.focus_field) {
            search.request_focus();
        }
        if search.changed() {
            self.pending_copy = None;
            quick.selected = 0;
        }
        let vault = quick
            .session
            .vault(self.vault.as_ref())
            .expect("quick vault checked");
        let records = vault.records();
        let filter_changed =
            quick
                .record_filter
                .update(records, self.preferences.record_order, &quick.query);
        let rows = &quick.record_filter.indices;
        let chosen = apply_quick_keys(&mut quick.selected, rows.len(), &keys);
        if self
            .pending_copy
            .is_some_and(|wait| rows.get(quick.selected) != Some(&wait.index))
        {
            self.pending_copy = None;
        }
        let mut choice = chosen.and_then(|selected| rows.get(selected).copied());
        if let Some(message) = &quick.error {
            error(ui, message, locale);
        }
        let max_height = (ui.available_height() - QUICK_FOOTER_HEIGHT - QUICK_SECTION_GAP).max(0.0);
        ui.scope(|ui| {
            let visuals = ui.visuals_mut();
            let fill = visuals.panel_fill;
            let muted = visuals.weak_text_color();
            visuals.extreme_bg_color = Color32::TRANSPARENT;
            visuals.widgets.inactive.bg_fill = fill.lerp_to_gamma(muted, 0.42);
            visuals.widgets.hovered.bg_fill = fill.lerp_to_gamma(muted, 0.65);
            visuals.widgets.active.bg_fill = muted;
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            const RESULTS: &str = "quick-results";
            if filter_changed {
                // Reset both the offset and any pending scroll to the old selection.
                let id = ui.make_persistent_id(egui::Id::new(RESULTS));
                egui::scroll_area::State::default().store(ui.ctx(), id);
            }
            ScrollArea::vertical()
                .id_salt(RESULTS)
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
                            self.pending_copy
                                .filter(|wait| wait.index == index)
                                .map(|wait| wait.seconds_left(clock.unix_seconds)),
                        );
                        if response.clicked() {
                            quick.selected = position;
                            choice = Some(index);
                        }
                    }
                });
        });
        let settings = quick_controls(ui, !rows.is_empty(), self.pending_copy.is_some(), locale);
        if settings.clicked() || (settings.has_focus() && keys.contains(&egui::Key::Enter)) {
            self.open_settings(ui.ctx());
        } else if !waiting {
            if let Some(index) = choice {
                self.copy_from_quick(ui.ctx(), index);
            }
            self.poll_copy(ui.ctx());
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
    fn native_record_forms_fit_between_tabs_and_actions_at_720p() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        configure_style(&ctx);
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .monitor_size = Some(egui::vec2(1280.0, 720.0));
        let _ = ctx.run_ui(input, |root_ui| {
            let ctx = &root_ui.ctx().clone();
            for (source, advanced) in [
                (ImportSource::Manual, false),
                (ImportSource::Manual, true),
                (ImportSource::Link, false),
            ] {
                let draft = RecordDraft {
                    source,
                    advanced,
                    ..RecordDraft::new()
                };
                let viewport =
                    window::child_viewport(ctx, dialog_id(), "Test", record_dialog_size(&draft));
                check_record_form(draft, viewport.inner_size.unwrap());
            }
        });
    }

    fn check_record_form(draft: RecordDraft, size: Vec2) {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        configure_style(&ctx);
        let locale = Locale::from_code("ru");
        let mut dialog = Dialog::Record(Box::new(draft));
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let _ = ctx.run_ui(input, |root_ui| {
                let ctx = &root_ui.ctx().clone();
                window::title_bar(
                    root_ui,
                    locale,
                    locale.text("new_record"),
                    false,
                    true,
                    |_| {},
                );
                egui::Panel::bottom("actions")
                    .frame(dialog_panel(ctx, true))
                    .show_inside(root_ui, |ui| {
                        ui.add_sized([108.0, 38.0], primary_button(ui, locale.text("review")));
                    });
                egui::CentralPanel::default()
                    .frame(dialog_body_panel(ctx, &dialog))
                    .show_inside(root_ui, |ui| {
                        let Dialog::Record(draft) = &mut dialog else {
                            unreachable!()
                        };
                        TockPaste::record_source(ui, draft, locale, false);
                        let area =
                            ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    TockPaste::record_fields(ui, draft, locale);
                                });
                        assert!(
                            area.content_size.y <= area.inner_rect.height(),
                            "scrollbar at scale {scale}: {} > {}",
                            area.content_size.y,
                            area.inner_rect.height()
                        );
                    });
            });
        }
    }

    #[test]
    fn eye_inside_the_input_toggles_only_the_requested_field() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut fields = [PasswordEntry::default(), PasswordEntry::default()];
        let locale = Locale::from_code("ru");
        let mut render = |events| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        ui.set_width(400.0);
                        for field in &mut fields {
                            assert!(!password(ui, field, "Password", &mut false, locale));
                        }
                    });
                },
            )
        };
        let output = render(Vec::new());
        let eye = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == ActionIcon::Eye.glyph().to_string() => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
            .nth(1)
            .unwrap();
        for pressed in [true, false] {
            let _ = render(vec![
                egui::Event::PointerMoved(eye),
                egui::Event::PointerButton {
                    pos: eye,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        assert!(!fields[0].reveal);
        assert!(fields[1].reveal);
    }

    #[test]
    fn new_record_tabs_resize_vertically_and_keep_advanced_state() {
        let mut draft = RecordDraft::new();
        let manual = record_dialog_size(&draft);
        draft.advanced = true;
        let expanded = record_dialog_size(&draft);
        draft.source = ImportSource::Link;
        let link = record_dialog_size(&draft);
        draft.source = ImportSource::Qr;
        let qr = record_dialog_size(&draft);
        draft.source = ImportSource::Manual;
        assert_eq!(record_dialog_size(&draft), expanded);
        assert!(expanded[1] >= manual[1] + 120.0);
        assert!(link[1] < 300.0);
        for size in [expanded, link, qr] {
            assert_eq!(size[0], manual[0]);
        }
    }
}

#[cfg(test)]
mod quick_tests {
    use super::*;
    use crate::app::{MainFocus, Quick};
    use crate::preferences::Appearance;
    use egui::{Event, Key, Modifiers};

    fn test_context() -> egui::Context {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        ctx
    }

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
            visible_records(&records, RecordOrder::Alphabetical, "  AlPhA "),
            vec![2]
        );
        assert_eq!(visible_records(&records, RecordOrder::Manual, " ЁЛ "), [3]);
    }

    #[test]
    fn record_list_scrolls_to_an_offscreen_selection() {
        let ctx = egui::Context::default();
        let selected = 999;
        for scroll_to_selection in [true, false] {
            let _ = ctx.run_ui(Default::default(), |root_ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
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
    fn record_scrollbar_keeps_its_own_space_on_hover() {
        let ctx = test_context();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let render = |events| {
            let mut area = egui::Rect::NOTHING;
            let mut rows = egui::Rect::NOTHING;
            let _ = ctx.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 300.0),
                    )),
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        area = ui.available_rect_before_wrap();
                        record_scroll_area().show(ui, |ui| {
                            rows = RecordRows::allocate(ui, 34).rect(0);
                        });
                    });
                },
            );
            (area, rows)
        };
        render(vec![]);
        let (area, before) = render(vec![]);
        let pointer = area.right_top() + egui::vec2(-4.0, 10.0);
        let (_, after) = render(vec![egui::Event::PointerMoved(pointer)]);
        assert_eq!(before, after);
        assert!(area.right() - after.right() >= 15.0);
    }

    #[test]
    fn record_columns_share_the_full_height_with_a_consistent_gap() {
        let ctx = test_context();
        for size in [
            egui::vec2(720.0, 490.0),
            egui::vec2(920.0, 604.0),
            egui::vec2(1100.0, 720.0),
        ] {
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        let bounds = ui.available_rect_before_wrap();
                        record_columns(ui, |columns| {
                            let list = columns[0].max_rect();
                            let detail = columns[1].max_rect();
                            assert_eq!(list.y_range(), bounds.y_range());
                            assert_eq!(detail.y_range(), bounds.y_range());
                            assert_eq!(detail.left() - list.right(), 12.0);
                            assert!(list.width() < detail.width());
                            assert!(list.width() >= 300.0);
                        });
                    });
                },
            );
        }
    }

    #[test]
    fn code_visibility_modes_keep_the_eye_and_digits_in_the_code_field() {
        let ctx = test_context();
        let locale = Locale::from_code("ru");
        let record = Record::from_base32(
            "Example",
            "test@example.com",
            "",
            "JBSWY3DPEHPK3PXP",
            tockpaste_core::Parameters {
                digits: 8,
                ..Default::default()
            },
        )
        .unwrap();
        let render = |mode, revealed, now, events| {
            let mut action = None;
            let output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show_inside(root, |ui| {
                        ui.set_width(300.0);
                        let clock = RecordClock {
                            unix_seconds: Some(now),
                            locale,
                        };
                        action =
                            record_detail(ui, &record, clock, CopyState::Ready, mode, revealed);
                    });
                },
            );
            let mut eye = None;
            let mut digits = String::new();
            let mut dots = 0;
            for shape in output.shapes {
                match shape.shape {
                    egui::Shape::Circle(c) if c.radius == 4.3 => dots += 1,
                    egui::Shape::Text(t) => {
                        let label = t.galley.text();
                        if label == ActionIcon::Eye.glyph().to_string()
                            || label == ActionIcon::EyeOff.glyph().to_string()
                        {
                            eye = Some(t.visual_bounding_rect().center());
                        }
                        if t.galley.job.sections[0].format.font_id == semibold(21.0)
                            && label.len() == 1
                        {
                            digits.push_str(label);
                        }
                    }
                    _ => {}
                }
            }
            (action, eye, digits, dots)
        };
        let (_, eye, digits, dots) = render(CodeDisplay::Hidden, true, 29, vec![]);
        assert!(eye.is_none() && digits.is_empty() && dots == 8);
        for now in [29, 30] {
            let (_, eye, digits, dots) = render(CodeDisplay::Always, false, now, vec![]);
            assert!(eye.is_none() && dots == 0);
            assert_eq!(digits, record.code_at(now).as_str());
        }
        for visible in [false, true] {
            let (_, eye, digits, dots) = render(CodeDisplay::OnDemand, visible, 29, vec![]);
            let pos = eye.unwrap();
            assert_eq!(digits.len(), if visible { 8 } else { 0 });
            assert_eq!(dots, if visible { 0 } else { 8 });
            let click = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            render(
                CodeDisplay::OnDemand,
                visible,
                29,
                vec![Event::PointerMoved(pos), click(true)],
            );
            assert!(matches!(
                render(CodeDisplay::OnDemand, visible, 29, vec![click(false)]).0,
                Some(RecordAction::ToggleCode)
            ));
        }
    }

    #[test]
    fn record_detail_keeps_codes_masked_at_minimum_window_size() {
        let ctx = test_context();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 490.0));
        for digits in [6, 8] {
            let record = Record::from_base32(
                "Example",
                "test@example.com",
                "",
                "JBSWY3DPEHPK3PXP",
                tockpaste_core::Parameters {
                    digits,
                    ..Default::default()
                },
            )
            .unwrap();
            for locale in Locale::available() {
                let clock = RecordClock {
                    unix_seconds: Some(11),
                    locale,
                };
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |root_ui| {
                        egui::CentralPanel::default().show_inside(root_ui, |ui| {
                            ui.set_width(300.0);
                            record_detail(
                                ui,
                                &record,
                                clock,
                                CopyState::Ready,
                                CodeDisplay::Hidden,
                                false,
                            );
                        });
                    },
                );
                let text: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some(t.galley.text()),
                        _ => None,
                    })
                    .collect();
                assert!(text.contains(&locale.text("copy_code")));
                assert!(text.contains(&locale.text("parameters")));
                assert!(
                    !text
                        .iter()
                        .any(|label| label.contains(record.code_at(11).as_str()))
                );
                assert_eq!(
                    output
                        .shapes
                        .iter()
                        .filter(|s| matches!(&s.shape,
                    egui::Shape::Circle(c) if (c.radius - 4.3).abs() < 0.01))
                        .count(),
                    usize::from(digits)
                );
            }
        }
    }

    #[test]
    fn inline_wait_fits_the_quick_row_and_copy_button_in_each_language() {
        let ctx = test_context();
        let record = sample_record("Example");
        for locale in Locale::available() {
            for seconds in [2, 1] {
                let clock = RecordClock {
                    unix_seconds: Some(30 - seconds),
                    locale,
                };
                let frame = ctx.run_ui(Default::default(), |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        ui.set_width(360.0);
                        let rows = RecordRows::allocate(ui, 1);
                        record_row(
                            ui,
                            rows.rect(0),
                            rows.id.with(0),
                            &record,
                            true,
                            clock,
                            Some(seconds),
                        );
                        ui.set_width(260.0);
                        assert!(!copy_code_button(ui, locale, CopyState::Waiting(seconds)));
                    });
                });
                let label = waiting_label(locale, seconds);
                let texts = frame
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some(t),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                let waits = texts
                    .iter()
                    .filter(|t| t.galley.text() == label)
                    .collect::<Vec<_>>();
                assert_eq!(waits.len(), 2, "{}", locale.code());
                assert!(waits.iter().all(|t| t.galley.rows.len() == 1));
                let name = texts.iter().find(|t| t.galley.text() == "Example").unwrap();
                assert!(
                    name.visual_bounding_rect().right() + 8.0
                        < waits[0].visual_bounding_rect().left()
                );
                assert!(
                    !texts
                        .iter()
                        .any(|t| t.galley.text() == locale.text("copy_code"))
                );
            }
        }
    }

    #[test]
    fn quick_filter_returns_to_the_first_matching_row_after_scrolling() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quick.tockpaste");
        let mut vault =
            tockpaste_core::Vault::create(&path, "test", dir.path().join("locks")).unwrap();
        vault
            .replace_records(
                (0..200)
                    .map(|i| sample_record(&format!("Row{i:05}")))
                    .collect(),
            )
            .unwrap();
        let ctx = test_context();
        let mut app = TockPaste::new(
            &ctx,
            crate::preferences::Preferences {
                last_file: Some(path),
                hotkey: String::new(),
                show_tray_icon: false,
                ..Default::default()
            },
        );
        app.dialog = None;
        app.vault = Some(vault);
        app.open_quick(&ctx);
        let render = |app: &mut TockPaste, events| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, app.quick_height()),
                )),
                ..Default::default()
            };
            ctx.run_ui(input, |root| {
                egui::CentralPanel::default().show_inside(root, |ui| app.quick_content(ui));
            })
        };
        let visible = |frame: &egui::FullOutput, name: &str| {
            frame.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Text(t)
                    if t.galley.text() == name && s.clip_rect.contains(t.pos))
            })
        };
        render(&mut app, vec![]);
        render(&mut app, vec![]);
        for _ in 0..40 {
            render(&mut app, vec![key_event(Key::ArrowDown, Modifiers::NONE)]);
        }
        for _ in 0..60 {
            render(&mut app, vec![]);
        }
        let before = render(&mut app, vec![]);
        assert!(visible(&before, "Row00040"));
        assert!(!visible(&before, "Row00001"));
        let filtered = render(&mut app, vec![Event::Text("1".into())]);
        let quick = app.quick.as_ref().unwrap();
        assert_eq!(quick.selected, 0);
        assert_eq!(quick.record_filter.indices[quick.selected], 1);
        assert!(visible(&filtered, "Row00001"));
        assert!(visible(&render(&mut app, vec![]), "Row00001"));
    }

    #[test]
    fn pending_copy_preserves_the_list_and_cancels_on_navigation_or_escape() {
        use crate::app::WaitForCode;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.tockpaste");
        let mut vault =
            tockpaste_core::Vault::create(&path, "test password", dir.path().join("locks"))
                .unwrap();
        vault
            .replace_records(vec![sample_record("First"), sample_record("Second")])
            .unwrap();
        let ctx = test_context();
        let mut app = TockPaste::new(
            &ctx,
            crate::preferences::Preferences {
                show_tray_icon: false,
                hotkey: String::new(),
                last_file: Some(path),
                ..Default::default()
            },
        );
        app.dialog = None;
        app.vault = Some(vault);
        // Keep the request pending regardless of the host clock. Never touch the clipboard.
        let wait = WaitForCode::new(0, u64::MAX);
        app.pending_copy = Some(wait);
        app.copy_from_main(&ctx, 0);
        assert!(app.quick_viewport(&ctx).is_none());
        assert_eq!(app.pending_copy.unwrap().expires_at, wait.expires_at);
        app.open_quick(&ctx);
        assert!(app.pending_copy.is_none());
        let height = app.quick_height();
        let render = |app: &mut TockPaste, key| {
            let input = egui::RawInput {
                events: vec![key_event(key, Modifiers::NONE)],
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, height),
                )),
                ..Default::default()
            };
            ctx.run_ui(input, |root_ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| app.quick_content(ui));
            })
        };
        app.pending_copy = Some(wait);
        let frame = render(&mut app, Key::Enter);
        assert_eq!(app.quick_height(), height);
        assert_eq!(app.pending_copy.unwrap().expires_at, wait.expires_at);
        for label in [
            "First",
            "Second",
            &waiting_label(app.locale(), 2),
            app.locale().text("cancel"),
        ] {
            assert!(
                frame
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label)),
                "{label}"
            );
        }
        render(&mut app, Key::ArrowDown);
        assert!(app.pending_copy.is_none());
        assert_eq!(app.quick.as_ref().unwrap().selected, 1);
        app.pending_copy = Some(WaitForCode::new(1, u64::MAX));
        render(&mut app, Key::Escape);
        assert!(app.pending_copy.is_none() && app.quick.is_none());
    }

    #[test]
    fn countdown_ring_and_seconds_unit_stay_aligned() {
        let ctx = test_context();
        let rect =
            egui::Rect::from_min_size(egui::pos2(16.0, 16.0), egui::vec2(COUNTDOWN_WIDTH, 24.0));
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            for language in ["ru", "en", "tr", "ja", "ko", "zh-cn"] {
                let locale = Locale::from_code(language);
                let mut reference = None;
                for seconds in [300, 100, 99, 11, 10, 9, 3, 1, 30] {
                    let mut input = egui::RawInput::default();
                    input
                        .viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(scale);
                    let output = ctx.run_ui(input, |ui| {
                        paint_countdown(ui.painter(), rect, seconds, 300, locale);
                    });
                    let ring = output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Circle(c) => Some(c),
                            _ => None,
                        })
                        .unwrap();
                    let label = output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Text(t) => Some(t),
                            _ => None,
                        })
                        .unwrap();
                    let anchors = (ring.center, label.pos);
                    assert_eq!(anchors, *reference.get_or_insert(anchors));
                    let number = output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Text(t) if t.galley.text() == seconds.to_string() => {
                                Some(t)
                            }
                            _ => None,
                        })
                        .unwrap();
                    assert!(
                        number.pos.x >= ring.center.x + ring.radius + 2.0,
                        "{language} {seconds} {scale}: {:?}",
                        number.pos
                    );
                }
            }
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
        let ctx = test_context();
        for (now, locale, label) in [(44, "ru", "1"), (45, "ru", "45"), (45, "en", "45")] {
            let clock = RecordClock {
                unix_seconds: Some(now),
                locale: Locale::from_code(locale),
            };
            let frame = ctx.run_ui(Default::default(), |root_ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
                    let rows = RecordRows::allocate(ui, 1);
                    record_row(
                        ui,
                        rows.rect(0),
                        rows.id.with(0),
                        &record,
                        true,
                        clock,
                        None,
                    );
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
            for expected in [label, clock.locale.text("seconds_suffix").trim()] {
                assert_eq!(
                    frame.shapes.iter().filter(|shape| matches!(&shape.shape, egui::epaint::Shape::Text(text) if text.galley.text() == expected)).count(),
                    2
                );
            }
        }
    }

    #[test]
    fn row_highlight_survives_press_and_animates_selection_on_release() {
        let ctx = test_context();
        ctx.all_styles_mut(|style| style.animation_time = 0.15);
        let records = [sample_record("First"), sample_record("Second")];
        let mut selected = 0;
        let mut time = 0.0;
        let mut render = |events| {
            time += 0.025;
            let mut row = egui::Rect::NOTHING;
            let frame = ctx.run_ui(
                egui::RawInput {
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show_inside(root, |ui| {
                        ui.spacing_mut().item_spacing.y = ROW_GAP;
                        record_scroll_area().show(ui, |ui| {
                            row = egui::Rect::from_min_size(
                                ui.next_widget_position() + egui::vec2(0.0, ROW_HEIGHT + ROW_GAP),
                                egui::vec2(ui.available_width(), ROW_HEIGHT),
                            );
                            manual_records(
                                ui,
                                &records,
                                &[0, 1],
                                &mut selected,
                                RecordClock {
                                    unix_seconds: Some(0),
                                    locale: Locale::from_code("en"),
                                },
                            );
                        });
                    });
                },
            );
            let mut fill = Color32::TRANSPARENT;
            let mut marker = 0.0;
            for shape in frame.shapes {
                if let egui::Shape::Rect(rect) = shape.shape {
                    if rect.rect == row && rect.fill != Color32::TRANSPARENT {
                        fill = rect.fill;
                    }
                    if rect.rect.width() == 3.0 && row.contains(rect.rect.center()) {
                        marker = rect.rect.height();
                    }
                }
            }
            (row.center(), selected, fill, marker)
        };
        let pos = render(vec![]).0;
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(vec![Event::PointerMoved(pos)]);
        for _ in 0..6 {
            render(vec![]);
        }
        let hover = render(vec![]).2;
        assert_eq!(hover.a(), 255);
        let (_, index, down, marker) = render(vec![button(true)]);
        assert_eq!((index, marker), (0, 0.0));
        assert_ne!(down, hover);
        assert_eq!(down.a(), 255);
        for _ in 0..8 {
            assert_eq!(render(vec![]).2.a(), 255);
        }
        let (_, index, up, marker) = render(vec![button(false)]);
        assert_eq!(index, 1);
        assert_eq!(up.a(), 255);
        assert!(marker > 0.0 && marker < 29.0);
        for _ in 0..10 {
            render(vec![]);
        }
        assert_eq!(render(vec![]).3, 29.0);
    }

    #[test]
    fn only_the_grip_drags_and_nearby_records_slide_into_place() {
        check_grip_drag(0.15);
    }

    #[test]
    fn dragging_with_motion_disabled_moves_nearby_records_immediately() {
        check_grip_drag(0.0);
    }

    fn check_grip_drag(animation_time: f32) {
        let ctx = test_context();
        ctx.all_styles_mut(|style| style.animation_time = animation_time);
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
            let frame = ctx.run_ui(
                egui::RawInput {
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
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
        let target_y = initial_y - ROW_HEIGHT - ROW_GAP;
        if animation_time == 0.0 {
            assert_eq!(sliding_y, target_y);
        } else {
            assert!(sliding_y < initial_y && sliding_y > target_y);
        }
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
            let ctx = test_context();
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
                let _ = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(420.0, 300.0),
                        )),
                        events,
                        time: Some(time),
                        ..Default::default()
                    },
                    |root_ui| {
                        egui::CentralPanel::default().show_inside(root_ui, |ui| {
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
    fn palettes_update_both_modes_and_child_window_icons() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let mut images = std::collections::HashSet::new();
        for palette in Palette::ALL {
            apply_palette(&ctx, palette);
            assert_eq!(Palette::current(&ctx), palette);
            let icon = palette.icon();
            assert_eq!((icon.width, icon.height), (256, 256));
            assert!(images.insert(icon.rgba.clone()));
            let child = window::child_viewport(&ctx, quick_id(), "Quick", [480.0, 240.0]);
            assert!(std::sync::Arc::ptr_eq(&icon, &child.icon.unwrap()));
            for (mode, dark) in [(Appearance::Dark, true), (Appearance::Light, false)] {
                mode.apply(&ctx);
                let colors = palette.colors(dark);
                let visuals = &ctx.global_style().visuals;
                assert_eq!(visuals.panel_fill, colors.background);
                assert_eq!(visuals.window_fill, colors.surface);
                assert_eq!(visuals.text_color(), colors.text);
                assert_eq!(visuals.weak_text_color(), colors.muted);
                assert_eq!(visuals.selection.stroke.color, colors.accent);
            }
        }
    }

    #[test]
    fn switching_appearance_updates_the_window_and_input_palette() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        Appearance::Dark.apply(&ctx);
        let dark = &ctx.global_style().visuals;
        assert!(dark.dark_mode);
        assert_eq!(dark.panel_fill, Palette::Sand.colors(true).background);
        assert_ne!(dark.extreme_bg_color, dark.panel_fill);
        Appearance::Light.apply(&ctx);
        let light = &ctx.global_style().visuals;
        assert!(!light.dark_mode);
        assert_eq!(light.panel_fill, Palette::Sand.colors(false).background);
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
            let output = ctx.run_ui(egui::RawInput::default(), |root_ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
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
                [search_hint, "Сервис или аккаунт"]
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
        let output = ctx.run_ui(
            egui::RawInput {
                events: vec![key_event(Key::A, Modifiers::COMMAND), Event::Copy],
                ..Default::default()
            },
            |root_ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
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
    fn quick_settings_opens_the_main_window_without_unlocking_a_vault() {
        let ctx = egui::Context::default();
        let preferences = crate::preferences::Preferences {
            show_tray_icon: false,
            hotkey: String::new(),
            last_file: Some("example.tockpaste".into()),
            ..Default::default()
        };
        let mut app = TockPaste::new(&ctx, preferences);
        app.dialog = None;
        for path in [Some("example.tockpaste".into()), None] {
            app.path = path;
            app.page = Page::Entries;
            app.quick = Some(Quick::default());
            let mut render = |events| {
                ctx.run_ui(
                    egui::RawInput {
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(480.0, app.quick_height()),
                        )),
                        ..Default::default()
                    },
                    |root_ui| {
                        egui::CentralPanel::default()
                            .show_inside(root_ui, |ui| app.quick_content(ui));
                    },
                )
            };
            let output = render(Vec::new());
            let gear = ActionIcon::Settings.glyph().to_string();
            let pos = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == gear => {
                        Some(text.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .expect("settings button");
            let click = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            render(vec![Event::PointerMoved(pos), click(true)]);
            let output = render(vec![click(false)]);
            assert!(app.page == Page::Settings);
            assert!(app.quick.is_none() && app.vault.is_none());
            assert!(
                output.viewport_output[&egui::ViewportId::ROOT]
                    .commands
                    .contains(&egui::ViewportCommand::Visible(true))
            );
        }
    }

    #[test]
    fn title_icons_stay_centered_at_each_display_scale() {
        let ctx = test_context();
        let icons = [
            ActionIcon::Search,
            ActionIcon::Lock,
            ActionIcon::Back,
            ActionIcon::Settings,
        ];
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let mut buttons = [egui::Rect::NOTHING; 4];
            for hover in [None, Some(2), Some(0), Some(1), Some(3)] {
                let mut input = egui::RawInput::default();
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                input.screen_rect = Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 490.0),
                ));
                if let Some(i) = hover {
                    input.events.push(Event::PointerMoved(buttons[i].center()));
                }
                let output = ctx.run_ui(input, |ui| {
                    window::title_bar(ui, Locale::from_code("ru"), "TockPaste", true, true, |ui| {
                        ui.spacing_mut().button_padding = egui::vec2(9.0, 7.0);
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (rect, icon) in buttons.iter_mut().zip(icons) {
                            *rect = title_icon_button(ui, icon, "Action").rect;
                        }
                    });
                });
                if let Some(i) = hover {
                    let background = output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Rect(r) if r.rect == buttons[i] => Some(r),
                            _ => None,
                        })
                        .expect("title action hover background");
                    assert_eq!(background.stroke, egui::Stroke::NONE);
                    assert_eq!(
                        background.fill,
                        ctx.global_style().visuals.widgets.hovered.bg_fill
                    );
                }
                for (rect, icon) in buttons.iter().zip(icons) {
                    let glyph = icon.glyph().to_string();
                    let ink = output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Text(t) if t.galley.text() == glyph => {
                                Some(t.visual_bounding_rect())
                            }
                            _ => None,
                        })
                        .unwrap();
                    let offset = (ink.center() - rect.center()) * scale;
                    assert!(
                        offset.x.abs() <= 0.51 && offset.y.abs() <= 0.51,
                        "{scale}: {glyph} {offset:?}, {ink:?}, {rect:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn quick_arrows_share_an_axis_and_mirror_at_fractional_scales() {
        let center = egui::pos2(11.25, 16.75);
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let [shaft, head] = arrow_paths(center, scale, true);
            let [down, bottom] = arrow_paths(center, scale, false);
            assert_eq!(shaft[2], head[1]);
            assert!(shaft.iter().all(|p| p.x == head[1].x));
            assert!((head[0].x + head[2].x - 2.0 * head[1].x).abs() < 0.0001);
            assert_eq!(head[0].y, head[2].y);
            for (a, b) in shaft.iter().chain(&head).zip(down.iter().chain(&bottom)) {
                assert_eq!(a.x, b.x);
                assert!((a.y + b.y - 2.0 * shaft[1].y).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn quick_footer_keeps_settings_accessible_with_or_without_results() {
        let ctx = test_context();
        for locale in Locale::available() {
            for can_copy in [false, true] {
                let mut settings = egui::Rect::NOTHING;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(411.0, QUICK_FOOTER_HEIGHT + 16.0),
                    )),
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        let bounds = ui.available_rect_before_wrap();
                        let button = quick_controls(ui, can_copy, false, locale);
                        assert!(button.enabled() && button.sense.senses_click());
                        settings = button.rect;
                        assert!(bounds.expand(1.0).contains_rect(settings));
                    });
                });
                assert!(!output.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Text(t) if matches!(t.galley.text(), "↑" | "↓"))));
                for hint in ["Enter", locale.text("copy_code")] {
                    let label = output.shapes.iter().find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.text() == hint => Some(text),
                        _ => None,
                    });
                    assert!(label.unwrap().visual_bounding_rect().right() < settings.left());
                }
            }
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
