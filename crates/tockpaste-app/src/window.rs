use crate::locale::Locale;
use eframe::egui::{
    self, Align, Button, Color32, Layout, Rect, RichText, Sense, Stroke, Ui, Vec2, ViewportCommand,
    ViewportId, WidgetInfo, WidgetType, pos2, vec2,
};

#[cfg(windows)]
mod copy_toast;
#[cfg(windows)]
pub use copy_toast::DesktopCopyToast;

const HEADER_HEIGHT: f32 = 56.0;
pub const GUTTER: i8 = 24;

pub fn viewport(title: &str) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title(title)
        .with_decorations(false)
        .with_icon(crate::app_icon())
}

pub fn child_viewport(
    ctx: &egui::Context,
    id: ViewportId,
    title: &str,
    preferred_size: [f32; 2],
) -> egui::ViewportBuilder {
    let size = ctx.input(|input| {
        let size = Vec2::from(preferred_size);
        input.viewport().monitor_size.map_or(size, |monitor| {
            size.min((monitor - vec2(48.0, 90.0)).max(vec2(300.0, 180.0)))
        })
    });
    let mut builder = viewport(title)
        .with_inner_size(size)
        .with_taskbar(false)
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

pub fn header_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(32, 38, 54)
    } else {
        Color32::from_rgb(245, 247, 252)
    }
}

pub fn background(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(27, 32, 48)
    } else {
        Color32::WHITE
    }
}

pub fn accent(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(170, 180, 255)
    } else {
        Color32::from_rgb(65, 76, 197)
    }
}

pub fn app_mark(ui: &mut Ui, size: f32) {
    let ctx = ui.ctx();
    let id = egui::Id::new("tockpaste-app-mark");
    let texture = ctx
        .data(|data| data.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let icon = crate::app_icon();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let texture = ctx.load_texture(
                "tockpaste-app-mark",
                image,
                egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
            );
            ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
            texture
        });
    ui.image((texture.id(), Vec2::splat(size)));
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

pub fn title_bar(
    ctx: &egui::Context,
    locale: Locale,
    brand: &str,
    main: bool,
    can_close: bool,
    actions: impl FnOnce(&mut Ui),
) -> bool {
    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
    egui::TopBottomPanel::top("window-title")
        .exact_height(HEADER_HEIGHT)
        .frame(
            egui::Frame::new()
                .fill(header_fill(ctx.style().visuals.dark_mode))
                .inner_margin(egui::Margin::symmetric(GUTTER, 8)),
        )
        .show(ctx, |ui| {
            let mut closed = false;
            ui.horizontal_centered(|ui| {
                let drag_left = ui.next_widget_position().x;
                app_mark(ui, 28.0);
                ui.add(
                    egui::Label::new(RichText::new(brand).size(15.0).strong()).selectable(false),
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
                        ui.separator();
                    }
                    let right = ui.next_widget_position().x;
                    actions(ui);
                    let left = ui.next_widget_position().x;
                    let top = ui.max_rect().top();
                    let bottom = ui.max_rect().bottom();
                    let bar =
                        Rect::from_min_max(pos2(drag_left, top), pos2(left.min(right), bottom));
                    if bar.width() > 0.0 {
                        let drag = ui.interact(bar, ui.id().with("drag"), Sense::click_and_drag());
                        if main && drag.double_clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                        } else if drag.drag_started() {
                            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                    }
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
    let rect = ctx.viewport_rect();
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
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(720.0, 490.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        title_bar(
                            ctx,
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
    fn child_waits_for_first_paint_and_keeps_its_position_when_content_resizes() {
        let ctx = egui::Context::default();
        let id = ViewportId::from_hash_of("test-window");
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .outer_rect = Some(Rect::from_min_size(pos2(100.0, 100.0), vec2(1000.0, 720.0)));
        let _ = ctx.run(input, |ctx| {
            let first = child_viewport(ctx, id, "Test", [500.0, 180.0]);
            let resized = child_viewport(ctx, id, "Test", [500.0, 408.0]);
            assert_eq!(first.visible, Some(false));
            assert_eq!(first.position, Some(pos2(350.0, 370.0)));
            assert_eq!(resized.position, first.position);
            assert_eq!(resized.inner_size, Some(vec2(500.0, 408.0)));
        });
    }
}

#[derive(Default)]
pub struct NativeFrame {
    shown: bool,
    #[cfg(windows)]
    last: Option<(isize, bool)>,
    #[cfg(windows)]
    cursor_monitor: Option<native::HMONITOR>,
}

impl NativeFrame {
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

    #[cfg(windows)]
    pub fn handle(&self) -> Option<isize> {
        self.last.map(|(handle, _)| handle)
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
                ctx.style().visuals.dark_mode,
            );
            if !ready {
                return;
            }
        }
        #[cfg(not(windows))]
        let _ = (title, owner);
        if !self.shown {
            self.shown = true;
            // eframe processes child viewport commands after swapping its first painted frame.
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    #[cfg(not(windows))]
    pub fn show_toast(&mut self, ctx: &egui::Context) {
        if !self.shown {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            self.shown = true;
        }
    }
}

#[cfg(windows)]
mod native {
    use std::{mem::size_of, ptr::null_mut};

    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{
                DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
                DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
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
            WindowsAndMessaging::{
                EnumThreadWindows, GWLP_HWNDPARENT, GetCursorPos, GetWindowRect, GetWindowTextW,
                PostMessageW, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
                WM_PAINT,
            },
        },
    };

    use super::{NativeFrame, background};
    pub use windows_sys::Win32::Graphics::Gdi::HMONITOR;

    pub fn cursor_monitor() -> Option<HMONITOR> {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) } == 0 {
            return None;
        }
        let monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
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

    pub fn apply(frame: &mut NativeFrame, handle: isize, owner: Option<isize>, dark: bool) -> bool {
        if frame.last == Some((handle, dark)) {
            return true;
        }
        let initial = frame.last.is_none_or(|(last, _)| last != handle);
        frame.last = Some((handle, dark));
        let hwnd = handle as HWND;
        let [red, green, blue, _] = background(dark).to_array();
        let color = u32::from_le_bytes([red, green, blue, 0]);
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let rounded = DWMWCP_ROUND;
        let dark_mode = i32::from(dark);
        // A one-pixel DWM frame gives the undecorated client native corners and shadow.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&dark_mode as *const i32).cast(),
                size_of::<i32>() as u32,
            );
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR as u32,
                (&color as *const u32).cast(),
                size_of::<u32>() as u32,
            );
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&rounded as *const i32).cast(),
                size_of::<i32>() as u32,
            );
            DwmExtendFrameIntoClientArea(hwnd, &margins);
            if initial {
                if let Some(owner) = owner {
                    SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner);
                }
                let fallback =
                    MonitorFromWindow(owner.unwrap_or(handle) as HWND, MONITOR_DEFAULTTONEAREST);
                if let Some(monitor) = frame.cursor_monitor {
                    let dpi_before = GetDpiForWindow(hwnd);
                    if !center_in_work_area(hwnd, monitor) {
                        center_in_work_area(hwnd, fallback);
                    } else if GetDpiForWindow(hwnd) != dpi_before {
                        // winit resizes the window on a DPI change. Center the new size and
                        // paint it at the new scale before revealing the viewport.
                        center_in_work_area(hwnd, monitor);
                        PostMessageW(hwnd, WM_PAINT, 0, 0);
                        return false;
                    }
                } else {
                    center_in_work_area(hwnd, fallback);
                }
            }
        }
        true
    }

    unsafe fn center_in_work_area(hwnd: HWND, monitor: HMONITOR) -> bool {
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
        (unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                area.left + (area_width - width) / 2,
                area.top + (area_height - height) / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }) != 0
    }
}
