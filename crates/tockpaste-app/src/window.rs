use crate::locale::Locale;
use crate::palette::Palette;
use eframe::egui::{
    self, Align, Button, Color32, Layout, Rect, RichText, Sense, Stroke, Ui, Vec2, ViewportCommand,
    ViewportId, WidgetInfo, WidgetType, vec2,
};

#[cfg(windows)]
mod copy_toast;
#[cfg(windows)]
pub use copy_toast::DesktopCopyToast;

const HEADER_HEIGHT: f32 = 56.0;
pub const GUTTER: i8 = 18;
// Match Windows 11's standard rounded frame, including at fractional DPI.
pub const PANEL_RADIUS: u8 = if cfg!(windows) { 8 } else { 12 };

// Leave transparent pixels outside the client-side frame for the drop shadow.
fn shadow_space() -> i8 {
    #[cfg(target_os = "linux")]
    if crate::platform::composited() {
        return 14;
    }
    0
}

pub fn outer_size(size: [f32; 2]) -> Vec2 {
    Vec2::from(size) + Vec2::splat(2.0 * f32::from(shadow_space()))
}

pub fn frame_inset(ctx: &egui::Context) -> i8 {
    if shadow_space() == 0
        || ctx.embed_viewports()
        || ctx.input(|i| {
            i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true)
        })
    {
        0
    } else {
        shadow_space()
    }
}

pub fn motion_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
        };
        let mut enabled = 1_i32;
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            );
        }
        enabled != 0
    }
    #[cfg(not(windows))]
    true
}

pub fn viewport(title: &str, palette: Palette) -> egui::ViewportBuilder {
    let builder = egui::ViewportBuilder::default();
    #[cfg(target_os = "linux")]
    let builder = builder.with_app_id(crate::platform::APP_ID);
    builder
        .with_title(title)
        .with_decorations(false)
        .with_transparent(cfg!(windows) || shadow_space() > 0)
        .with_icon(palette.icon())
}

pub fn child_viewport(
    ctx: &egui::Context,
    id: ViewportId,
    title: &str,
    preferred_size: [f32; 2],
) -> egui::ViewportBuilder {
    // The transparent shadow fits inside the desktop margins. Limit the
    // visible frame first so the shadow never takes space from the form.
    let visible_size = ctx.input(|input| {
        let size = Vec2::from(preferred_size);
        input.viewport().monitor_size.map_or(size, |monitor| {
            size.min((monitor - vec2(48.0, 90.0)).max(vec2(300.0, 180.0)))
        })
    });
    let size = outer_size(visible_size.into());
    let mut builder = viewport(title, Palette::current(ctx))
        .with_inner_size(size)
        .with_taskbar(false)
        .with_window_type(egui::X11WindowType::Utility)
        .with_visible(false)
        .with_resizable(false);
    if let Some(parent) = ctx.input(|input| input.viewport().outer_rect) {
        // Updating the position in a viewport builder moves an already open window.
        let position = ctx.data_mut(|data| {
            *data.get_temp_mut_or_insert_with(id.0, || parent.center() - size / 2.0)
        });
        builder = builder.with_position(position);
    }
    builder
}

pub fn forget_child_position(ctx: &egui::Context, id: ViewportId) {
    ctx.data_mut(|data| data.remove::<egui::Pos2>(id.0));
}

pub fn file_drag_position(input: &egui::InputState) -> Option<egui::Pos2> {
    // OLE owns the pointer during a drag. winit delivers file events without coordinates.
    #[cfg(windows)]
    if let Some(viewport) = input.viewport().inner_rect
        && let Some([x, y]) = native::cursor_position()
    {
        let screen = vec2(x as f32, y as f32) / input.pixels_per_point();
        return Some((screen - viewport.min.to_vec2()).to_pos2());
    }
    input.pointer.hover_pos()
}

pub fn background_opacity(transparency: u8) -> f32 {
    1.0 - f32::from(transparency.min(46)) / 100.0
}

fn shell_color(base: Color32, glass: bool, transparency: u8) -> Color32 {
    if glass {
        base.gamma_multiply(background_opacity(transparency))
    } else {
        base
    }
}

pub fn app_mark(ui: &mut Ui, size: f32) {
    let texture = icon_texture(ui.ctx(), Palette::current(ui.ctx()), size);
    ui.image((texture.id(), Vec2::splat(size)));
}

pub fn icon_texture(ctx: &egui::Context, palette: Palette, size: f32) -> egui::TextureHandle {
    // egui-wgpu uploads only one mip level, so downsample at the display scale.
    let pixels = (size * ctx.pixels_per_point()).round().max(1.0) as u32;
    let id = egui::Id::new(("tockpaste-app-mark", palette, pixels));
    ctx.data(|data| data.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let texture = ctx.load_texture(
                "tockpaste-app-mark",
                palette.icon_image(pixels),
                egui::TextureOptions::LINEAR,
            );
            ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        })
}

#[derive(Clone, Copy)]
enum Control {
    Close,
    Minimize,
    Maximize,
    Restore,
}

impl Control {
    fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Close => locale.text("close"),
            Self::Minimize => locale.text("minimize"),
            Self::Maximize => locale.text("maximize"),
            Self::Restore => locale.text("restore"),
        }
    }
}

fn control(ui: &mut Ui, locale: Locale, control: Control, enabled: bool) -> bool {
    let response = ui.add_enabled(
        enabled,
        Button::new("").min_size(vec2(34.0, 32.0)).frame(false),
    );
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, control.label(locale)));
    let response = response.on_hover_text(control.label(locale));
    let close = matches!(control, Control::Close);
    let painter = ui.painter();
    if response.hovered() {
        let fill = if close {
            Color32::from_rgb(181, 39, 67)
        } else {
            ui.visuals().widgets.hovered.bg_fill
        };
        painter.rect_filled(response.rect, egui::CornerRadius::same(7), fill);
    }
    let fg = if close && response.hovered() {
        Color32::WHITE
    } else if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    let stroke = Stroke::new(1.25_f32, fg);
    let c = response.rect.center();
    let square = Rect::from_center_size(c, vec2(10.0, 9.0));
    match control {
        Control::Close => {
            painter.line_segment([c - vec2(4.0, 4.0), c + vec2(4.0, 4.0)], stroke);
            painter.line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], stroke);
        }
        Control::Minimize => {
            painter.line_segment([c - vec2(5.0, 0.0), c + vec2(5.0, 0.0)], stroke);
        }
        Control::Maximize => {
            painter.rect_stroke(square, 0, stroke, egui::StrokeKind::Inside);
        }
        Control::Restore => {
            let front = square.translate(vec2(-1.5, 1.5));
            let back = square.translate(vec2(1.5, -1.5));
            painter.line_segment([back.left_top(), back.right_top()], stroke);
            painter.line_segment([back.right_top(), back.right_bottom()], stroke);
            painter.rect_stroke(front, 0, stroke, egui::StrokeKind::Inside);
        }
    }
    response.clicked()
}

pub fn drag_area(ui: &Ui, rect: Rect, main: bool) {
    if !rect.is_positive() {
        return;
    }
    let drag = ui.interact(rect, ui.id().with("drag"), Sense::click_and_drag());
    if main && drag.double_clicked() {
        let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

pub fn title_bar(
    root_ui: &mut Ui,
    locale: Locale,
    brand: &str,
    main: bool,
    can_close: bool,
    actions: impl FnOnce(&mut Ui),
) -> bool {
    let ctx = &root_ui.ctx().clone();
    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
    let inset = frame_inset(ctx);
    egui::Panel::top("window-title")
        .exact_size(HEADER_HEIGHT + f32::from(inset))
        .show_separator_line(false)
        .frame(
            // Panel deducts only inner margins from its exact height.
            // An outer top margin would reserve the Linux shadow twice.
            egui::Frame::new().inner_margin(egui::Margin {
                top: 8 + inset,
                bottom: 8,
                left: GUTTER + inset,
                right: GUTTER + inset,
            }),
        )
        .show_inside(root_ui, |ui| {
            let mut closed = false;
            ui.horizontal_centered(|ui| {
                let drag_left = ui.next_widget_position().x;
                app_mark(ui, 25.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(brand).font(crate::views::icons::semibold(15.0)),
                    )
                    .selectable(false),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if control(ui, locale, Control::Close, can_close) {
                        closed = true;
                    }
                    if main {
                        if control(
                            ui,
                            locale,
                            if maximized {
                                Control::Restore
                            } else {
                                Control::Maximize
                            },
                            true,
                        ) {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                        }
                        if control(ui, locale, Control::Minimize, true) {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                        ui.add_space(12.0);
                    }
                    actions(ui);
                    let mut bar = ui.max_rect();
                    bar.min.x = drag_left;
                    bar.max.x = ui.next_widget_position().x;
                    drag_area(ui, bar, main);
                });
            });
            closed
        })
        .inner
}

pub fn resize_main(ctx: &egui::Context) {
    if ctx.input(|input| input.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(pointer) = ctx.input(|input| input.pointer.hover_pos()) else {
        return;
    };
    let rect = ctx.viewport_rect().shrink(f32::from(frame_inset(ctx)));
    let (x, y) = (
        edge(pointer.x, rect.left(), rect.right()),
        edge(pointer.y, rect.top(), rect.bottom()),
    );
    use egui::{CursorIcon as Cursor, ResizeDirection as Resize};
    let (direction, cursor) = match (x, y) {
        (-1, -1) => (Resize::NorthWest, Cursor::ResizeNwSe),
        (1, -1) => (Resize::NorthEast, Cursor::ResizeNeSw),
        (-1, 1) => (Resize::SouthWest, Cursor::ResizeNeSw),
        (1, 1) => (Resize::SouthEast, Cursor::ResizeNwSe),
        (-1, _) => (Resize::West, Cursor::ResizeHorizontal),
        (1, _) => (Resize::East, Cursor::ResizeHorizontal),
        (_, -1) => (Resize::North, Cursor::ResizeVertical),
        (_, 1) => (Resize::South, Cursor::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|input| input.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

fn edge(value: f32, min: f32, max: f32) -> i8 {
    if value - min <= 6.0 {
        -1
    } else if max - value <= 6.0 {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn icon_edges_are_antialiased_at_small_sizes() {
        for palette in Palette::ALL {
            for size in [16, 20, 24, 25, 26, 32, 36, 48, 64] {
                let image = palette.icon_image(size);
                let center = size as usize / 2;
                assert_eq!(image[(0, 0)], Color32::TRANSPARENT);
                assert_eq!(image[(center, center)].a(), 255);
                assert!(image.pixels.iter().any(|p| (32..=223).contains(&p.a())));
                assert!(
                    image
                        .pixels
                        .iter()
                        .all(|p| p.r().max(p.g()).max(p.b()) <= p.a())
                );
            }
        }
    }

    #[test]
    fn icon_textures_follow_physical_pixel_size() {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.25);
        let _ = ctx.run_ui(input, |ui| {
            let header = icon_texture(ui.ctx(), Palette::Sand, 25.0);
            let about = icon_texture(ui.ctx(), Palette::Sand, 48.0);
            assert_eq!(header.size(), [31; 2]);
            assert_eq!(about.size(), [60; 2]);
            assert_eq!(
                header.id(),
                icon_texture(ui.ctx(), Palette::Sand, 25.0).id()
            );
        });
    }

    #[test]
    fn only_a_composited_backdrop_allows_translucency() {
        for dark in [true, false] {
            let base = Palette::Sand.colors(dark).background;
            assert_eq!(shell_color(base, false, 44), base);
            assert_eq!(shell_color(base, true, 0), base);
            assert_eq!(shell_color(base, true, 20).a(), 204);
            assert_eq!(shell_color(base, true, 44).a(), 143);
            assert_eq!(shell_color(base, true, 255), shell_color(base, true, 46));
        }
    }

    #[test]
    #[cfg(windows)]
    fn activation_style_updates_cannot_reintroduce_the_native_caption() {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GWL_STYLE, GetWindowLongW, SetWindowLongW, WS_CAPTION,
            WS_OVERLAPPEDWINDOW, WS_SYSMENU, WS_THICKFRAME,
        };
        // A hidden test window exercises the same style messages as a winit
        // activation change without touching the application or its vault.
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                null(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                500,
                300,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!hwnd.is_null());
            let mut frame = NativeFrame::default();
            native::apply(&mut frame, hwnd as isize, None, false);
            SetWindowLongW(hwnd, GWL_STYLE, WS_OVERLAPPEDWINDOW as i32);
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            DestroyWindow(hwnd);
            assert_eq!(style & WS_CAPTION, 0);
            assert_eq!(
                style & (WS_THICKFRAME | WS_SYSMENU),
                WS_THICKFRAME | WS_SYSMENU
            );
        }
    }

    #[test]
    fn title_bar_drags_from_the_icon_and_name_but_not_action_buttons() {
        for (start_x, should_drag) in [
            (Some(f32::from(GUTTER) + 14.0), true),
            (Some(f32::from(GUTTER) + 52.0), true),
            (None, false),
        ] {
            let ctx = egui::Context::default();
            crate::views::configure_style(&ctx);
            let action_center = std::cell::Cell::new(egui::Pos2::ZERO);
            let render = |events| {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(720.0, 490.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |root_ui| {
                        title_bar(
                            root_ui,
                            Locale::from_code("en"),
                            "TockPaste",
                            true,
                            true,
                            |ui| {
                                action_center.set(ui.button("Action").rect.center());
                            },
                        );
                    },
                )
            };
            let _ = render(Vec::new());
            let start =
                start_x.map_or_else(|| action_center.get(), |x| pos2(x, HEADER_HEIGHT / 2.0));
            let _ = render(vec![egui::Event::PointerMoved(start)]);
            let _ = render(vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            let output = render(vec![egui::Event::PointerMoved(start + vec2(10.0, 0.0))]);
            let dragged = output.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|command| matches!(command, ViewportCommand::StartDrag));
            assert_eq!(dragged, should_drag, "pointer at {start:?}");
        }
    }

    #[test]
    fn native_title_reserves_the_shadow_only_once() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        crate::views::configure_style(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |root_ui| {
            let ctx = &root_ui.ctx().clone();
            title_bar(
                root_ui,
                Locale::from_code("en"),
                "Test",
                false,
                true,
                |_| {},
            );
            assert_eq!(
                root_ui.available_rect_before_wrap().top() - ctx.content_rect().top(),
                HEADER_HEIGHT + f32::from(frame_inset(ctx))
            );
        });
    }

    #[test]
    fn child_waits_for_first_paint_and_keeps_its_position_when_content_resizes() {
        let ctx = egui::Context::default();
        let id = ViewportId::from_hash_of("test-window");
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .outer_rect = Some(Rect::from_min_size(pos2(100.0, 100.0), vec2(1000.0, 720.0)));
        let _ = ctx.run_ui(input, |root_ui| {
            let ctx = &root_ui.ctx().clone();
            let first = child_viewport(ctx, id, "Test", [500.0, 180.0]);
            let resized = child_viewport(ctx, id, "Test", [500.0, 408.0]);
            assert_eq!(first.visible, Some(false));
            assert_eq!(first.window_type, Some(egui::X11WindowType::Utility));
            assert_eq!(first.taskbar, Some(false));
            assert_eq!(
                first.position,
                Some(pos2(600.0, 460.0) - outer_size([500.0, 180.0]) / 2.0)
            );
            assert_eq!(resized.position, first.position);
            assert_eq!(resized.inner_size, Some(outer_size([500.0, 408.0])));
        });
    }
}

#[derive(Default)]
pub struct NativeFrame {
    shown: bool,
    #[cfg(target_os = "linux")]
    focus_after_map: Option<std::time::Instant>,
    pub glass: bool,
    opened_at: Option<std::time::Instant>,
    #[cfg(windows)]
    last: Option<(isize, bool)>,
    #[cfg(windows)]
    cursor_monitor: Option<native::HMONITOR>,
    #[cfg(windows)]
    menu_anchor: Option<[i32; 2]>,
    #[cfg(windows)]
    last_height: Option<f32>,
}

impl NativeFrame {
    pub fn fade_in(&mut self, ui: &mut Ui) {
        if ui.style().animation_time == 0.0 {
            return;
        }
        let start = self.opened_at.get_or_insert_with(std::time::Instant::now);
        let t = (start.elapsed().as_secs_f32() / ui.style().animation_time).min(1.0);
        if t < 1.0 {
            ui.multiply_opacity(1.0 - 0.28 * (1.0 - t).powi(3));
            ui.ctx().request_repaint();
        }
    }

    pub fn paint_shell(&self, ctx: &egui::Context, transparency: u8) {
        // Paint just one translucent layer across the caption, body and footer.
        let fill = shell_color(
            ctx.global_style().visuals.panel_fill,
            self.glass,
            transparency,
        );
        let painter = ctx.layer_painter(egui::LayerId::background());
        let inset = frame_inset(ctx);
        let rect = ctx.content_rect().shrink(f32::from(inset));
        if inset == 0 {
            painter.rect_filled(rect, 0, fill);
            #[cfg(target_os = "linux")]
            if !crate::platform::composited() {
                // Without a compositor the dialogue has no shadow to separate
                // its title bar from the parent window's matching background.
                painter.rect_stroke(
                    rect,
                    0,
                    Stroke::new(1.0_f32, ctx.global_style().visuals.weak_text_color()),
                    egui::StrokeKind::Inside,
                );
            }
            return;
        }
        let shadow = egui::epaint::Shadow {
            offset: [0, 3],
            blur: 20,
            spread: 0,
            color: Color32::from_black_alpha(95),
        };
        painter.add(shadow.as_shape(rect, PANEL_RADIUS));
        painter.rect(
            rect,
            PANEL_RADIUS,
            fill,
            Stroke::new(
                1.0_f32,
                ctx.global_style()
                    .visuals
                    .widgets
                    .noninteractive
                    .bg_stroke
                    .color,
            ),
            egui::StrokeKind::Inside,
        );
    }

    #[cfg(windows)]
    pub fn at_tray(point: [i32; 2]) -> Self {
        Self {
            menu_anchor: Some(point),
            cursor_monitor: native::monitor_at(point),
            ..Self::default()
        }
    }

    pub fn at_cursor() -> Self {
        Self {
            #[cfg(windows)]
            cursor_monitor: native::cursor_monitor(),
            ..Self::default()
        }
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn dialog_viewport(
        &self,
        ctx: &egui::Context,
        id: ViewportId,
        title: &str,
        size: [f32; 2],
    ) -> egui::ViewportBuilder {
        let builder = child_viewport(ctx, id, title, size);
        #[cfg(windows)]
        if self.shown
            && let (Some(handle), Some(target), Some(current)) =
                (self.handle(), builder.inner_size, self.last_height)
            && (target.y - current).abs() > 0.5
        {
            // eframe normally applies an immediate viewport's new size after
            // swapping buffers. Resize first so its input and paint sizes agree.
            native::resize_dialog(handle, target.y * ctx.zoom_factor());
        }
        builder
    }

    #[cfg(windows)]
    pub fn handle(&self) -> Option<isize> {
        self.last.map(|(handle, _)| handle)
    }

    #[cfg(windows)]
    pub fn cloak(&self, hidden: bool) {
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
        if let Some(handle) = self.handle() {
            let value = i32::from(hidden);
            unsafe {
                DwmSetWindowAttribute(
                    handle as _,
                    DWMWA_CLOAK as u32,
                    (&value as *const i32).cast(),
                    size_of::<i32>() as u32,
                );
            }
        }
    }

    pub fn root(&mut self, frame: &eframe::Frame, dark: bool) {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = frame.window_handle()
                && let RawWindowHandle::Win32(handle) = handle.as_raw()
            {
                native::apply(self, handle.hwnd.get(), None, dark);
            }
        }
        #[cfg(not(windows))]
        let _ = (frame, dark);
    }

    pub fn child(&mut self, ctx: &egui::Context, title: &str, owner: Option<&Self>) {
        #[cfg(windows)]
        {
            let Some(handle) = self
                .last
                .map(|(handle, _)| handle)
                .or_else(|| native::find_child(title))
            else {
                ctx.request_repaint();
                return;
            };
            let ready = native::apply(
                self,
                handle,
                owner.and_then(|owner| owner.last.map(|(handle, _)| handle)),
                ctx.global_style().visuals.dark_mode,
            );
            if !ready {
                return;
            }
            let height = ctx.content_rect().height();
            if self
                .last_height
                .replace(height)
                .is_some_and(|old| height > old)
                && self.menu_anchor.is_none()
            {
                native::fit_expanded_window(handle);
            }
        }
        #[cfg(not(windows))]
        let _ = (title, owner);
        if !self.shown {
            #[cfg(target_os = "linux")]
            crate::platform::skip_taskbar(title);
            self.shown = true;
            // eframe processes child viewport commands after swapping its first painted frame.
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            #[cfg(target_os = "linux")]
            if crate::platform::window_backend() == Ok(crate::platform::WindowBackend::X11) {
                // X11 ignores focus requests until MapNotify reaches winit.
                self.focus_after_map = Some(std::time::Instant::now());
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(start) = self.focus_after_map {
            if ctx.input(|i| i.focused) || start.elapsed() >= std::time::Duration::from_millis(250)
            {
                self.focus_after_map = None;
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
        }
    }
}

#[cfg(windows)]
pub fn high_contrast() -> bool {
    unsafe {
        use windows_sys::Win32::UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        };
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&mut contrast as *mut HIGHCONTRASTW).cast(),
            0,
        );
        contrast.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

#[cfg(windows)]
mod native {
    use std::{mem::size_of, ptr::null_mut};

    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
                DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmExtendFrameIntoClientArea,
                DwmSetWindowAttribute,
            },
            Gdi::{
                GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
                MonitorFromWindow,
            },
        },
        System::Threading::GetCurrentThreadId,
        UI::{
            Controls::MARGINS,
            HiDpi::GetDpiForWindow,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                EnumThreadWindows, GWL_STYLE, GWLP_HWNDPARENT, GetClientRect, GetCursorPos,
                GetWindowLongW, GetWindowRect, GetWindowTextW, PostMessageW, STYLESTRUCT,
                SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
                SetWindowLongPtrW, SetWindowLongW, SetWindowPos, WM_NCACTIVATE, WM_NCDESTROY,
                WM_PAINT, WM_STYLECHANGING, WS_CAPTION,
            },
        },
    };

    use super::NativeFrame;
    pub use windows_sys::Win32::Graphics::Gdi::HMONITOR;

    pub fn cursor_position() -> Option<[i32; 2]> {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) } == 0 {
            return None;
        }
        Some([cursor.x, cursor.y])
    }

    pub fn cursor_monitor() -> Option<HMONITOR> {
        cursor_position().and_then(monitor_at)
    }

    pub fn monitor_at([x, y]: [i32; 2]) -> Option<HMONITOR> {
        let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        (!monitor.is_null()).then_some(monitor)
    }

    pub fn find_child(title: &str) -> Option<isize> {
        struct Find<'a> {
            title: &'a [u16],
            result: Option<isize>,
        }
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> windows_sys::core::BOOL {
            let query = unsafe { &mut *(data as *mut Find<'_>) };
            let mut title = [0_u16; 128];
            let length = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
            if length > 0 && title[..length as usize] == *query.title {
                query.result = Some(hwnd as isize);
                return 0;
            }
            1
        }
        let title: Vec<_> = title.encode_utf16().collect();
        let mut query = Find {
            title: &title,
            result: None,
        };
        // eframe creates its immediate viewports on this thread before invoking their UI.
        unsafe {
            EnumThreadWindows(
                GetCurrentThreadId(),
                Some(visit),
                &mut query as *mut _ as LPARAM,
            )
        };
        query.result
    }

    // winit updates the native styles when a viewport loses activation. Filter
    // the proposed caption before Windows can paint it over our client area.
    unsafe extern "system" fn frameless_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        _: usize,
    ) -> LRESULT {
        if message == WM_STYLECHANGING && wparam as i32 == GWL_STYLE && lparam != 0 {
            // WM_STYLECHANGING supplies a writable STYLESTRUCT for this call.
            unsafe {
                (*(lparam as *mut STYLESTRUCT)).styleNew &= !WS_CAPTION;
            }
        } else if message == WM_NCDESTROY {
            unsafe {
                RemoveWindowSubclass(hwnd, Some(frameless_proc), id);
            }
        }
        // Keep focus notifications flowing to winit, but skip non-client repaints.
        let param = if message == WM_NCACTIVATE { -1 } else { lparam };
        unsafe { DefSubclassProc(hwnd, message, wparam, param) }
    }

    pub fn fit_expanded_window(handle: isize) {
        let hwnd = handle as HWND;
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut rect = RECT::default();
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(monitor, &mut info) == 0 || GetWindowRect(hwnd, &mut rect) == 0 {
                return;
            }
            if rect.bottom > info.rcWork.bottom {
                let top = (info.rcWork.bottom - (rect.bottom - rect.top)).max(info.rcWork.top);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    rect.left,
                    top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn resize_dialog(handle: isize, height: f32) {
        let hwnd = handle as HWND;
        let mut client = RECT::default();
        let mut outer = RECT::default();
        unsafe {
            let dpi = GetDpiForWindow(hwnd);
            if dpi == 0
                || GetClientRect(hwnd, &mut client) == 0
                || GetWindowRect(hwnd, &mut outer) == 0
            {
                return;
            }
            let delta = (height * dpi as f32 / 96.0).round() as i32 - (client.bottom - client.top);
            if delta != 0 {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    outer.right - outer.left,
                    outer.bottom - outer.top + delta,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn apply(frame: &mut NativeFrame, handle: isize, owner: Option<isize>, dark: bool) -> bool {
        let hwnd = handle as HWND;
        // winit keeps WS_CAPTION on undecorated windows and can restore it on
        // style changes. DWM otherwise paints a second caption below our glass.
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let has_caption = style & WS_CAPTION != 0;
        if !has_caption && frame.last == Some((handle, dark)) {
            return true;
        }
        let initial = frame.last.is_none_or(|(last, _)| last != handle);
        frame.last = Some((handle, dark));
        if initial {
            // No state pointer is retained. The HWND and this proc share the UI thread.
            unsafe {
                SetWindowSubclass(hwnd, Some(frameless_proc), 1, 0);
            }
        }
        if has_caption {
            unsafe {
                SetWindowLongW(hwnd, GWL_STYLE, (style & !WS_CAPTION) as i32);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        let border = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let rounded = DWMWCP_ROUND;
        let dark_mode = i32::from(dark);
        // Use the system acrylic material only when DWM accepts the whole frame.
        let acrylic = DWMSBT_TRANSIENTWINDOW;
        let glass = MARGINS {
            cxLeftWidth: -1,
            ..Default::default()
        };
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&dark_mode as *const i32).cast(),
                size_of::<i32>() as u32,
            );
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&rounded as *const i32).cast(),
                size_of::<i32>() as u32,
            );
            frame.glass = !super::high_contrast()
                && DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE as u32,
                    (&acrylic as *const i32).cast(),
                    size_of::<i32>() as u32,
                ) >= 0
                && DwmExtendFrameIntoClientArea(hwnd, &glass) >= 0;
            if !frame.glass {
                DwmExtendFrameIntoClientArea(hwnd, &border);
            }
            if initial {
                if let Some(owner) = owner {
                    SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner);
                }
                let fallback =
                    MonitorFromWindow(owner.unwrap_or(handle) as HWND, MONITOR_DEFAULTTONEAREST);
                if let Some(monitor) = frame.cursor_monitor {
                    let dpi_before = GetDpiForWindow(hwnd);
                    if !place_in_work_area(hwnd, monitor, frame.menu_anchor) {
                        place_in_work_area(hwnd, fallback, None);
                    } else if GetDpiForWindow(hwnd) != dpi_before {
                        // winit resizes the window on a DPI change. Center the new size and
                        // paint it at the new scale before revealing the viewport.
                        place_in_work_area(hwnd, monitor, frame.menu_anchor);
                        PostMessageW(hwnd, WM_PAINT, 0, 0);
                        return false;
                    }
                } else {
                    place_in_work_area(hwnd, fallback, None);
                }
            }
        }
        true
    }

    unsafe fn place_in_work_area(hwnd: HWND, monitor: HMONITOR, anchor: Option<[i32; 2]>) -> bool {
        let mut monitor_info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut rect = RECT::default();
        if unsafe { GetMonitorInfoW(monitor, &mut monitor_info) } == 0
            || unsafe { GetWindowRect(hwnd, &mut rect) } == 0
        {
            return false;
        }
        let area = monitor_info.rcWork;
        let area_width = area.right - area.left;
        let area_height = area.bottom - area.top;
        let width = (rect.right - rect.left).min(area_width);
        let height = (rect.bottom - rect.top).min(area_height);
        let (x, y) = if let Some([x, y]) = anchor {
            let pad = (unsafe { GetDpiForWindow(hwnd) } as i32 / 16).max(4);
            let above = y - height - pad;
            let y = if above < area.top { y + pad } else { above };
            (
                (x - width / 2).clamp(area.left, area.right - width),
                y.clamp(area.top, area.bottom - height),
            )
        } else {
            (
                area.left + (area_width - width) / 2,
                area.top + (area_height - height) / 2,
            )
        };
        (unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }) != 0
    }
}
