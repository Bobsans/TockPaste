use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    ptr::{null, null_mut},
    sync::OnceLock,
    time::{Duration, Instant},
};

use eframe::egui::{Color32, Vec2, Visuals, vec2};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
            BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, CreateFontW, DC_BRUSH,
            DEFAULT_CHARSET, DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE,
            DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_MEDIUM, FillRect, GdiFlush,
            GetMonitorInfoW, GetStockObject, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTOPRIMARY,
            MONITORINFO, MonitorFromPoint, RestoreDC, SaveDC, SelectObject, SetBkMode,
            SetDCBrushColor, SetTextColor, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
                HWND_TOPMOST, KillTimer, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOSIZE, SWP_SHOWWINDOW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
                ULW_ALPHA, UpdateLayeredWindow, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::PCWSTR,
    w,
};

const CLASS: PCWSTR = w!("TockPasteCopyToast");
const ANIMATION_TIMER: usize = 1;
const FRAME_INTERVAL_MS: u32 = 16;
const FADE_IN: Duration = Duration::from_millis(150);
const FADE_OUT: Duration = Duration::from_millis(220);

pub struct DesktopCopyToast {
    window: HWND,
    animation: Box<Animation>,
}

struct Animation {
    surface: RefCell<Option<Surface>>,
    started: Instant,
    timing: ToastTiming,
    opacity: Cell<u8>,
    holding: Cell<bool>,
}

#[derive(Clone, Copy)]
struct ToastTiming {
    duration: Duration,
    motion: bool,
}

impl ToastTiming {
    fn opacity(self, elapsed: Duration) -> u8 {
        if elapsed >= self.duration {
            0
        } else if self.motion {
            animation_opacity(elapsed, self.duration)
        } else {
            255
        }
    }

    fn initial_timer_ms(self) -> u32 {
        if self.motion {
            FRAME_INTERVAL_MS
        } else {
            self.duration.as_millis().clamp(1, u32::MAX as u128) as u32
        }
    }
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    size: SIZE,
}

struct PaintData {
    label: Vec<u16>,
    dpi: i32,
    width: i32,
    height: i32,
    background: u32,
    background_opacity: f32,
    border: u32,
    badge: u32,
    accent: u32,
    failed: bool,
    text: u32,
}

impl DesktopCopyToast {
    pub fn show(
        label: &str,
        visuals: &Visuals,
        secondary: Color32,
        transparency: u8,
        duration: Duration,
        failed: bool,
    ) -> Option<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        let instance = unsafe { GetModuleHandleW(null_mut()) };
        if !REGISTERED.get_or_init(|| unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: CLASS,
                ..Default::default()
            }) != 0
        }) {
            return None;
        }

        let monitor = super::native::cursor_monitor().unwrap_or_else(|| unsafe {
            MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
        });
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return None;
        }
        let area = info.rcWork;
        let mut title: Vec<_> = label.encode_utf16().chain([0]).collect();
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                CLASS,
                title.as_ptr(),
                WS_POPUP,
                area.left,
                area.top,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            )
        };
        if window.is_null() {
            return None;
        }

        title.pop();
        let dpi = unsafe { GetDpiForWindow(window) }.max(96) as i32;
        let secondary = if failed {
            visuals.error_fg_color
        } else {
            secondary
        };
        let width =
            (label_width(&title, dpi) + scale(62, dpi)).clamp(1, (area.right - area.left).max(1));
        let height = scale(46, dpi).min(area.bottom - area.top);
        let data = PaintData {
            label: title,
            dpi,
            width,
            height,
            background: colorref(visuals.window_fill),
            background_opacity: if super::high_contrast() {
                1.0
            } else {
                super::background_opacity(transparency)
            },
            border: colorref(visuals.widgets.noninteractive.bg_stroke.color),
            badge: colorref(visuals.window_fill.lerp_to_gamma(secondary, 0.14)),
            accent: colorref(secondary),
            failed,
            text: colorref(visuals.text_color()),
        };
        let Some(surface) = Surface::new(&data) else {
            unsafe { DestroyWindow(window) };
            return None;
        };
        let position = POINT {
            x: area.left + (area.right - area.left - width) / 2,
            y: (area.bottom - height - scale(32, dpi)).max(area.top),
        };
        let timing = ToastTiming {
            duration,
            motion: super::motion_enabled(),
        };
        let initial = timing.opacity(Duration::ZERO);
        let positioned = surface.present(window, Some(&position), initial);
        let toast = Self {
            window,
            animation: Box::new(Animation {
                surface: RefCell::new(Some(surface)),
                started: Instant::now(),
                timing,
                opacity: Cell::new(initial),
                holding: Cell::new(false),
            }),
        };
        unsafe {
            SetWindowLongPtrW(
                window,
                GWLP_USERDATA,
                (&*toast.animation as *const Animation) as isize,
            );
            if !positioned
                || SetTimer(window, ANIMATION_TIMER, timing.initial_timer_ms(), None) == 0
                || SetWindowPos(
                    window,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                ) == 0
            {
                return None;
            }
        }
        Some(toast)
    }
}

impl Drop for DesktopCopyToast {
    fn drop(&mut self) {
        unsafe {
            KillTimer(self.window, ANIMATION_TIMER);
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            DestroyWindow(self.window);
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
) -> LRESULT {
    if message == WM_TIMER
        && parameter == ANIMATION_TIMER
        && let Some(animation) =
            unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Animation).as_ref() }
    {
        animation.tick(window);
        return 0;
    }
    unsafe { DefWindowProcW(window, message, parameter, data) }
}

impl Animation {
    fn tick(&self, window: HWND) {
        let elapsed = self.started.elapsed();
        let remaining = self.timing.duration.saturating_sub(elapsed);
        if !self.timing.motion || remaining.is_zero() {
            self.hide(window);
            return;
        }
        let opacity = self.timing.opacity(elapsed);
        if opacity != self.opacity.get()
            && self
                .surface
                .borrow()
                .as_ref()
                .is_some_and(|surface| surface.present(window, None, opacity))
        {
            self.opacity.set(opacity);
        }
        let fade_in = FADE_IN.min(self.timing.duration / 2);
        let fade_out = FADE_OUT.min(self.timing.duration / 2);
        if elapsed >= fade_in && remaining > fade_out {
            let hold_ms = ((remaining - fade_out).as_millis() as u32 + 1).max(FRAME_INTERVAL_MS);
            if unsafe { SetTimer(window, ANIMATION_TIMER, hold_ms, None) } != 0 {
                self.holding.set(true);
            }
        } else if self.holding.replace(false)
            && unsafe { SetTimer(window, ANIMATION_TIMER, FRAME_INTERVAL_MS, None) } == 0
        {
            self.hide(window);
        }
    }

    fn hide(&self, window: HWND) {
        unsafe {
            KillTimer(window, ANIMATION_TIMER);
            ShowWindow(window, SW_HIDE);
        }
        self.surface.borrow_mut().take();
    }
}

fn animation_opacity(elapsed: Duration, duration: Duration) -> u8 {
    if elapsed >= duration {
        return 0;
    }
    let fade_in = FADE_IN.min(duration / 2).as_secs_f32();
    let fade_out = FADE_OUT.min(duration / 2).as_secs_f32();
    let remaining = duration.saturating_sub(elapsed).as_secs_f32();
    let progress = (elapsed.as_secs_f32() / fade_in)
        .min(remaining / fade_out)
        .min(1.0);
    (255.0 * progress * progress * (3.0 - 2.0 * progress)).round() as u8
}

impl Surface {
    fn new(data: &PaintData) -> Option<Self> {
        if data.width <= 0 || data.height <= 0 {
            return None;
        }
        let size = SIZE {
            cx: data.width,
            cy: data.height,
        };
        let format = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &format, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let previous = if bitmap.is_null() || bits.is_null() {
                null_mut()
            } else {
                SelectObject(dc, bitmap)
            };
            let surface = Self {
                dc,
                bitmap,
                previous,
                size,
            };
            if previous.is_null() || !paint(dc, data) {
                return None;
            }
            // Finish GDI writes before compositing the badge and window edge into the DIB.
            GdiFlush();
            let pixels = std::slice::from_raw_parts_mut(
                bits.cast::<[u8; 4]>(),
                size.cx as usize * size.cy as usize,
            );
            let scale = data.dpi as f32 / 96.0;
            composite_text(pixels, data.background, data.text, data.background_opacity);
            composite_badge(pixels, size, scale, data.badge, data.accent, data.failed);
            composite_capsule(pixels, size, scale, data.border);
            Some(surface)
        }
    }

    fn present(&self, window: HWND, position: Option<&POINT>, opacity: u8) -> bool {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        (unsafe {
            UpdateLayeredWindow(
                window,
                null_mut(),
                position.map_or(null(), std::ptr::from_ref),
                &self.size,
                self.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            )
        }) != 0
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.dc, self.previous);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            DeleteDC(self.dc);
        }
    }
}

fn bgr(color: u32) -> [u8; 3] {
    let [red, green, blue, _] = color.to_le_bytes();
    [blue, green, red]
}

// GDI draws a grayscale coverage mask. Blend the text over the translucent
// surface in premultiplied BGRA, keeping the lettering itself opaque.
fn composite_text(pixels: &mut [[u8; 4]], background: u32, text: u32, opacity: f32) {
    let background = bgr(background);
    let text = bgr(text);
    for pixel in pixels {
        let coverage = f32::from(pixel[0]) / 255.0;
        let base = (1.0 - coverage) * opacity;
        for ((channel, background), text) in pixel.iter_mut().zip(background).zip(text) {
            *channel = (base * f32::from(background) + coverage * f32::from(text)).round() as u8;
        }
        pixel[3] = ((base + coverage) * 255.0).round() as u8;
    }
}

fn composite_badge(
    pixels: &mut [[u8; 4]],
    size: SIZE,
    scale: f32,
    badge: u32,
    accent: u32,
    failed: bool,
) {
    let center = vec2(24.0 * scale, size.cy as f32 / 2.0);
    let radius = 10.0 * scale;
    let half_stroke = 0.9 * scale;
    let (a, b, c, d) = if failed {
        (
            vec2(-3.5, -3.5),
            vec2(3.5, 3.5),
            vec2(-3.5, 3.5),
            vec2(3.5, -3.5),
        )
    } else {
        (
            vec2(-4.0, 0.0),
            vec2(-1.0, 3.0),
            vec2(-1.0, 3.0),
            vec2(4.0, -3.0),
        )
    };
    let badge = bgr(badge);
    let accent = bgr(accent);
    for (y, row) in pixels.chunks_exact_mut(size.cx as usize).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let point = vec2(x as f32 + 0.5, y as f32 + 0.5) - center;
            let circle_coverage = (radius + 0.5 - point.length()).clamp(0.0, 1.0);
            if circle_coverage == 0.0 {
                continue;
            }
            let distance = distance_to_segment(point, a * scale, b * scale)
                .min(distance_to_segment(point, c * scale, d * scale));
            let check_coverage = (half_stroke + 0.5 - distance).clamp(0.0, 1.0);
            pixel[3] = (f32::from(pixel[3]) * (1.0 - circle_coverage) + 255.0 * circle_coverage)
                .round() as u8;
            for ((channel, badge), accent) in pixel.iter_mut().zip(badge).zip(accent) {
                let base = f32::from(*channel) * (1.0 - circle_coverage)
                    + f32::from(badge) * circle_coverage;
                *channel = (base * (1.0 - check_coverage) + f32::from(accent) * check_coverage)
                    .round() as u8;
            }
        }
    }
}

fn distance_to_segment(point: Vec2, start: Vec2, end: Vec2) -> f32 {
    let segment = end - start;
    let fraction = ((point - start).dot(segment) / segment.length_sq()).clamp(0.0, 1.0);
    (point - (start + segment * fraction)).length()
}

fn composite_capsule(pixels: &mut [[u8; 4]], size: SIZE, border_width: f32, border: u32) {
    let half_width = size.cx as f32 / 2.0;
    let half_height = size.cy as f32 / 2.0;
    let radius = half_width.min(half_height);
    let border = bgr(border);
    for (y, row) in pixels.chunks_exact_mut(size.cx as usize).enumerate() {
        let dy = ((y as f32 + 0.5 - half_height).abs() - (half_height - radius)).max(0.0);
        for (x, pixel) in row.iter_mut().enumerate() {
            let dx = ((x as f32 + 0.5 - half_width).abs() - (half_width - radius)).max(0.0);
            let edge = radius + 0.5 - dx.hypot(dy);
            let outer = edge.clamp(0.0, 1.0);
            let inner = (edge - border_width).clamp(0.0, 1.0);
            for (channel, border) in pixel.iter_mut().zip(border) {
                *channel = (inner * f32::from(*channel) + (outer - inner) * f32::from(border))
                    .round() as u8;
            }
            pixel[3] = (inner * f32::from(pixel[3]) + (outer - inner) * 255.0).round() as u8;
        }
    }
}

fn scale(points: i32, dpi: i32) -> i32 {
    (points * dpi + 48) / 96
}

fn colorref(color: Color32) -> u32 {
    let [red, green, blue, _] = color.to_array();
    u32::from_le_bytes([red, green, blue, 0])
}

fn toast_font(dpi: i32) -> windows_sys::Win32::Graphics::Gdi::HFONT {
    unsafe {
        CreateFontW(
            -scale(15, dpi),
            0,
            0,
            0,
            FW_MEDIUM as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            w!("Segoe UI"),
        )
    }
}

fn label_width(label: &[u16], dpi: i32) -> i32 {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return scale(360, dpi);
        }
        let font = toast_font(dpi);
        let previous = if font.is_null() {
            null_mut()
        } else {
            SelectObject(dc, font)
        };
        let mut bounds = RECT::default();
        DrawTextW(
            dc,
            label.as_ptr(),
            label.len() as i32,
            &mut bounds,
            DT_SINGLELINE | DT_NOPREFIX | windows_sys::Win32::Graphics::Gdi::DT_CALCRECT,
        );
        if !previous.is_null() {
            SelectObject(dc, previous);
        }
        DeleteDC(dc);
        if !font.is_null() {
            DeleteObject(font);
        }
        bounds.right.max(scale(154, dpi))
    }
}

fn paint(dc: HDC, data: &PaintData) -> bool {
    let px = |points| scale(points, data.dpi);
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return false;
        }
        SelectObject(dc, GetStockObject(DC_BRUSH));
        SetDCBrushColor(dc, 0);
        FillRect(
            dc,
            &RECT {
                left: 0,
                top: 0,
                right: data.width,
                bottom: data.height,
            },
            GetStockObject(DC_BRUSH),
        );

        let font = toast_font(data.dpi);
        if !font.is_null() {
            SelectObject(dc, font);
        }
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0x00ff_ffff);
        let mut bounds = RECT {
            left: px(43),
            top: 0,
            right: data.width - px(16),
            bottom: data.height,
        };
        DrawTextW(
            dc,
            data.label.as_ptr(),
            data.label.len() as i32,
            &mut bounds,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        RestoreDC(dc, saved);
        if !font.is_null() {
            DeleteObject(font);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_and_check_blend_at_the_edges_at_different_scales() {
        for dpi in [96, 120, 144, 192] {
            let size = SIZE {
                cx: scale(216, dpi),
                cy: scale(46, dpi),
            };
            let mut pixels = vec![[220, 220, 220, 0]; (size.cx * size.cy) as usize];
            composite_badge(
                &mut pixels,
                size,
                dpi as f32 / 96.0,
                0x00a0_a0a0,
                0x001e_1e1e,
                false,
            );
            assert_eq!(pixels[0], [220, 220, 220, 0]);
            assert!(pixels.iter().any(|pixel| (161..220).contains(&pixel[0])));
            assert!(pixels.iter().any(|pixel| (31..160).contains(&pixel[0])));
            assert!(pixels.iter().any(|pixel| pixel[0] == 30));
        }
    }

    #[test]
    fn transparency_affects_only_the_toast_background() {
        for transparency in [0, 20, 46] {
            let opacity = super::super::background_opacity(transparency);
            let mut pixels = [[0; 4], [128; 4], [255; 4]];
            composite_text(&mut pixels, 0x00ff_ffff, 0x0011_2233, opacity);
            assert_eq!(pixels[0], [(opacity * 255.0).round() as u8; 4]);
            assert_eq!(pixels[2], [0x11, 0x22, 0x33, 255]);
            assert!(pixels[1][3] >= pixels[0][3]);
            assert!(pixels.iter().all(|p| p[..3].iter().all(|v| *v <= p[3])));
        }
    }

    #[test]
    fn capsule_edge_is_antialiased_and_premultiplied() {
        let size = SIZE { cx: 216, cy: 46 };
        let mut pixels = vec![[200, 190, 180, 255]; (size.cx * size.cy) as usize];
        composite_capsule(&mut pixels, size, 1.0, 0x00ee_e1db);
        assert_eq!(pixels[0], [0; 4]);
        assert_eq!(
            pixels[(size.cx * size.cy / 2 + size.cx / 2) as usize],
            [200, 190, 180, 255]
        );
        assert!(pixels.iter().any(|pixel| (1..255).contains(&pixel[3])));
        assert!(
            pixels
                .iter()
                .all(|pixel| pixel[..3].iter().all(|&channel| channel <= pixel[3]))
        );
    }

    #[test]
    fn reduced_motion_shows_the_toast_immediately_until_its_single_timer() {
        for ms in [1800, 3000] {
            let timing = ToastTiming {
                duration: Duration::from_millis(ms),
                motion: false,
            };
            assert_eq!(timing.initial_timer_ms(), ms as u32);
            for time in [0, 75, ms - 1] {
                assert_eq!(timing.opacity(Duration::from_millis(time)), 255);
            }
            assert_eq!(timing.opacity(timing.duration), 0);
        }
    }

    #[test]
    fn toast_fades_in_and_out_around_its_reading_time() {
        let duration = Duration::from_millis(1800);
        let timing = ToastTiming {
            duration,
            motion: true,
        };
        assert_eq!(timing.initial_timer_ms(), FRAME_INTERVAL_MS);
        let opacity = |ms| timing.opacity(Duration::from_millis(ms));
        assert_eq!(opacity(0), 0);
        assert!(0 < opacity(40) && opacity(40) < opacity(100));
        assert_eq!(opacity(150), 255);
        assert_eq!(opacity(1500), 255);
        assert!(opacity(1650) > opacity(1750) && opacity(1750) > 0);
        assert_eq!(opacity(1800), 0);
    }
}
