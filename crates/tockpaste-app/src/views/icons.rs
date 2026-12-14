use eframe::egui::{self, Color32, FontData, FontFamily, FontId, RichText};

pub(crate) const FONT: &[u8] = include_bytes!("../../assets/lucide.ttf");
const LUCIDE: &str = "Lucide";
const SEMIBOLD: &str = "UI Semibold";

#[cfg(windows)]
fn segoe(bytes: Vec<u8>) -> FontData {
    // Center the visible letterforms within the line box used by egui controls.
    FontData::from_owned(bytes).tweak(egui::FontTweak {
        y_offset: -1.0,
        ..Default::default()
    })
}

pub(crate) fn bundled_fonts(language: &str) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        LUCIDE.into(),
        FontData::from_static(FONT)
            .tweak(egui::FontTweak {
                y_offset_factor: 0.10,
                y_offset: -2.0,
                ..Default::default()
            })
            .into(),
    );
    fonts
        .families
        .insert(FontFamily::Name(LUCIDE.into()), vec![LUCIDE.into()]);

    let regular = fonts.families.get_mut(&FontFamily::Proportional).unwrap();
    // Shared Han code points use different letterforms in Japanese and Chinese.
    let mut fallbacks: [(&str, &'static [u8]); 3] = [
        (
            "Noto Sans SC",
            include_bytes!("../../assets/NotoSansSC-subset.ttf"),
        ),
        (
            "Noto Sans JP",
            include_bytes!("../../assets/NotoSansJP-subset.ttf"),
        ),
        (
            "Noto Sans KR",
            include_bytes!("../../assets/NotoSansKR-subset.ttf"),
        ),
    ];
    if language == "ja" {
        fallbacks.swap(0, 1);
    }
    for (name, data) in fallbacks {
        fonts
            .font_data
            .insert(name.into(), FontData::from_static(data).into());
        regular.push(name.into());
    }
    fonts
}

pub(crate) fn configure(ctx: &egui::Context, language: &str) {
    let mut fonts = bundled_fonts(language);
    let regular = fonts.families.get_mut(&FontFamily::Proportional).unwrap();
    // Use locally installed UI fonts without shipping platform font files.
    #[cfg(windows)]
    let dir = std::env::var_os("WINDIR").map(|path| std::path::PathBuf::from(path).join("Fonts"));
    #[cfg(windows)]
    if let Some(bytes) = dir.as_ref().and_then(|path| {
        ["SegUIVar.ttf", "segoeui.ttf"]
            .iter()
            .find_map(|file| std::fs::read(path.join(file)).ok())
    }) {
        fonts
            .font_data
            .insert("Segoe UI".into(), segoe(bytes).into());
        regular.insert(0, "Segoe UI".into());
    }
    let bold = regular.clone();
    #[cfg(windows)]
    let mut bold = bold;
    #[cfg(windows)]
    if let Some(bytes) = dir.and_then(|path| std::fs::read(path.join("seguisb.ttf")).ok()) {
        fonts.font_data.insert(SEMIBOLD.into(), segoe(bytes).into());
        bold.insert(0, SEMIBOLD.into());
    }
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), bold);
    ctx.set_fonts(fonts);
}

pub(crate) fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

// Codepoints in the bundled subset of lucide-static 0.468.0.
#[derive(Clone, Copy)]
pub(crate) enum ActionIcon {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    Window,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    Power,
    #[cfg(any(windows, target_os = "linux"))]
    Exit,
    Folder,
    Add,
    Download,
    Lock,
    Settings,
    Back,
    ChevronDown,
    Copy,
    Edit,
    Delete,
    More,
    Search,
    Alphabetical,
    Manual,
    Theme,
    #[cfg(windows)]
    Hello,
    Language,
    Keyboard,
    Shield,
    Eye,
    EyeOff,
    Check,
    Qr,
    Link,
    Key,
    Layers,
    Camera,
    Image,
    Info,
}

impl ActionIcon {
    pub(crate) fn glyph(self) -> char {
        match self {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Window => '\u{e12f}',
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Power => '\u{e143}',
            #[cfg(any(windows, target_os = "linux"))]
            Self::Exit => '\u{e111}',
            Self::Folder => '\u{e246}',
            Self::Add => '\u{e140}',
            Self::Download => '\u{e0b6}',
            Self::Lock => '\u{e535}',
            Self::Settings => '\u{e157}',
            Self::Back => '\u{e04c}',
            Self::ChevronDown => '\u{e071}',
            Self::Copy => '\u{e0a2}',
            Self::Edit => '\u{e1f8}',
            Self::Delete => '\u{e18d}',
            Self::More => '\u{e0ba}',
            Self::Search => '\u{e154}',
            Self::Alphabetical => '\u{e419}',
            Self::Manual => '\u{e1d0}',
            Self::Theme => '\u{e2b1}',
            #[cfg(windows)]
            Self::Hello => '\u{e374}',
            Self::Language => '\u{e103}',
            Self::Keyboard => '\u{e283}',
            Self::Shield => '\u{e1fe}',
            Self::Eye => '\u{e0be}',
            Self::EyeOff => '\u{e0bf}',
            Self::Check => '\u{e070}',
            Self::Qr => '\u{e5fa}',
            Self::Link => '\u{e107}',
            Self::Key => '\u{e4a7}',
            Self::Layers => '\u{e52d}',
            Self::Camera => '\u{e068}',
            Self::Image => '\u{e0f9}',
            Self::Info => '\u{e0fe}',
        }
    }

    fn font(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(LUCIDE.into()))
    }

    pub(super) fn text(self) -> RichText {
        RichText::new(self.glyph().to_string()).font(Self::font(16.0))
    }

    pub(super) fn paint(
        self,
        painter: &egui::Painter,
        center: egui::Pos2,
        size: f32,
        color: Color32,
    ) {
        // Center the visible glyph, independent of font bearings and layout direction.
        let glyph = painter.layout_no_wrap(self.glyph().to_string(), Self::font(size), color);
        let origin = center - glyph.mesh_bounds.center().to_vec2();
        painter.galley(origin, glyph, color);
    }
}
