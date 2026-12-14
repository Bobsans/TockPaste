use super::{
    ActionIcon, Dialog, Item, Locale, Page, PasswordEntry, TockPaste, about_id, caption, dialog_id,
    icon_button, menu, primary_button, primary_text_color, quick_id, semibold, surface, window,
};
use crate::locale::AUTO_LANGUAGE;
use crate::palette::Palette;
use crate::preferences::Appearance;
#[cfg(windows)]
use crate::system_unlock;
use eframe::egui::{self, Align, Button, Color32, Layout, Margin, RichText, ScrollArea, Ui};
use tockpaste_core::AccessMode;

const LANGUAGE_WIDTH: f32 = 176.0;

pub(super) fn switch(
    ui: &mut Ui,
    checked: &mut bool,
    enabled: bool,
    label: &str,
) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, mut response) =
            ui.allocate_exact_size(egui::vec2(42.0, 24.0), egui::Sense::click());
        if response.clicked() {
            *checked = !*checked;
            response.mark_changed();
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, *checked, label)
        });
        let t = ui.ctx().animate_bool(response.id, *checked);
        let accent = ui.visuals().selection.stroke.color;
        let paper = ui.visuals().window_fill;
        let fill = paper
            .lerp_to_gamma(ui.visuals().text_color(), 0.20)
            .lerp_to_gamma(accent, t);
        ui.painter().rect_filled(rect, 12, fill);
        ui.painter().circle_filled(
            egui::pos2(rect.left() + 12.0 + 18.0 * t, rect.center().y),
            9.0,
            Color32::WHITE.lerp_to_gamma(primary_text_color(ui), t),
        );
        if response.has_focus() || response.hovered() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                14,
                egui::Stroke::new(1.0_f32, accent),
                egui::StrokeKind::Outside,
            );
        }
        response
    })
    .inner
}

fn shortcut_button(ui: &mut Ui, label: &str) -> egui::Response {
    let labels: Vec<_> = label
        .split('+')
        .map(|key| {
            ui.painter().layout_no_wrap(
                key.trim().to_owned(),
                egui::FontId::proportional(13.0),
                ui.visuals().text_color(),
            )
        })
        .collect();
    let width = labels.iter().map(|key| key.size().x + 22.0).sum::<f32>();
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width.min(ui.available_width()), 36.0),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let active = response.hovered() || response.has_focus();
    let mut x = rect.right();
    for key in labels.into_iter().rev() {
        let w = key.size().x + 16.0;
        let keycap = egui::Rect::from_center_size(
            egui::pos2(x - w * 0.5, rect.center().y),
            egui::vec2(w, 27.0),
        );
        ui.painter().rect(
            keycap,
            6,
            if active {
                ui.visuals().selection.bg_fill
            } else {
                ui.visuals().extreme_bg_color
            },
            ui.visuals().widgets.noninteractive.bg_stroke,
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            keycap.center() - key.size() * 0.5,
            key,
            ui.visuals().text_color(),
        );
        x -= w + 6.0;
    }
    response
}

fn transparency_control(ui: &mut Ui, value: &mut u8) -> egui::Response {
    const WIDTH: f32 = 176.0;
    const HEIGHT: f32 = 36.0;
    const MAX: u8 = 46;
    let (row, _) = ui.allocate_exact_size(egui::vec2(242.0, HEIGHT), egui::Sense::hover());
    let field = row.with_max_x(row.left() + 52.0);
    let track = row.with_min_x(row.right() - WIDTH);
    // Keep egui's slider semantics, keyboard steps and hit testing while
    // drawing the thumb and the numeric field on the same axis.
    let slider = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(track)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().slider_width = WIDTH;
                ui.spacing_mut().interact_size.y = HEIGHT;
                ui.set_opacity(0.0);
                ui.add(
                    egui::Slider::new(value, 0..=MAX)
                        .handle_shape(egui::style::HandleShape::Circle)
                        .step_by(2.0)
                        .show_value(false),
                )
            },
        )
        .inner;
    let percent = ui.place(
        field,
        egui::DragValue::new(value)
            .range(0..=MAX)
            .speed(0.2)
            .suffix("%"),
    );
    let radius = track.height() / 2.5;
    let rail = egui::Rect::from_center_size(track.center(), egui::vec2(WIDTH - 2.0 * radius, 4.0));
    let x = egui::lerp(rail.x_range(), f32::from(*value) / f32::from(MAX));
    let center = egui::pos2(x, row.center().y);
    let accent = ui.visuals().selection.stroke.color;
    let base = ui
        .visuals()
        .window_fill
        .lerp_to_gamma(ui.visuals().text_color(), 0.20);
    let painter = ui.painter();
    painter.rect_filled(rail, 2, base);
    if *value > 0 {
        painter.rect_filled(rail.with_max_x(x), 2, accent);
    }
    let highlighted = slider.hovered() || slider.has_focus() || slider.dragged();
    if highlighted {
        painter.circle_filled(center, 13.0, accent.gamma_multiply(0.15));
    }
    painter.circle_filled(
        center + egui::vec2(0.0, 1.0),
        9.5,
        Color32::from_black_alpha(35),
    );
    painter.circle_filled(center, 9.0, accent);
    painter.circle_filled(
        center,
        if highlighted { 4.5 } else { 5.5 },
        ui.visuals().window_fill,
    );
    slider.union(percent)
}

fn palette_picker(ui: &mut Ui, locale: Locale, selected: &mut Palette) {
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.spacing_mut().button_padding = egui::Vec2::splat(5.0);
    for palette in Palette::ALL.into_iter().rev() {
        let label = palette.label(locale);
        let active = palette == *selected;
        let texture = window::icon_texture(ui.ctx(), palette);
        let image = egui::Image::new((texture.id(), egui::Vec2::splat(26.0))).alt_text(label);
        let mut button = Button::new(image)
            .min_size(egui::Vec2::splat(36.0))
            .corner_radius(10)
            .frame_when_inactive(active);
        if active {
            button = button
                .fill(ui.visuals().selection.bg_fill)
                .stroke(ui.visuals().selection.stroke);
        }
        let response = ui.add(button).on_hover_text(label);
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                active,
                label,
            )
        });
        if response.clicked() {
            *selected = palette;
        }
    }
    ui.label(RichText::new(selected.label(locale)).color(ui.visuals().weak_text_color()));
}

fn setting_row(ui: &mut Ui, icon: ActionIcon, label: &str, action: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 11.0;
        ui.label(icon.text().color(ui.visuals().weak_text_color()));
        ui.label(RichText::new(label).size(14.0));
        ui.with_layout(Layout::right_to_left(Align::Center), action);
    });
}

impl TockPaste {
    pub(super) fn settings(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        let compact = ui.available_height() < 492.0;
        surface(ui)
            .inner_margin(Margin::symmetric(24, if compact { 10 } else { 18 }))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let height =
                    (ui.available_height() - ui.spacing().item_spacing.y - 5.0 - 38.0).max(0.0);
                ScrollArea::vertical()
                    .id_salt("settings-body")
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let spacing = ui.spacing_mut();
                        spacing.interact_size.y = 36.0;
                        spacing.button_padding.y = if compact { 5.0 } else { 7.0 };
                        let desktop = cfg!(any(windows, target_os = "linux", target_os = "macos"));
                        let desktop_height = if desktop { 72.0 } else { 0.0 };
                        let gaps = if desktop { 13.0 } else { 11.0 };
                        spacing.item_spacing.y = if compact {
                            ((height - 349.0 - desktop_height) / gaps).clamp(2.0, 11.0)
                        } else {
                            ((height - 346.0 - desktop_height) / gaps).clamp(6.0, 17.0)
                        };
                        ui.label(RichText::new(locale.text("application")).font(semibold(18.0)));
                        self.application_settings(ui, locale);
                        ui.add_space(6.0);
                        ui.label(RichText::new(locale.text("security")).font(semibold(18.0)));
                        self.security_settings(ui, locale);
                    });
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_sized(
                            [142.0, 38.0],
                            Button::new((ActionIcon::Info.text(), locale.text("about"))),
                        )
                        .clicked()
                    {
                        self.open_about(ui.ctx());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_sized([100.0, 38.0], primary_button(ui, locale.text("done")))
                            .clicked()
                        {
                            self.platform.cancel_hotkey_capture();
                            self.page = Page::Entries;
                        }
                    });
                });
            });
    }

    fn application_settings(&mut self, ui: &mut Ui, locale: Locale) {
        let old = self.preferences.appearance;
        let old_palette = self.preferences.palette;
        let mut save_transparency = false;
        setting_row(ui, ActionIcon::Theme, locale.text("theme"), |ui| {
            // This end-aligned row lays out its controls from right to left.
            self.preferences.appearance = menu::segments(
                ui,
                old,
                &[
                    (Appearance::Dark, Appearance::Dark.label(locale), None),
                    (Appearance::Light, Appearance::Light.label(locale), None),
                    (Appearance::System, locale.text("language_auto"), None),
                ],
            );
        });
        setting_row(ui, ActionIcon::Image, locale.text("palette"), |ui| {
            palette_picker(ui, locale, &mut self.preferences.palette);
        });
        setting_row(ui, ActionIcon::Language, locale.text("language"), |ui| {
            let auto = self.preferences.language == AUTO_LANGUAGE;
            let current = if auto { AUTO_LANGUAGE } else { locale.code() };
            let mut items = vec![Item::option(
                AUTO_LANGUAGE,
                locale.text("language_auto"),
                auto,
            )];
            items.extend(
                Locale::available()
                    .map(|lang| Item::option(lang.code(), lang.name(), lang.code() == current)),
            );
            let label = if auto {
                locale.text("language_auto")
            } else {
                locale.name()
            };
            if let Some(new) = menu::dropdown(ui, label, &items, LANGUAGE_WIDTH)
                && new != current
            {
                self.set_language(ui.ctx(), new);
            }
        });
        self.hotkey_setting(ui);
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        {
            use crate::platform::autostart;
            let label = locale.text("autostart");
            let mut requested = None;
            #[cfg(target_os = "linux")]
            let confirming = self.autostart_replacement.is_some();
            #[cfg(not(target_os = "linux"))]
            let confirming = false;
            setting_row(ui, ActionIcon::Power, label, |ui| {
                let state = *self
                    .autostart
                    .get_or_insert_with(|| autostart::enabled().map_err(|_| ()));
                let mut enabled = state.unwrap_or(false);
                let toggle = switch(ui, &mut enabled, state.is_ok() && !confirming, label);
                if state.is_err() {
                    toggle.on_disabled_hover_text(locale.text("autostart_error"));
                } else if toggle.changed() {
                    requested = Some(enabled);
                }
            });
            #[cfg(target_os = "linux")]
            if confirming {
                ui.label(locale.text("autostart_replace_hint"));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(locale.text("cancel")).clicked() {
                        self.autostart_replacement = None;
                    }
                    if ui.button(locale.text("autostart_replace")).clicked() {
                        requested = Some(true);
                    }
                });
            }
            if let Some(enabled) = requested {
                #[cfg(target_os = "linux")]
                let result = autostart::set(enabled, self.autostart_replacement.take().as_deref())
                    .map(|replacement| {
                        self.autostart_replacement = replacement;
                        self.autostart_replacement.is_none()
                    });
                #[cfg(not(target_os = "linux"))]
                let result = autostart::set(enabled).map(|()| true);
                match result {
                    Ok(true) => self.autostart = Some(Ok(enabled)),
                    Ok(false) => {}
                    Err(_) => {
                        self.autostart = None;
                        self.flash = Some((crate::locale::Message::new("autostart_error"), true));
                    }
                }
                ui.ctx().request_repaint();
            }
            let label = locale.text("show_tray_icon");
            setting_row(ui, ActionIcon::Window, label, |ui| {
                let mut visible = self.preferences.show_tray_icon;
                if switch(ui, &mut visible, true, label).changed() {
                    if self.platform.set_tray_visible(visible) {
                        self.preferences.show_tray_icon = visible;
                        self.save_preferences();
                    } else {
                        self.flash = Some((crate::locale::Message::new("tray_icon_error"), true));
                    }
                }
                #[cfg(target_os = "linux")]
                if self.platform.tray_unavailable() {
                    let error = locale.text("tray_icon_error");
                    ui.add(
                        egui::Label::new(
                            RichText::new(error)
                                .size(12.5)
                                .color(ui.visuals().error_fg_color),
                        )
                        .truncate(),
                    )
                    .on_hover_text(error);
                }
            });
        }
        if self.root_frame.glass {
            setting_row(ui, ActionIcon::Layers, locale.text("transparency"), |ui| {
                let slider = transparency_control(ui, &mut self.preferences.transparency);
                save_transparency =
                    slider.drag_stopped() || (slider.changed() && !slider.dragged());
                if slider.changed() {
                    ui.ctx().request_repaint();
                }
            });
        }
        let palette = self.preferences.palette;
        if old_palette != palette {
            super::apply_palette(ui.ctx(), palette);
            ui.ctx().send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::Icon(Some(palette.icon())),
            );
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            self.platform.set_palette(palette);
            ui.ctx().request_repaint();
        }
        if old != self.preferences.appearance || old_palette != palette || save_transparency {
            self.preferences.appearance.apply(ui.ctx());
            ui.ctx().request_repaint_of(quick_id());
            ui.ctx().request_repaint_of(dialog_id());
            ui.ctx().request_repaint_of(about_id());
            self.save_preferences();
        }
    }

    fn security_settings(&mut self, ui: &mut Ui, locale: Locale) {
        if let Some(old) = self.vault.as_ref().map(|vault| vault.access_mode()) {
            #[cfg(windows)]
            self.hello_setting(ui);
            let mut every = old == AccessMode::EveryRequest;
            let label = locale.text("password_per_code");
            setting_row(ui, ActionIcon::Key, label, |ui| {
                switch(ui, &mut every, !self.busy(), label).on_hover_text(locale.text(if every {
                    "access_every_request"
                } else {
                    "access_session"
                }));
            });
            if every != (old == AccessMode::EveryRequest) {
                self.toggle_per_code();
            }
            setting_row(
                ui,
                ActionIcon::Shield,
                locale.text("master_password"),
                |ui| {
                    if ui.button(locale.text("change_password")).clicked() {
                        self.set_dialog(Dialog::Password {
                            current: PasswordEntry::default(),
                            new: PasswordEntry::default(),
                            repeat: PasswordEntry::default(),
                            keep_hello: self.hello_configured(self.path.as_deref()),
                        });
                    }
                },
            );
        } else {
            caption(
                ui,
                locale.text(if self.path.is_some() {
                    "unlock_first"
                } else {
                    "quick_needs_vault"
                }),
            );
        }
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
        use system_unlock::Availability;
        let status = self.hello_availability.poll(ui.ctx());
        let available = status == Some(Availability::Available);
        setting_row(ui, ActionIcon::Hello, "Windows Hello", |ui| {
            let can_change = !self.busy() && (configured || available);
            if switch(ui, &mut enabled, can_change, locale.text("hello_unlock"))
                .on_hover_text(locale.text("hello_description"))
                .changed()
            {
                if enabled {
                    self.set_dialog(Dialog::EnableHello(PasswordEntry::default()));
                } else {
                    self.disable_hello();
                }
            }
            if status.is_none() {
                super::busy_spinner(ui);
            } else if !available {
                if ui.small_button(locale.text("retry")).clicked() {
                    self.hello_availability.invalidate();
                    ui.ctx().request_repaint();
                }
                let hint = locale.text(match status {
                    Some(Availability::NotConfigured) => "hello_windows_settings",
                    Some(Availability::Unavailable) => "hello_unavailable",
                    _ => "hello_check_failed",
                });
                ui.add(egui::Label::new(RichText::new(hint).weak().size(12.5)).truncate())
                    .on_hover_text(hint);
            } else if legacy
                && ui
                    .add_enabled(!self.busy(), Button::new(locale.text("hello_reconfigure")))
                    .on_hover_text(locale.text("hello_legacy"))
                    .clicked()
            {
                self.set_dialog(Dialog::EnableHello(PasswordEntry::default()));
            }
        });
    }

    fn hotkey_setting(&mut self, ui: &mut Ui) {
        let locale = self.locale();
        let capture = self.platform.hotkey_capture_text();
        setting_row(
            ui,
            ActionIcon::Keyboard,
            locale.text("quick_access"),
            |ui| {
                #[cfg(target_os = "linux")]
                if self.platform.hotkey_pending() {
                    super::busy_spinner(ui);
                    return;
                }
                #[cfg(target_os = "linux")]
                let unassigned = self.platform.needs_shortcut();
                #[cfg(not(target_os = "linux"))]
                let unassigned = false;
                let label = match capture.as_deref() {
                    Some("") => locale.text("shortcut_press"),
                    Some(binding) => binding,
                    None if unassigned => locale.text("shortcut_set"),
                    None => self.hotkey_label(),
                };
                let field = if capture.is_some() {
                    ui.add_sized([180.0, 36.0], Button::selectable(true, label).truncate())
                        .on_hover_text(label)
                } else if unassigned {
                    ui.button((ActionIcon::Keyboard.text(), label))
                        .on_hover_text(locale.text("shortcut_hint"))
                } else {
                    shortcut_button(ui, label).on_hover_text(locale.text("global_shortcut"))
                };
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
                if self.platform.hotkey_error().is_some()
                    && capture.is_none()
                    && icon_button(ui, ActionIcon::Search, locale.text("find_and_copy")).clicked()
                {
                    self.open_quick(ui.ctx());
                }
                let hint = if capture.is_some() {
                    Some((
                        locale.text("shortcut_hint").into(),
                        ui.visuals().weak_text_color(),
                    ))
                } else {
                    self.hotkey_capture_error
                        .as_ref()
                        .or_else(|| self.platform.hotkey_error())
                        .map(|message| (message.render(locale), ui.visuals().error_fg_color))
                };
                if let Some((text, color)) = hint {
                    ui.add(
                        egui::Label::new(RichText::new(text.as_ref()).size(12.5).color(color))
                            .truncate(),
                    )
                    .on_hover_text(text.as_ref());
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_selector_displays_the_full_language_name() {
        let ctx = egui::Context::default();
        crate::views::configure_style(&ctx);
        let locale = Locale::from_code("pt-br");
        for system_fonts in [true, false] {
            if !system_fonts {
                ctx.set_fonts(crate::views::icons::bundled_fonts(locale.code()));
            }
            let frame = ctx.run_ui(Default::default(), |root_ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| {
                    ui.set_width(420.0);
                    setting_row(ui, ActionIcon::Language, locale.text("language"), |ui| {
                        let option = Item::option(locale.code(), locale.name(), true);
                        menu::dropdown(ui, locale.name(), &[option], LANGUAGE_WIDTH);
                    });
                });
            });
            assert!(
                frame.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Text(t) if t.galley.text() == locale.name() && !t.galley.elided
                )),
                "{}",
                locale.name()
            );
        }
    }

    #[test]
    fn palette_previews_select_the_matching_hourglass() {
        let ctx = egui::Context::default();
        crate::views::configure_style(&ctx);
        let locale = Locale::from_code("ru");
        let mut selected = Palette::Sand;
        let mut render = |events| {
            let frame = ctx.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(460.0, 100.0),
                    )),
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        setting_row(ui, ActionIcon::Image, locale.text("palette"), |ui| {
                            palette_picker(ui, locale, &mut selected);
                        });
                    });
                },
            );
            (
                ctx.tessellate(frame.shapes, frame.pixels_per_point),
                selected,
            )
        };
        let (shapes, _) = render(vec![]);
        let mut previous = 0.0;
        for palette in Palette::ALL {
            let id = window::icon_texture(&ctx, palette).id();
            let bounds = shapes
                .iter()
                .find_map(|s| match &s.primitive {
                    egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == id => {
                        Some(mesh.calc_bounds())
                    }
                    _ => None,
                })
                .expect("visible hourglass preview");
            assert!(bounds.left() > previous && bounds.width() >= 25.0);
            previous = bounds.right();
            let pos = bounds.center();
            render(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                render(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }]);
            }
            assert_eq!(render(vec![]).1, palette);
        }
    }

    #[test]
    fn transparency_field_and_rail_share_an_axis_and_accept_pointer_input() {
        let ctx = egui::Context::default();
        crate::views::configure_style(&ctx);
        let mut value = 0;
        let mut render = |events| {
            let mut bounds = egui::Rect::NOTHING;
            let frame = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show_inside(root_ui, |ui| {
                        setting_row(ui, ActionIcon::Layers, "Transparency", |ui| {
                            bounds = transparency_control(ui, &mut value).rect;
                        });
                    });
                },
            );
            let center = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Circle(c) if c.radius == 9.0 => Some(c.center),
                    _ => None,
                })
                .unwrap();
            assert!((center.y - bounds.center().y).abs() <= 0.5);
            (bounds, value)
        };
        let (bounds, _) = render(vec![]);
        let pos = egui::pos2(bounds.right() - 3.0, bounds.center().y);
        let _ = render(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            render(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert_eq!(render(vec![]).1, 46);
    }
}
