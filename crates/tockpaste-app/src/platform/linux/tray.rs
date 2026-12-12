use super::{Command, Event, Events, Locale, Palette};
use ksni::{MenuItem, TrayMethods, menu::StandardItem};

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
                    handle = Tray {
                        events: events.clone(),
                        state,
                    }
                    .spawn()
                    .await
                    .ok();
                    events.send(Event::Tray(handle.is_some()));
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
    fn item(&self, label: &'static str, command: Command) -> MenuItem<Self> {
        StandardItem {
            label: self.state.locale.text(label).to_owned(),
            activate: Box::new(move |tray: &mut Self| tray.events.send(Event::Command(command))),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "tockpaste".into()
    }

    fn title(&self) -> String {
        "TockPaste".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let icon = self.state.palette.icon();
        let mut data = icon.rgba.clone();
        for pixel in data.chunks_exact_mut(4) {
            pixel.rotate_right(1); // RGBA to network-order ARGB
        }
        vec![ksni::Icon {
            width: icon.width as i32,
            height: icon.height as i32,
            data,
        }]
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.events.send(Event::Command(Command::Open));
    }

    fn secondary_activate(&mut self, _: i32, _: i32) {
        self.events.send(Event::Command(Command::Quick));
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
        items.push(self.item("about", Command::About));
        items.push(self.item("exit", Command::Exit));
        items
    }

    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        self.events.send(Event::Tray(false));
        true
    }

    fn watcher_online(&self) {
        self.events.send(Event::Tray(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray as _;

    #[test]
    fn menu_tracks_locale_and_vault_state_and_dispatches_commands() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut tray = Tray {
            events: Events {
                ctx: Default::default(),
                tx,
            },
            state: State {
                visible: true,
                unlocked: false,
                palette: Palette::default(),
                locale: Locale::from_code("en"),
            },
        };
        assert_eq!(tray.menu().len(), 5);
        tray.state.locale = Locale::from_code("ru");
        tray.state.unlocked = true;
        let menu = tray.menu();
        assert_eq!(menu.len(), 6);
        let MenuItem::Standard(lock) = &menu[2] else {
            panic!("missing lock action")
        };
        assert_eq!(lock.label, tray.state.locale.text("lock"));
        (lock.activate)(&mut tray);
        assert!(matches!(rx.try_recv(), Ok(Event::Command(Command::Lock))));
        tray.watcher_offline(ksni::OfflineReason::No);
        assert!(matches!(rx.try_recv(), Ok(Event::Tray(false))));
    }
}
