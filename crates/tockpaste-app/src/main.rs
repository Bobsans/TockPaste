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
    #[cfg(windows)]
    let Some(_instance) = platform::SingleInstance::acquire()
        .map_err(|error| eframe::Error::AppCreation(error.into()))?
    else {
        return Ok(());
    };

    let preferences = preferences::Preferences::load();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: window::viewport("TockPaste", preferences.palette)
            .with_inner_size([920.0, 604.0])
            .with_min_inner_size([720.0, 490.0]),
        centered: !cfg!(windows),
        ..Default::default()
    };
    platform::run_native(
        "TockPaste",
        options,
        Box::new(move |creation| Ok(Box::new(app::Desktop::new(&creation.egui_ctx, preferences)))),
    )
}
