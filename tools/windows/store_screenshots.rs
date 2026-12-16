//! Render the shipping views with isolated, synthetic data and no desktop capture.
use super::*;
use crate::{palette::Palette, preferences::Appearance};
use eframe::{
    egui_glow,
    glow::{self, HasContext},
};
use tockpaste_core::{Parameters, Record};
use winit::platform::windows::EventLoopBuilderExtWindows;

const SIZE: [u32; 2] = [1920, 1280];
const LOCALES: [&str; 15] = [
    "en", "ru", "be", "de", "es", "fr", "it", "ja", "kk", "ko", "pl", "pt-br", "tr", "uk", "zh-cn",
];

fn example(service: &str, account: &str) -> Record {
    Record::from_base32(
        service,
        account,
        "",
        "JBSWY3DPEHPK3PXP",
        Parameters::default(),
    )
    .unwrap()
}

fn capture(gl: std::sync::Arc<glow::Context>) {
    let output = std::env::var_os("TOCKPASTE_STORE_OUTPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist/microsoft-store/listings")
        });
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Personal.tockpaste");
    let mut vault = Vault::create(&path, "Store samples only", temp.path().join("locks")).unwrap();
    let records = [
        ("GitHub", "alex@example.com"),
        ("GitHub", "team@example.org"),
        ("Google", "alex@example.com"),
        ("Discord", "alex"),
        ("Dropbox", "team@example.org"),
        ("Microsoft", "alex@example.com"),
        ("GitLab", "team@example.org"),
    ];
    vault
        .replace_records(records.map(|(s, a)| example(s, a)).into())
        .unwrap();
    let setup = egui::Context::default();
    let mut app = TockPaste::with_startup(
        &setup,
        Preferences {
            last_file: Some(path),
            language: "en".into(),
            ..Default::default()
        },
        Some((
            Platform::detached(&crate::platform::UiContext::from(&setup)),
            Vec::new(),
        )),
    );
    app.root_visible = true;
    app.waiting_for_main = false;
    app.vault = Some(vault);
    app.autostart = Some(Ok(false));
    app.updates = None;
    app.try_dialog_hello = false;
    let mut painter = egui_glow::Painter::new(gl.clone(), "", None, false).unwrap();
    // SAFETY: The eframe OpenGL context is current throughout this callback.
    // A dedicated color buffer makes the capture independent of monitor DPI.
    let (buffer, color) = unsafe {
        let buffer = gl.create_framebuffer().unwrap();
        let color = gl.create_renderbuffer().unwrap();
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(buffer));
        gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
        gl.renderbuffer_storage(
            glow::RENDERBUFFER,
            glow::RGBA8,
            SIZE[0] as i32,
            SIZE[1] as i32,
        );
        gl.framebuffer_renderbuffer(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::RENDERBUFFER,
            Some(color),
        );
        assert_eq!(
            gl.check_framebuffer_status(glow::FRAMEBUFFER),
            glow::FRAMEBUFFER_COMPLETE
        );
        (buffer, color)
    };
    let only = std::env::var("TOCKPASTE_STORE_LOCALE").ok();
    if let Some(code) = &only {
        assert!(
            LOCALES.contains(&code.as_str()),
            "Unsupported locale: {code}"
        );
    }
    for code in LOCALES {
        if only.as_deref().is_some_and(|lang| lang != code) {
            continue;
        }
        let directory = output.join(code);
        std::fs::create_dir_all(&directory).unwrap();
        app.locale = Locale::from_code(code);
        app.preferences.language = code.into();
        assert_eq!(app.locale.code(), code);
        for (scene, palette, appearance) in [
            ("01-vault", Palette::Sand, Appearance::Light),
            ("02-quick", Palette::Orbit, Appearance::Dark),
            ("03-import", Palette::Layers, Appearance::Light),
            ("04-settings", Palette::Graphite, Appearance::Dark),
            ("05-search", Palette::Spark, Appearance::Dark),
        ] {
            let ctx = egui::Context::default();
            ctx.set_embed_viewports(true);
            app.preferences.palette = palette;
            app.preferences.appearance = appearance;
            appearance.apply(&ctx);
            palette.install(&ctx);
            crate::views::configure_localized_style(&ctx, app.locale);
            app.page = Page::Entries;
            app.selected = 0;
            app.query.clear();
            app.dialog = None;
            app.quick = None;
            app.record_filter = RecordFilter::default();
            match scene {
                "02-quick" => {
                    app.quick = Some(Quick::default());
                    app.quick.as_mut().unwrap().query = "git".into();
                }
                "03-import" => {
                    let mut draft = RecordDraft::new();
                    draft.source = ImportSource::Qr;
                    draft.qr.records = vec![
                        example("Figma", "alex@example.com"),
                        example("Slack", "team@example.org"),
                        example("Trello", "alex@example.com"),
                    ]
                    .into();
                    app.dialog = Some(Dialog::Record(Box::new(draft)));
                }
                "04-settings" => app.page = Page::Settings,
                "05-search" => {
                    app.query = "team".into();
                    app.selected = 1;
                }
                _ => {}
            }
            // Let egui measure the panels, load the font atlas and settle animations.
            for pass in 0..5 {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 640.),
                    )),
                    time: Some(pass as f64 * 0.25),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(2.);
                let frame = ctx.run_ui(input, |root_ui| {
                    let ctx = &root_ui.ctx().clone();
                    app.render_main(root_ui);
                    if app.quick.is_some() {
                        app.paint_quick(root_ui, egui::ViewportClass::EmbeddedWindow);
                    }
                    if app.dialog.is_some() {
                        app.render_dialog(ctx);
                    }
                });
                let shapes = ctx.tessellate(frame.shapes, frame.pixels_per_point);
                painter.clear(SIZE, [0., 0., 0., 1.]);
                painter.paint_and_update_textures(
                    SIZE,
                    frame.pixels_per_point,
                    &shapes,
                    &frame.textures_delta,
                );
            }
            let image = painter.read_screen_rgba(SIZE);
            image::save_buffer(
                directory.join(format!("{scene}.png")),
                image.as_raw(),
                SIZE[0],
                SIZE[1],
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        println!("Captured {code}");
    }
    painter.destroy();
    // SAFETY: The objects belong to this context and are no longer in use.
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.bind_renderbuffer(glow::RENDERBUFFER, None);
        gl.delete_renderbuffer(color);
        gl.delete_framebuffer(buffer);
    }
}

struct Finished;

impl eframe::App for Finished {
    fn ui(&mut self, root_ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = &root_ui.ctx().clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

#[test]
#[ignore = "requires Windows OpenGL and renders the Store screenshots"]
fn render_store_screenshots() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_visible(false)
            .with_inner_size([64., 64.]),
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "TockPaste Store capture",
        options,
        Box::new(|cc| {
            capture(cc.gl.clone().unwrap());
            Ok(Box::new(Finished))
        }),
    )
    .unwrap();
}
