#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod camera;
mod locale;
mod platform;
mod preferences;
mod qr_import;
#[cfg(windows)]
mod system_unlock;
mod views;
mod window;

use eframe::egui;
use std::sync::{Arc, OnceLock};

fn app_icon() -> Arc<egui::IconData> {
    static ICON: OnceLock<Arc<egui::IconData>> = OnceLock::new();
    ICON.get_or_init(|| {
        Arc::new(
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/tockpaste.png"))
                .expect("embedded TockPaste icon is a valid PNG"),
        )
    })
    .clone()
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    let Some(_instance) = platform::SingleInstance::acquire()
        .map_err(|error| eframe::Error::AppCreation(error.into()))?
    else {
        return Ok(());
    };

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: window::viewport("TockPaste")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([720.0, 490.0]),
        centered: !cfg!(windows),
        ..Default::default()
    };
    platform::run_native(
        "TockPaste",
        options,
        Box::new(|creation| Ok(Box::new(app::Desktop::new(&creation.egui_ctx)))),
    )
}
