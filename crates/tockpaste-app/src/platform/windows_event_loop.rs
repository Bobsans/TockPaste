use std::sync::atomic::{AtomicIsize, Ordering};

use eframe::{AppCreator, EframeWinitApplication, NativeOptions, UserEvent};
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

static HIDDEN_REPAINT: AtomicIsize = AtomicIsize::new(0);

pub(super) fn repaint_hidden_window(window: HWND) {
    HIDDEN_REPAINT.store(window as isize, Ordering::Release);
    unsafe { PostMessageW(window, WM_NULL, 0, 0) };
}

pub fn run_native(
    name: &str,
    options: NativeOptions,
    create_app: AppCreator<'_>,
) -> eframe::Result {
    let event_loop = EventLoop::with_user_event().build()?;
    let app = eframe::create_native(name, options, create_app, &event_loop);
    event_loop.run_app(&mut WaitForRepaint(app))?;
    Ok(())
}

struct WaitForRepaint<'a>(EframeWinitApplication<'a>);

impl ApplicationHandler<UserEvent> for WaitForRepaint<'_> {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.0.new_events(event_loop, cause);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.0.resumed(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        self.0.user_event(event_loop, event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.0.window_event(event_loop, id, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.0.device_event(event_loop, id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let window = HIDDEN_REPAINT.swap(0, Ordering::Acquire);
        if window != 0 {
            // On Windows a winit window ID is its HWND.
            self.0.window_event(
                event_loop,
                WindowId::from(window as usize as u64),
                WindowEvent::RedrawRequested,
            );
        }
        self.0.about_to_wait(event_loop);
        // Windows wakes the loop for pending paints. Hidden windows may never deliver one.
        if event_loop.control_flow() == ControlFlow::Poll {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.0.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.0.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.0.memory_warning(event_loop);
    }
}
