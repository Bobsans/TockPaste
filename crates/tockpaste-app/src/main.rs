#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod camera;
mod locale;
mod otp_index;
mod palette;
mod platform;
mod preferences;
mod qr_import;
#[cfg(windows)]
mod system_unlock;
mod updates;
mod views;
mod window;

#[cfg(windows)]
fn windows_graphics() -> eframe::egui_wgpu::WgpuConfiguration {
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    let instance = &mut setup.instance_descriptor;
    instance.backends = wgpu::Backends::DX12;
    // Give each viewport its own DirectComposition surface. A plain HWND
    // swap chain is opaque and would hide the system acrylic backdrop.
    instance.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    // Keep allocations small for a tray app with a few UI textures.
    setup.power_preference = wgpu::PowerPreference::LowPower;
    let descriptor = setup.device_descriptor;
    setup.device_descriptor = std::sync::Arc::new(move |adapter| wgpu::DeviceDescriptor {
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..descriptor(adapter)
    });
    eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: setup.into(),
        ..Default::default()
    }
}

fn main() -> eframe::Result {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let background = std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--background");
    #[cfg(target_os = "linux")]
    if platform::forward_launch(background) {
        return Ok(());
    }

    #[cfg(windows)]
    let Some(_instance) = platform::SingleInstance::acquire(background)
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
        #[cfg(windows)]
        renderer: eframe::Renderer::Wgpu,
        #[cfg(windows)]
        wgpu_options: windows_graphics(),
        #[cfg(not(windows))]
        renderer: eframe::Renderer::Glow,
        viewport: window::viewport("TockPaste", preferences.palette)
            .with_inner_size(window::outer_size([920.0, 604.0]))
            .with_min_inner_size(window::outer_size([720.0, 490.0])),
        centered: !cfg!(windows),
        ..Default::default()
    };
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    return platform::run_native(options, preferences, background);
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    eframe::run_native(
        "TockPaste",
        options,
        Box::new(move |creation| {
            Ok(Box::new(app::Desktop::new(
                &creation.egui_ctx,
                preferences,
                None,
            )))
        }),
    )
}
