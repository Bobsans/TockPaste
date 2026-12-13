#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod camera;
mod locale;
mod palette;
mod platform;
mod preferences;
mod qr_import;
#[cfg(windows)]
mod system_unlock;
mod views;
mod window;

fn main() -> eframe::Result {
    #[cfg(target_os = "linux")]
    if platform::forward_launch() {
        return Ok(());
    }

    #[cfg(windows)]
    let Some(_instance) = platform::SingleInstance::acquire()
        .map_err(|error| eframe::Error::AppCreation(error.into()))?
    else {
        return Ok(());
    };

    #[cfg(target_os = "linux")]
    let backend =
        platform::window_backend().map_err(|error| eframe::Error::AppCreation(error.into()))?;
    let preferences = preferences::Preferences::load();
    #[cfg(target_os = "linux")]
    platform::install_launcher(preferences.palette);
    let options = eframe::NativeOptions {
        // A Wayland compositor can withhold frame callbacks for occluded windows.
        // Waiting in eglSwapBuffers would block the event loop for all viewports.
        #[cfg(target_os = "linux")]
        vsync: backend != platform::WindowBackend::Wayland,
        #[cfg(target_os = "linux")]
        event_loop_builder: Some(Box::new(move |builder| {
            use winit::platform::wayland::EventLoopBuilderExtWayland;
            use winit::platform::x11::EventLoopBuilderExtX11;
            match backend {
                platform::WindowBackend::X11 => builder.with_x11(),
                platform::WindowBackend::Wayland => builder.with_wayland(),
            };
        })),
        renderer: eframe::Renderer::Glow,
        viewport: window::viewport("TockPaste", preferences.palette)
            .with_inner_size(window::outer_size([920.0, 604.0]))
            .with_min_inner_size(window::outer_size([720.0, 490.0])),
        centered: !cfg!(windows),
        ..Default::default()
    };
    platform::run_native(
        "TockPaste",
        options,
        Box::new(move |creation| {
            #[cfg(target_os = "linux")]
            platform::identify_main(creation);
            Ok(Box::new(app::Desktop::new(&creation.egui_ctx, preferences)))
        }),
    )
}
