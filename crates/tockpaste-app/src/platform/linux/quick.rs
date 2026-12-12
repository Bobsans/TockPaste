use super::{Command, Event, Events};

// Desktops without GlobalShortcuts can bind a custom command to "tockpaste --quick".
const NAME: &str = "io.github.Bobsans.TockPaste";
const PATH: &str = "/io/github/Bobsans/TockPaste";

struct QuickPanel(Events);

#[zbus::interface(name = "io.github.Bobsans.TockPaste")]
impl QuickPanel {
    fn show_quick_panel(&self) {
        self.0.send(Event::Command(Command::Quick));
    }
}

fn requested() -> bool {
    std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--quick")
}

pub fn forward_quick_request() -> bool {
    requested()
        && async_io::block_on(async {
            let connection = zbus::Connection::session().await?;
            let proxy = zbus::Proxy::new(&connection, NAME, PATH, NAME).await?;
            proxy.call::<_, _, ()>("ShowQuickPanel", &()).await
        })
        .is_ok()
}

pub(super) fn start(events: Events) -> async_channel::Sender<()> {
    if requested() {
        events.send(Event::Command(Command::Quick));
    }
    let (stop, closed) = async_channel::bounded(1);
    std::thread::spawn(move || {
        async_io::block_on(async {
            let service = zbus::connection::Builder::session()?
                .serve_at(PATH, QuickPanel(events))?
                .name(NAME)?
                .build()
                .await?;
            let _ = closed.recv().await;
            service.close().await
        })
        .ok();
    });
    stop
}
