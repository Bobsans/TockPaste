use super::{Command, Event, Events, Locale, Palette};
use ksni::{MenuItem, TrayMethods, menu::StandardItem};
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) struct State {
    pub visible: bool,
    pub locale: Locale,
    pub palette: Palette,
    pub unlocked: bool,
}

struct Tray {
    events: Events,
    state: State,
    watcher_reported: Cell<bool>,
}

fn cinnamon(desktops: &str) -> bool {
    desktops.split(':').any(|name| {
        name.eq_ignore_ascii_case("X-Cinnamon") || name.eq_ignore_ascii_case("Cinnamon")
    })
}

async fn register(events: &Events, state: State) -> Option<ksni::Handle<Tray>> {
    let icon = || Tray {
        events: events.clone(),
        state,
        watcher_reported: Cell::new(false),
    };
    match icon().spawn().await {
        Ok(handle) => {
            events.send(Event::Tray(true));
            Some(handle)
        }
        Err(ksni::Error::Watcher(zbus::fdo::Error::ServiceUnknown(_))) => {
            // Cinnamon's watcher owns the KDE name, but D-Bus activation uses
            // the XApp name. Never start a competing watcher on other desktops.
            if cinnamon(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
                && let Ok(bus) = zbus::Connection::session().await
                && let Ok(proxy) = zbus::fdo::DBusProxy::new(&bus).await
            {
                let name = zbus::names::WellKnownName::from_static_str_unchecked(
                    "org.x.StatusNotifierWatcher",
                );
                let _ = proxy.start_service_by_name(name, 0).await;
            }
            // Keep listening for a late watcher. A live handle alone does not
            // mean the user can restore a hidden window via the tray.
            let handle = icon().assume_sni_available(true).spawn().await.ok()?;
            handle
                .update(|icon| {
                    if !icon.watcher_reported.get() {
                        icon.events.send(Event::Tray(true));
                    }
                })
                .await?;
            Some(handle)
        }
        Err(_) => None,
    }
}

pub(super) fn start(events: Events, initial: State) -> async_channel::Sender<State> {
    let (tx, rx) = async_channel::unbounded();
    tx.try_send(initial).unwrap();
    // Registration may wait for the desktop over D-Bus. Never block a GUI frame.
    std::thread::spawn(move || {
        async_io::block_on(async {
            let mut handle: Option<ksni::Handle<Tray>> = None;
            while let Ok(state) = rx.recv().await {
                if !state.visible {
                    if let Some(tray) = handle.take() {
                        tray.shutdown().await;
                    }
                    events.send(Event::Tray(false));
                } else if let Some(tray) = &handle {
                    if tray.update(|icon| icon.state = state).await.is_none() {
                        handle = None;
                        events.send(Event::Tray(false));
                    }
                } else {
                    handle = register(&events, state).await;
                    if handle.is_none() {
                        events.send(Event::Tray(false));
                    }
                }
            }
            if let Some(tray) = handle {
                tray.shutdown().await;
            }
        })
    });
    tx
}

impl Tray {
    fn dispatch(&self, command: Command) {
        self.events.send(Event::Command(command));
    }

    fn item(&self, label: &'static str, command: Command) -> MenuItem<Self> {
        StandardItem {
            label: self.state.locale.text(label).to_owned(),
            activate: Box::new(move |tray: &mut Self| tray.dispatch(command)),
            ..Default::default()
        }
        .into()
    }
}

fn pixmaps(palette: Palette) -> Vec<ksni::Icon> {
    use image::{RgbaImage, imageops};
    use std::sync::OnceLock;
    static CACHE: [OnceLock<Vec<ksni::Icon>>; Palette::ALL.len()] =
        [const { OnceLock::new() }; Palette::ALL.len()];
    CACHE[palette as usize]
        .get_or_init(|| {
            let icon = palette.icon();
            let mut source =
                RgbaImage::from_raw(icon.width, icon.height, icon.rgba.clone()).unwrap();
            // Filter premultiplied colors so transparent pixels cannot bleed into the edges.
            for pixel in source.pixels_mut() {
                let alpha = u16::from(pixel[3]);
                for channel in &mut pixel.0[..3] {
                    *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
            [16, 20, 22, 24, 32, 48, 64]
                .into_iter()
                .map(|size| {
                    let mut data =
                        imageops::resize(&source, size, size, imageops::FilterType::Triangle)
                            .into_raw();
                    for pixel in data.chunks_exact_mut(4) {
                        let alpha = u16::from(pixel[3]);
                        // Tiny residual coverage becomes a bright speck after unpremultiplication.
                        if alpha <= 2 {
                            pixel.fill(0);
                        } else {
                            for channel in &mut pixel[..3] {
                                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha)
                                    .min(255) as u8;
                            }
                            pixel.rotate_right(1); // StatusNotifierItem uses network-order ARGB.
                        }
                    }
                    ksni::Icon {
                        width: size as i32,
                        height: size as i32,
                        data,
                    }
                })
                .collect()
        })
        .clone()
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "tockpaste".into()
    }

    fn title(&self) -> String {
        "TockPaste".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        pixmaps(self.state.palette)
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.dispatch(Command::Open);
    }

    fn secondary_activate(&mut self, _: i32, _: i32) {
        self.dispatch(Command::Quick);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items = vec![
            self.item("tray_open", Command::Open),
            self.item("quick_panel", Command::Quick),
        ];
        if self.state.unlocked {
            items.push(self.item("lock", Command::Lock));
        }
        items.push(MenuItem::Separator);
        items.push(self.item("settings", Command::Settings));
        items.push(self.item("about", Command::About));
        items.push(self.item("exit", Command::Exit));
        items
    }

    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        self.watcher_reported.set(true);
        self.events.send(Event::Tray(false));
        true
    }

    fn watcher_online(&self) {
        self.watcher_reported.set(true);
        self.events.send(Event::Tray(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray as _;

    #[test]
    fn xapp_activation_is_specific_to_cinnamon() {
        assert!(cinnamon("X-Cinnamon"));
        assert!(cinnamon("cinnamon:GNOME"));
        assert!(!cinnamon("ubuntu:GNOME"));
        assert!(!cinnamon("KDE"));
    }

    #[test]
    fn menu_tracks_locale_and_vault_state_and_dispatches_commands() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut tray = Tray {
            watcher_reported: Cell::new(false),
            events: Events {
                ctx: crate::platform::UiContext::from(&eframe::egui::Context::default()),
                tx,
            },
            state: State {
                visible: true,
                unlocked: false,
                palette: Palette::default(),
                locale: Locale::from_code("en"),
            },
        };
        assert_eq!(tray.menu().len(), 6);
        tray.state.locale = Locale::from_code("ru");
        tray.state.unlocked = true;
        let menu = tray.menu();
        assert_eq!(menu.len(), 7);
        let MenuItem::Standard(settings) = &menu[4] else {
            panic!("missing settings action")
        };
        (settings.activate)(&mut tray);
        assert!(matches!(
            rx.try_recv(),
            Ok(Event::Command(Command::Settings))
        ));
        let MenuItem::Standard(lock) = &menu[2] else {
            panic!("missing lock action")
        };
        assert_eq!(lock.label, tray.state.locale.text("lock"));
        (lock.activate)(&mut tray);
        assert!(matches!(rx.try_recv(), Ok(Event::Command(Command::Lock))));
        tray.watcher_offline(ksni::OfflineReason::No);
        assert!(matches!(rx.try_recv(), Ok(Event::Tray(false))));
        assert!(tray.watcher_reported.get());
        tray.watcher_online();
        assert!(matches!(rx.try_recv(), Ok(Event::Tray(true))));
    }

    #[test]
    fn tray_sizes_have_clean_transparent_corners() {
        for icon in pixmaps(Palette::Sand) {
            assert_eq!(icon.data.len(), (icon.width * icon.height * 4) as usize);
            assert_eq!(&icon.data[..4], &[0; 4]);
            assert!(icon.data.chunks_exact(4).any(|p| p[0] == 255));
            assert!(
                icon.data
                    .chunks_exact(4)
                    .filter(|p| p[0] == 0)
                    .all(|p| p == [0; 4])
            );
        }
    }
}
