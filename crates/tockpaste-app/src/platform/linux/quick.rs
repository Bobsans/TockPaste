use super::{Command, Event, Events};

// Desktops without GlobalShortcuts can bind a custom command to "tockpaste --quick".
use super::APP_ID as NAME;
const PATH: &str = "/io/github/Bobsans/TockPaste";

struct Launcher(Events);

#[zbus::interface(name = "io.github.Bobsans.TockPaste")]
impl Launcher {
    fn show_main_window(&self) {
        self.0.send(Event::Command(Command::Open));
    }

    fn show_quick_panel(&self) {
        self.0.send(Event::Command(Command::Quick));
    }
}

fn requested() -> bool {
    std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--quick")
}

pub fn forward_launch(background: bool) -> bool {
    let method = if requested() {
        "ShowQuickPanel"
    } else {
        "ShowMainWindow"
    };
    let forwarded = async_io::block_on(async {
        let connection = zbus::Connection::session().await?;
        if background {
            let bus = zbus::fdo::DBusProxy::new(&connection).await?;
            let name = zbus::names::WellKnownName::from_static_str_unchecked(NAME);
            return Ok(bus.name_has_owner(name.into()).await?);
        }
        let proxy = zbus::Proxy::new(&connection, NAME, PATH, NAME).await?;
        proxy.call::<_, _, ()>(method, &()).await.map(|_| true)
    })
    .unwrap_or(false);
    if !forwarded {
        super::wayland::restore_xwayland_display();
    }
    forwarded
}

pub(super) fn start(events: Events) -> Option<zbus::Connection> {
    if requested() {
        events.send(Event::Command(Command::StartQuick));
    }
    // Keep the connection alive with Platform. Only count it as a way back
    // into the app after the session bus has accepted the name.
    async_io::block_on(async {
        zbus::connection::Builder::session()?
            .serve_at(PATH, Launcher(events))?
            .name(NAME)?
            .build()
            .await
    })
    .ok()
}
