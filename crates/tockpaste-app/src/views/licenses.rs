use super::{ActionIcon, Locale, RichText, ScrollArea, Ui, action_button, egui, search_field};

mod catalog;

struct Component(&'static str, &'static str, &'static [&'static str]);

static BUNDLED: &[Component] = &[
    Component("TockPaste", "MIT", &[include_str!("../../../../LICENSE")]),
    Component(
        "Lucide v0.468.0",
        "ISC",
        &[include_str!("../../assets/lucide-LICENSE.txt")],
    ),
    Component(
        "Noto Sans SC, JP, KR",
        "OFL-1.1",
        &[include_str!("../../assets/NotoSans-OFL.txt")],
    ),
];

fn matches(query: &str) -> Vec<&'static Component> {
    let query = query.trim().to_ascii_lowercase();
    BUNDLED
        .iter()
        .chain(catalog::COMPONENTS)
        .filter(|Component(name, license, _)| {
            query.is_empty()
                || name.to_ascii_lowercase().contains(&query)
                || license.to_ascii_lowercase().contains(&query)
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Licenses {
    pub(super) open: bool,
    query: String,
    selected: Option<&'static Component>,
    results: Option<Vec<&'static Component>>,
}

impl Licenses {
    pub(super) fn back(&mut self) -> bool {
        if self.selected.take().is_some() {
            return true;
        }
        std::mem::take(&mut self.open)
    }

    pub(super) fn show(&mut self, ui: &mut Ui, locale: Locale) {
        let destination = if self.selected.is_some() {
            "licenses"
        } else {
            "about"
        };
        let back = ui.horizontal(|ui| {
            let back = action_button(ui, ActionIcon::Back, locale.text(destination));
            if self.selected.is_none() {
                ui.separator();
                ui.label(RichText::new(locale.text("licenses")).font(super::semibold(16.0)));
            }
            back
        });
        if back.inner.clicked() {
            self.back();
            return;
        }
        if let Some(component) = self.selected {
            component.show(ui, locale);
            return;
        }

        let changed =
            search_field(ui, &mut self.query, locale.text("license_search"), 36.0).changed();
        if changed {
            self.results = None;
        }
        let results = self.results.get_or_insert_with(|| matches(&self.query));
        if results.is_empty() {
            super::caption(ui, locale.text("no_matches"));
            return;
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("license-list")
            .auto_shrink([false, false]);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.spacing_mut().button_padding.y = 4.0;
        scroll.show_rows(ui, 48.0, results.len(), |ui, range| {
            for &component in &results[range] {
                let mut label = egui::text::LayoutJob::default();
                RichText::new(format!("{}\n", component.0))
                    .font(super::semibold(14.0))
                    .append_to(
                        &mut label,
                        ui.style(),
                        egui::FontSelection::Default,
                        egui::Align::Center,
                    );
                RichText::new(component.1).size(12.5).weak().append_to(
                    &mut label,
                    ui.style(),
                    egui::FontSelection::Default,
                    egui::Align::Center,
                );
                let button =
                    egui::Button::new(label).min_size(egui::vec2(ui.available_width(), 48.0));
                if ui.add(button).clicked() {
                    self.selected = Some(component);
                }
            }
        });
    }
}

impl Component {
    fn show(&self, ui: &mut Ui, locale: Locale) {
        ui.label(RichText::new(self.0).font(super::semibold(17.0)).strong());
        super::caption(ui, self.1);
        ui.separator();
        ScrollArea::vertical()
            .id_salt(("license-text", self.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.1 == "MPL-2.0"
                    && let Some((name, version)) = self.0.split_once(" v")
                {
                    let url = format!("https://crates.io/api/v1/crates/{name}/{version}/download");
                    ui.hyperlink_to(locale.text("source_code"), &url)
                        .on_hover_text(&url);
                    ui.add(egui::Label::new(url).wrap().selectable(true));
                }
                for &notice in self.2 {
                    ui.add(
                        egui::Label::new(RichText::new(notice).size(13.0))
                            .wrap()
                            .selectable(true),
                    );
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, process::Command};

    #[test]
    fn embedded_catalog_matches_runtime_dependencies() {
        let output = Command::new(env!("CARGO"))
            .args([
                "tree",
                "--locked",
                "--offline",
                "-p",
                "tockpaste-app",
                "--edges",
                "normal,no-proc-macro",
                "--prefix",
                "none",
            ])
            .output()
            .expect("run cargo tree");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let tree = String::from_utf8(output.stdout).unwrap();
        let expected: BTreeSet<_> = tree
            .lines()
            .filter(|line| !line.starts_with("tockpaste-"))
            .map(|line| line.trim_end_matches(" (*)"))
            .collect();
        let embedded: BTreeSet<_> = catalog::COMPONENTS
            .iter()
            .map(|component| component.0)
            .filter(|name| name.contains(" v"))
            .collect();
        assert_eq!(
            expected, embedded,
            "Regenerate with python tools/collect-licenses.py"
        );
    }

    #[test]
    fn licenses_cover_fonts_dependencies_and_additional_notices() {
        assert_eq!(matches(" ToCkPaSte ")[0].1, "MIT");
        assert_eq!(matches("lucide")[0].1, "ISC");
        assert_eq!(matches("OFL-1.1").len(), 2);
        assert!(matches("Hack Regular")[0].2[0].contains("Bitstream"));
        assert!(
            matches("rqrr")[0]
                .2
                .iter()
                .any(|text| text.contains("Daniel Beer"))
        );
        assert!(
            matches("dpi v")[0]
                .2
                .iter()
                .any(|text| text.contains("rust-lang/libm"))
        );
        #[cfg(target_os = "linux")]
        assert!(
            matches("unicode-ident")[0]
                .2
                .iter()
                .any(|text| text.contains("UNICODE LICENSE V3"))
        );
        assert_eq!(matches("quircs")[0].1, "MIT");
        assert_eq!(matches("option-ext").is_empty(), cfg!(windows));
        assert!(matches("no-such-component").is_empty());
        for component in matches("") {
            assert!(!component.2.is_empty() && component.2.iter().all(|s| !s.trim().is_empty()));
        }
    }

    #[test]
    fn back_preserves_license_search() {
        let mut state = Licenses {
            open: true,
            query: "lucide".to_owned(),
            selected: Some(matches("lucide")[0]),
            ..Default::default()
        };
        assert!(state.back());
        assert!(state.open && state.selected.is_none());
        assert_eq!(state.query, "lucide");
        assert!(state.back());
        assert!(!state.open);
        assert!(!state.back());
    }

    #[test]
    fn about_tab_opens_filtered_notice_and_returns_to_list() {
        let ctx = egui::Context::default();
        let mut app = super::super::TockPaste::new(
            &ctx,
            crate::preferences::Preferences {
                language: "ru".into(),
                show_tray_icon: false,
                hotkey: String::new(),
                ..Default::default()
            },
        );
        app.updates = None;
        app.settings_section = super::super::SettingsSection::About;
        let mut frame = |events| {
            let size = egui::vec2(690.0, 420.0);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let output = ctx.run_ui(input, |root_ui| {
                egui::CentralPanel::default().show_inside(root_ui, |ui| app.settings(ui));
            });
            output
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let click = |labels: &[(String, egui::Pos2)], name: &str| {
            let pos = labels.iter().find(|(s, _)| s.contains(name)).expect(name).1;
            let mut events = vec![egui::Event::PointerMoved(pos)];
            for pressed in [true, false] {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            events
        };
        let about = frame(vec![]);
        assert!(
            !about
                .iter()
                .any(|(s, _)| s.contains("Проверить обновления"))
        );
        frame(click(&about, "Лицензии"));
        let list = frame(vec![]);
        frame(click(&list, "Компонент или лицензия"));
        frame(vec![egui::Event::Text("lucide".into())]);
        let filtered = frame(vec![]);
        assert!(!filtered.iter().any(|(s, _)| s.contains("TockPaste")));
        frame(click(&filtered, "Lucide v"));
        let detail = frame(vec![]);
        assert!(detail.iter().any(|(s, _)| s.contains("Cole Bemis")));
        frame(click(&detail, "Лицензии"));
        let list = frame(vec![]);
        assert!(list.iter().any(|(s, _)| s == "lucide"));
        let about = frame(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(about.iter().any(|(s, _)| s == "TockPaste"));
    }
}
