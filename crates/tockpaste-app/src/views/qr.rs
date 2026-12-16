use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{self, Align, Button, Layout, Rect, RichText, ScrollArea, Ui, vec2};

use super::{
    ActionIcon, Item, Locale, Message, RecordDraft, TockPaste, busy_spinner, caption, error, menu,
    otp_parameters, semibold, window,
};
use crate::camera::{self, CameraScan};
use crate::qr_import::QrImport;

const CAMERA_BUTTON_HEIGHT: f32 = 38.0;
// Fit a 16:9 frame across the 442-point content area without resizing the dialog.
const PANEL_HEIGHT: f32 = 249.0;

enum ImageAction {
    Browse,
    Drop(Vec<PathBuf>),
}

fn file_target(ui: &mut Ui, rect: Rect, locale: Locale) -> (bool, Option<ImageAction>) {
    let response = ui
        .interact(rect, ui.id().with("qr-images"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            locale.text("qr_image_title"),
        )
    });
    if !ui.is_enabled() {
        return (false, None);
    }
    let (hovering, dropping) = ui.input(|input| {
        (
            !input.raw.hovered_files.is_empty(),
            !input.raw.dropped_files.is_empty(),
        )
    });
    if hovering {
        ui.ctx().request_repaint_after(Duration::from_millis(32));
    }
    if (hovering || dropping)
        && ui.input(|input| {
            // Some window systems only identify the target viewport.
            window::file_drag_position(input).is_none_or(|pos| rect.contains(pos))
        })
    {
        let action = dropping.then(|| {
            ImageAction::Drop(ui.input_mut(|input| {
                input
                    .raw
                    .dropped_files
                    .drain(..)
                    .filter_map(|file| file.path)
                    .collect()
            }))
        });
        return (true, action);
    }
    (
        response.hovered() || response.has_focus(),
        response.clicked().then_some(ImageAction::Browse),
    )
}

fn drop_hint(ui: &Ui, rect: Rect, locale: Locale) {
    let painter = ui.painter().with_clip_rect(rect);
    let width = (rect.width() - 24.0).max(0.0);
    let title = painter.layout(
        locale.text("qr_drop").to_owned(),
        semibold(14.0),
        ui.visuals().text_color(),
        width,
    );
    let formats = painter.layout(
        locale.text("qr_image_filter").to_owned(),
        egui::FontId::proportional(13.5),
        ui.visuals().weak_text_color(),
        width,
    );
    let both = title.size().y + 6.0 + formats.size().y;
    let show_formats = rect.height() >= both + 8.0;
    let show_icon = rect.height() >= both + 80.0;
    let mut y = rect.center().y - if show_formats { both } else { title.size().y } * 0.5;
    if show_icon {
        y += 30.0;
        ActionIcon::Qr.paint(
            &painter,
            egui::pos2(rect.center().x, y - 36.0),
            48.0,
            ui.visuals().selection.stroke.color,
        );
    }
    let paint = |line: std::sync::Arc<egui::Galley>, y| {
        painter.galley(
            egui::pos2(rect.center().x - line.size().x * 0.5, y),
            line,
            ui.visuals().text_color(),
        );
    };
    if show_formats {
        paint(formats, y + title.size().y + 6.0);
    }
    paint(title, y);
}

fn progress(ui: &mut Ui, preview: Rect, text: String) {
    let spinner = 24.0_f32.min(preview.height());
    let gap = 10.0;
    let label = ui.painter().layout(
        text,
        egui::FontId::proportional(13.5),
        ui.visuals().weak_text_color(),
        (preview.width() - spinner - gap).max(0.0),
    );
    let size = egui::vec2(spinner + gap + label.size().x, spinner.max(label.size().y));
    let row = egui::Rect::from_center_size(preview.center(), size);
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(row)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row_ui.shrink_clip_rect(preview);
    row_ui.spacing_mut().interact_size.y = spinner;
    row_ui.spacing_mut().item_spacing.x = gap;
    busy_spinner(&mut row_ui);
    row_ui.label(label);
}

fn camera_image(ui: &Ui, rect: Rect, texture: &egui::TextureHandle) {
    let source = texture.size_vec2();
    let scale = (rect.width() / source.x).min(rect.height() / source.y);
    let bounds = Rect::from_center_size(rect.center(), source * scale);
    egui::Image::from_texture(texture)
        .corner_radius(window::PANEL_RADIUS)
        .paint_at(ui, bounds);
}

fn image_panel(ui: &mut Ui, qr: &QrImport, locale: Locale) -> Option<ImageAction> {
    let gap = ui.spacing().item_spacing.y;
    let controls = if camera::AVAILABLE {
        CAMERA_BUTTON_HEIGHT + gap
    } else {
        0.0
    };
    let available = (ui.available_height() - controls).max(0.0);
    let details = if qr.has_results() || !qr.errors.is_empty() {
        (available * 0.45).min(156.0) + gap
    } else {
        0.0
    };
    let height = (available - details).clamp(0.0, PANEL_HEIGHT);
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let (highlight, action) = if qr.image_progress().is_none() {
        file_target(ui, rect, locale)
    } else {
        (false, None)
    };
    let accent = ui.visuals().selection.stroke.color;
    ui.painter()
        .rect_filled(rect, window::PANEL_RADIUS, ui.visuals().extreme_bg_color);
    if let Some((finished, total)) = qr.image_progress() {
        progress(ui, rect, format!("{finished} / {total}"));
    } else if let Some(camera) = &qr.camera {
        if let Some(message) = &camera.error {
            let color = ui.visuals().error_fg_color;
            let label = ui.painter().layout(
                message.render(locale).into_owned(),
                egui::FontId::proportional(14.0),
                color,
                (rect.width() - 24.0).max(0.0),
            );
            ui.painter().with_clip_rect(rect).galley(
                rect.center() - label.size() * 0.5,
                label,
                color,
            );
        } else if let Some(texture) = &camera.preview {
            camera_image(ui, rect, texture);
        } else {
            progress(ui, rect, locale.text("camera_connecting").to_owned());
        }
    } else {
        drop_hint(ui, rect, locale);
    }
    if highlight {
        ui.painter().rect(
            rect,
            window::PANEL_RADIUS,
            accent.gamma_multiply(0.07),
            egui::Stroke::new(1.5_f32, accent),
            egui::StrokeKind::Inside,
        );
    }
    action
}

fn camera_controls(ui: &mut Ui, qr: &mut QrImport, locale: Locale) -> Result<bool, Message> {
    let width = ui.available_width();
    let Some(camera) = qr.camera.as_mut() else {
        let start = Button::new((ActionIcon::Camera.text(), locale.text("camera_start")));
        if ui.add_sized([width, CAMERA_BUTTON_HEIGHT], start).clicked() {
            qr.errors.clear();
            qr.camera = Some(CameraScan::start(ui.ctx())?);
            return Ok(true);
        }
        return Ok(false);
    };
    let mut selected = None;
    let stop = ui
        .horizontal(|ui| {
            if camera.devices.len() > 1 {
                let devices: Vec<_> = camera
                    .devices
                    .iter()
                    .enumerate()
                    .map(|(index, name)| Item::option(index, name, camera.selected() == index))
                    .collect();
                let device_width = (width - ui.spacing().item_spacing.x) * 0.55;
                selected = menu::dropdown(
                    ui,
                    &camera.devices[camera.selected()],
                    &devices,
                    device_width,
                );
            }
            ui.add_sized(
                [ui.available_width(), CAMERA_BUTTON_HEIGHT],
                Button::new(locale.text("camera_stop")).truncate(),
            )
            .clicked()
        })
        .inner;
    if stop {
        qr.finish_scan(ui.ctx().cumulative_frame_nr());
    } else if let Some(index) = selected.filter(|&index| index != camera.selected()) {
        camera.switch(index);
        qr.errors.clear();
    } else {
        return Ok(false);
    }
    Ok(true)
}

fn results(ui: &mut Ui, qr: &QrImport, locale: Locale) {
    if !qr.has_results() && qr.errors.is_empty() {
        return;
    }
    let missing_parts = qr.missing_parts().map(|(missing, examples)| {
        let indices = examples
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let suffix = if missing > examples.len() { "…" } else { "" };
        Message::new("qr_missing")
            .with("missing", missing.to_string())
            .with("indices", indices)
            .with("suffix", suffix)
            .render(locale)
    });
    ScrollArea::vertical()
        .id_salt("qr-results")
        .max_height(ui.available_height())
        .show(ui, |ui| {
            for message in &qr.errors {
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
                            .with("count", qr.records.len().to_string())
                            .render(locale)
                            .as_ref(),
                    )
                    .strong(),
                );
                for record in qr.records.iter() {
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

impl TockPaste {
    pub(super) fn qr_fields(&mut self, ui: &mut Ui, draft: &mut RecordDraft) {
        let locale = self.locale();
        let frame = ui.ctx().cumulative_frame_nr();
        let qr = &mut draft.qr;
        // Paint the old tab for one last frame without applying late scan results.
        let leaving = draft.pending_source.is_some() || self.saving_records();
        if !leaving && qr.image_progress().is_some() {
            qr.poll_images(frame);
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
        if let Some(reason) = qr.blocking_error() {
            error(ui, &reason, locale);
            if ui.button(locale.text("restart_import")).clicked() {
                *qr = QrImport::default();
                self.dialog_error = None;
                ui.ctx().request_repaint();
            }
            return;
        }
        let mut codes = qr
            .camera
            .as_mut()
            .filter(|_| !leaving)
            .map(|camera| camera.poll(ui.ctx()))
            .unwrap_or_default();
        let action = image_panel(ui, qr, locale);
        if camera::AVAILABLE {
            let controls = ui
                .add_enabled_ui(
                    !leaving && qr.image_progress().is_none() && action.is_none(),
                    |ui| camera_controls(ui, qr, locale),
                )
                .inner;
            match controls {
                Ok(false) => {}
                result => {
                    codes.clear();
                    self.dialog_error = result.err();
                    ui.ctx().request_repaint();
                }
            }
        }
        if leaving {
            results(ui, qr, locale);
            return;
        }
        if let Some(action) = action {
            let paths = match action {
                ImageAction::Browse => rfd::FileDialog::new()
                    .set_title(locale.text("qr_image_title"))
                    .add_filter(locale.text("qr_image_filter"), &["png", "jpg", "jpeg"])
                    .pick_files(),
                ImageAction::Drop(paths) => Some(paths),
            };
            if let Some(paths) = paths {
                if paths.is_empty() {
                    self.dialog_error = Some(Message::new("qr_image_open_error"));
                } else {
                    qr.finish_scan(frame);
                    codes.clear();
                    self.dialog_error = qr.start_images(paths).err();
                }
                ui.ctx().request_repaint();
            }
        }
        if qr.add_camera_codes(&codes) {
            qr.finish_scan(frame);
            ui.ctx().request_repaint();
        }
        if let Some(record) = qr.take_single_standard_record() {
            *qr = QrImport::default();
            draft.load_record(record);
            return;
        }
        results(ui, qr, locale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::configure_style;
    use egui::{Color32, Frame};

    const CAMERA_WIDTH: f32 = 442.0;

    #[test]
    fn only_a_click_inside_the_panel_requests_the_file_picker() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let render = |events| {
            let mut action = None;
            let _ = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    action = image_panel(ui, &QrImport::default(), Locale::from_code("en"));
                },
            );
            action
        };
        assert!(render(vec![]).is_none());
        for (y, inside) in [(270.0, false), (100.0, true)] {
            let pos = egui::pos2(100.0, y);
            let click = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            assert!(render(vec![egui::Event::PointerMoved(pos), click(true)]).is_none());
            assert_eq!(
                matches!(render(vec![click(false)]), Some(ImageAction::Browse)),
                inside
            );
        }
    }

    #[test]
    fn dropping_images_on_video_stops_capture_and_decodes_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = TockPaste::new(
            &ctx,
            crate::preferences::Preferences {
                show_tray_icon: false,
                hotkey: String::new(),
                last_file: Some(dir.path().join("test.tockpaste")),
                ..Default::default()
            },
        );
        let mut draft = RecordDraft::new();
        draft.source = crate::app::ImportSource::Qr;
        draft.qr.camera = Some(CameraScan::simulated());
        let files = ["a.png", "b.jpg"].map(|name| {
            let path = dir.path().join(name);
            let code = format!("otpauth://totp/Example:{name}?secret=JBSWY3DPEHPK3PXP");
            qrcode::QrCode::new(code.as_bytes())
                .unwrap()
                .render::<image::Luma<u8>>()
                .min_dimensions(350, 350)
                .build()
                .save(&path)
                .unwrap();
            egui::DroppedFile {
                path: Some(path),
                ..Default::default()
            }
        });
        for (y, enabled) in [(270.0, true), (100.0, false), (100.0, true)] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(CAMERA_WIDTH, 300.0),
                )),
                events: vec![egui::Event::PointerMoved(egui::pos2(50.0, y))],
                dropped_files: files.to_vec(),
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                ui.add_enabled_ui(enabled, |ui| app.qr_fields(ui, &mut draft));
            });
            let accepted = enabled && y < 249.0;
            assert_eq!(draft.qr.camera.is_none(), accepted);
            assert_eq!(draft.qr.image_progress().is_some(), accepted);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while draft.qr.image_progress().is_some() {
            assert!(std::time::Instant::now() < deadline);
            draft.qr.poll_images(10);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(draft.qr.errors.is_empty());
        assert_eq!(
            draft
                .qr
                .records
                .iter()
                .map(|record| record.account())
                .collect::<Vec<_>>(),
            ["a.png", "b.jpg"]
        );
    }

    #[test]
    fn camera_modes_use_the_same_panel_and_control_row() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        let locale = Locale::from_code("ru");
        let mut qr = QrImport::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(CAMERA_WIDTH, 300.0));
        let mut expected = None;
        for mode in 0..4 {
            match mode {
                1 => qr.camera = Some(CameraScan::simulated()),
                2 | 3 => {
                    let camera = qr.camera.as_mut().unwrap();
                    camera.devices.push(format!("Camera {mode}"));
                    camera.preview = Some(ctx.load_texture(
                        "sample",
                        egui::ColorImage::filled([320, 240], Color32::BLACK),
                        egui::TextureOptions::LINEAR,
                    ));
                }
                _ => {}
            }
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    image_panel(ui, &qr, locale);
                    let panel = ui.min_rect();
                    if let Some(expected) = expected {
                        assert_eq!(panel, expected);
                    } else {
                        expected = Some(panel);
                    }
                    assert!(!camera_controls(ui, &mut qr, locale).unwrap());
                    assert!(screen.expand(1.0).contains_rect(ui.min_rect()));
                },
            );
            let has_label = |key| {
                output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == locale.text(key)))
            };
            assert_eq!(has_label("qr_drop"), mode == 0);
            assert_eq!(has_label("camera_stop"), mode != 0);
            assert_eq!(has_label("camera_connecting"), mode == 1);
            assert_eq!(
                output.shapes.iter().any(
                    |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Camera 2")
                ),
                mode == 3
            );
        }
    }

    #[test]
    fn camera_connection_group_is_centered_in_the_preview() {
        let ctx = egui::Context::default();
        configure_style(&ctx);
        for locale in Locale::available() {
            let screen =
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(CAMERA_WIDTH, 266.0));
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show_inside(root_ui, |ui| {
                            progress(ui, screen, locale.text("camera_connecting").to_owned())
                        });
                },
            );
            let label = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == locale.text("camera_connecting") => {
                        Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
                .unwrap();
            let group = label.with_min_x(label.left() - 24.0 - 10.0);
            assert!(group.center().distance(screen.center()) <= 1.0);
        }
    }

    #[test]
    fn camera_uses_the_full_content_width_at_the_original_aspect_ratio() {
        let ctx = egui::Context::default();
        for [w, h] in [[1280, 720], [320, 240]] {
            let texture = ctx.load_texture(
                "sample",
                egui::ColorImage::filled([w, h], Color32::BLACK),
                egui::TextureOptions::LINEAR,
            );
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(CAMERA_WIDTH, 450.0),
                    )),
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show_inside(root_ui, |ui| {
                            camera_image(ui, ui.available_rect_before_wrap(), &texture);
                        });
                },
            );
            let preview = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill_texture_id() == texture.id() => Some(r.rect),
                    _ => None,
                })
                .unwrap();
            assert!((preview.width() - CAMERA_WIDTH).abs() <= 1.0);
            assert!((preview.height() - CAMERA_WIDTH * h as f32 / w as f32).abs() <= 1.0);
            assert!(
                !output
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(_)))
            );
        }
    }

    #[test]
    fn camera_preview_and_error_fit_above_the_dialog_footer() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "test-camera",
            egui::ColorImage::filled([1280, 720], Color32::BLACK),
            egui::TextureOptions::LINEAR,
        );
        let mut qr = QrImport::default();
        let mut camera = CameraScan::simulated();
        camera.preview = Some(texture.clone());
        qr.camera = Some(camera);
        let message = "Версия экспорта Google Authenticator 3 не поддерживается";
        qr.errors
            .push(Message::new("migration_version").with("version", 3.to_string()));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(440.0, 210.0));
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |root_ui| {
                egui::Panel::bottom("actions")
                    .exact_size(50.0)
                    .show_inside(root_ui, |ui| {
                        ui.label("Импортировать");
                    });
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
                    let locale = Locale::from_code("ru");
                    image_panel(ui, &qr, locale);
                    camera_controls(ui, &mut qr, locale).unwrap();
                    results(ui, &qr, locale);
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
        assert!(error.shape.visual_bounding_rect().top() > bounds.bottom());
        assert!(bounds.bottom() <= screen.bottom() - 50.0);
    }
}
