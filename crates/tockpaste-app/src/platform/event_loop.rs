use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::Instant,
};

use super::{Command, Platform};
use crate::{app::Desktop, locale::Locale, preferences::Preferences};
use eframe::{EframeWinitApplication, NativeOptions, UserEvent, egui};
#[cfg(windows)]
use std::sync::atomic::{AtomicIsize, Ordering};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{PostMessageW, WM_NULL},
};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::WindowId,
};

#[cfg(windows)]
static HIDDEN_REPAINT: AtomicIsize = AtomicIsize::new(0);

#[cfg(windows)]
pub(super) fn repaint_hidden_window(window: HWND) {
    HIDDEN_REPAINT.store(window as isize, Ordering::Release);
    unsafe { PostMessageW(window, WM_NULL, 0, 0) };
}

// Tray and shortcut callbacks outlive the transition from a windowless
// login session to eframe. Route wakes to winit until egui takes over.
#[derive(Clone)]
pub struct UiContext {
    ctx: Arc<OnceLock<egui::Context>>,
    proxy: Option<winit::event_loop::EventLoopProxy<UserEvent>>,
}

impl From<&egui::Context> for UiContext {
    fn from(ctx: &egui::Context) -> Self {
        Self {
            ctx: Arc::new(OnceLock::from(ctx.clone())),
            proxy: None,
        }
    }
}

impl UiContext {
    #[cfg(target_os = "linux")]
    pub fn waiting_for_ui(&self) -> bool {
        self.ctx.get().is_none()
    }

    pub fn get(&self) -> &egui::Context {
        self.ctx.get().expect("UI attached")
    }

    pub fn wake(&self) {
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        } else if let Some(proxy) = &self.proxy {
            let _ = proxy.send_event(UserEvent::RequestRepaint {
                viewport_id: egui::ViewportId::ROOT,
                when: Instant::now(),
                cumulative_pass_nr: 0,
            });
        }
    }
}

type Waiting = Rc<RefCell<Option<(Platform, Vec<Command>)>>>;

thread_local! {
    // eframe 0.34 repaints hidden roots from new_events without installing
    // its window-creation context. Only deferred children can start there.
    static DIRECT_REPAINT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn direct_repaint() -> bool {
    DIRECT_REPAINT.get()
}

#[cfg(any(target_os = "macos", test))]
fn mac_background_reachable(menu_visible: bool, shortcut_registered: bool) -> bool {
    menu_visible || shortcut_registered
}

#[test]
fn background_login_needs_a_way_to_activate_the_mac_app() {
    assert!(!mac_background_reachable(false, false));
    assert!(mac_background_reachable(true, false));
    assert!(mac_background_reachable(false, true));
    assert!(mac_background_reachable(true, true));
}

pub fn run_native(
    mut options: NativeOptions,
    preferences: Preferences,
    background: bool,
) -> eframe::Result {
    let mut builder = EventLoop::with_user_event();
    if let Some(configure) = options.event_loop_builder.take() {
        configure(&mut builder);
    }
    #[cfg(target_os = "macos")]
    if background {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder
            .with_activation_policy(ActivationPolicy::Accessory)
            .with_activate_ignoring_other_apps(false);
    }
    let event_loop = builder.build()?;
    let wake = UiContext {
        ctx: Arc::default(),
        proxy: Some(event_loop.create_proxy()),
    };
    let waiting = if background {
        let locale = Locale::from_code(&preferences.language);
        let platform = Platform::new(&wake, &preferences, locale);
        // An accessory app cannot rely on its Dock icon to leave the waiting state.
        #[cfg(target_os = "macos")]
        if !mac_background_reachable(
            platform.can_run_in_background(),
            platform.hotkey_error().is_none(),
        ) {
            return Ok(());
        }
        Some(Rc::new(RefCell::new(Some((platform, Vec::new())))))
    } else {
        None
    };
    let startup = waiting.clone();
    let app = eframe::create_native(
        "TockPaste",
        options,
        Box::new(move |creation| {
            #[cfg(target_os = "linux")]
            super::identify_main(creation);
            let ctx = &creation.egui_ctx;
            let _ = wake.ctx.set(ctx.clone());
            let initial = startup.and_then(|slot| slot.take());
            Ok(Box::new(Desktop::new(ctx, preferences, initial)))
        }),
        &event_loop,
    );
    event_loop.run_app(&mut WaitForRepaint { app, waiting })?;
    Ok(())
}

struct WaitForRepaint<'a> {
    app: EframeWinitApplication<'a>,
    // eframe always shows the first rendered frame. Delay its first resume
    // until the user actually requests a window.
    waiting: Option<Waiting>,
}

impl ApplicationHandler<UserEvent> for WaitForRepaint<'_> {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        let previous = DIRECT_REPAINT.replace(true);
        self.app.new_events(event_loop, cause);
        DIRECT_REPAINT.set(previous);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.waiting.is_none() {
            self.app.resumed(event_loop);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        if self.waiting.is_none() {
            self.app.user_event(event_loop, event);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.app.window_event(event_loop, id, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.app.device_event(event_loop, id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(waiting) = &self.waiting {
            let mut slot = waiting.borrow_mut();
            let (platform, pending) = slot.as_mut().unwrap();
            pending.extend(
                platform
                    .poll()
                    .into_iter()
                    .filter(|cmd| !matches!(cmd, Command::Lock)),
            );
            if pending.is_empty() {
                event_loop.set_control_flow(ControlFlow::Wait);
                return;
            }
            if pending.iter().any(|cmd| matches!(cmd, Command::Exit)) {
                event_loop.exit();
                return;
            }
            drop(slot);
            self.waiting = None;
            self.app.resumed(event_loop);
        }
        #[cfg(windows)]
        let window = HIDDEN_REPAINT.swap(0, Ordering::Acquire);
        #[cfg(windows)]
        if window != 0 {
            // On Windows a winit window ID is its HWND.
            self.app.window_event(
                event_loop,
                WindowId::from(window as usize as u64),
                WindowEvent::RedrawRequested,
            );
        }
        self.app.about_to_wait(event_loop);
        // Windows wakes the loop for pending paints. Hidden windows may never deliver one.
        #[cfg(windows)]
        if event_loop.control_flow() == ControlFlow::Poll {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.app.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.app.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.app.memory_warning(event_loop);
    }
}
