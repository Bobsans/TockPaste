use std::sync::{Arc, OnceLock};

use eframe::egui::{self, Color32};
use serde::{Deserialize, Serialize};

use crate::locale::Locale;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Palette {
    #[default]
    Sand,
    Orbit,
    Layers,
    Spark,
    Graphite,
}

pub struct Colors {
    pub background: Color32,
    pub surface: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub secondary: Color32,
}

impl Palette {
    pub const ALL: [Self; 5] = [
        Self::Sand,
        Self::Orbit,
        Self::Layers,
        Self::Spark,
        Self::Graphite,
    ];

    pub fn label(self, locale: Locale) -> &'static str {
        locale.text(match self {
            Self::Sand => "palette_sand",
            Self::Orbit => "palette_orbit",
            Self::Layers => "palette_layers",
            Self::Spark => "palette_spark",
            Self::Graphite => "palette_graphite",
        })
    }

    pub fn colors(self, dark: bool) -> Colors {
        // Background, surface, text, muted text, primary action, timer and confirmation.
        let hex: [u32; 6] = match (self, dark) {
            (Self::Sand, false) => [0xf8efe2, 0xfffcf6, 0x39261d, 0x775f4d, 0xaa480f, 0x8a6100],
            (Self::Sand, true) => [0x211b19, 0x302825, 0xfff6e9, 0xd0bcac, 0xffaa62, 0xf4d47c],
            (Self::Orbit, false) => [0xe8f4f1, 0xffffff, 0x122d2b, 0x526c68, 0x00796b, 0x167054],
            (Self::Orbit, true) => [0x0e1d1d, 0x182b2b, 0xeffbf7, 0xa9c6bf, 0x5ae6c6, 0x9cdba9],
            (Self::Layers, false) => [0xe9effb, 0xffffff, 0x122446, 0x566680, 0x2055cd, 0x00748d],
            (Self::Layers, true) => [0x101a2d, 0x1c2941, 0xeef4ff, 0xafbfd9, 0x8db6ff, 0x65dbe6],
            (Self::Spark, false) => [0xfcedea, 0xfffcfb, 0x391f28, 0x795b64, 0xc32449, 0xad5014],
            (Self::Spark, true) => [0x24181f, 0x35242d, 0xfff2f2, 0xd3b4bb, 0xff8499, 0xffc481],
            (Self::Graphite, false) => [0xebedef, 0xfdfdfd, 0x191b1e, 0x575c63, 0x30343a, 0x50565e],
            (Self::Graphite, true) => [0x090a0c, 0x16181b, 0xf3f4f6, 0xadb2bb, 0xe2e5e9, 0xb5bbc4],
        };
        let [background, surface, text, muted, accent, secondary] = hex.map(|value| {
            let [_, r, g, b] = value.to_be_bytes();
            Color32::from_rgb(r, g, b)
        });
        Colors {
            background,
            surface,
            text,
            muted,
            accent,
            secondary,
        }
    }

    pub fn current(ctx: &egui::Context) -> Self {
        ctx.data(|data| data.get_temp(egui::Id::new("palette")))
            .unwrap_or_default()
    }

    pub fn install(self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("palette"), self));
    }

    pub fn icon_png(self) -> &'static [u8] {
        match self {
            Self::Sand => include_bytes!("../assets/tockpaste.png"),
            Self::Orbit => include_bytes!("../assets/tockpaste-orbit.png"),
            Self::Layers => include_bytes!("../assets/tockpaste-layers.png"),
            Self::Spark => include_bytes!("../assets/tockpaste-spark.png"),
            Self::Graphite => include_bytes!("../assets/tockpaste-graphite.png"),
        }
    }

    // At thumbnail sizes the translucent rim becomes isolated highlights.
    // Keep its coverage, sampling the background just inside the rounded square.
    fn thumbnail_source(self) -> image::RgbaImage {
        let icon = self.icon();
        let source = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
            icon.width,
            icon.height,
            icon.rgba.as_slice(),
        )
        .expect("valid RGBA palette icon");
        let side = icon.width;
        // The outer radius in tockpaste.svg is 26% and the stroke is 1.2%.
        let radius = side * 26 / 100;
        let rim = (side * 12).div_ceil(1000);
        let inset = rim + 1;
        let distance = |v: u32| v.abs_diff(v.clamp(radius, side - 1 - radius));
        let inside = |v: u32| inset + v * (side - 1 - 2 * inset) / (side - 1);
        image::RgbaImage::from_fn(side, side, |x, y| {
            let a = source[(x, y)][3];
            let color = if distance(x).pow(2) + distance(y).pow(2) >= (radius - rim).pow(2) {
                source[(inside(x), inside(y))]
            } else {
                source[(x, y)]
            };
            let [r, g, b, _] = color.0;
            image::Rgba(Color32::from_rgba_unmultiplied(r, g, b, a).to_array())
        })
    }

    pub fn icon_image(self, pixels: u32) -> egui::ColorImage {
        // Filter premultiplied RGBA so transparent pixels contribute no color.
        static SOURCES: [OnceLock<image::RgbaImage>; Palette::ALL.len()] =
            [const { OnceLock::new() }; Palette::ALL.len()];
        let source = SOURCES[self as usize].get_or_init(|| self.thumbnail_source());
        let mut scaled = image::imageops::resize(
            source,
            pixels,
            pixels,
            image::imageops::FilterType::CatmullRom,
        );
        // Cubic filtering can overshoot alpha and leave a bright fringe.
        for pixel in scaled.pixels_mut() {
            let [r, g, b, a] = pixel.0;
            pixel.0 = [r.min(a), g.min(a), b.min(a), a];
        }
        egui::ColorImage::from_rgba_premultiplied([pixels as usize; 2], &scaled)
    }

    pub fn icon(self) -> Arc<egui::IconData> {
        static ICONS: [OnceLock<Arc<egui::IconData>>; Palette::ALL.len()] =
            [const { OnceLock::new() }; Palette::ALL.len()];
        ICONS[self as usize]
            .get_or_init(|| {
                Arc::new(
                    eframe::icon_data::from_png_bytes(self.icon_png())
                        .expect("valid embedded palette icon"),
                )
            })
            .clone()
    }
}
