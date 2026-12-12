use super::{Command, Event, Events, Locale, Message};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut, Shortcut};
use futures_lite::{StreamExt, stream};

const QUICK: &str = "quick-panel";

pub(super) fn start(events: Events, locale: Locale) -> async_channel::Sender<()> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        if async_io::block_on(listen(&events, locale, rx)).is_err() {
            events.send(Event::Failed(Message::new("shortcut_unavailable")));
        }
    });
    tx
}

fn binding(shortcuts: &[Shortcut]) -> Option<String> {
    shortcuts
        .iter()
        .find(|shortcut| shortcut.id() == QUICK)
        .map(|shortcut| shortcut.trigger_description().to_owned())
        .filter(|text| !text.is_empty())
}

async fn listen(
    events: &Events,
    locale: Locale,
    configure: async_channel::Receiver<()>,
) -> Result<(), ashpd::Error> {
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session().await?;
    // ashpd serializes a session as its D-Bus object path.
    let path = serde_json::to_value(&session).expect("session path is a string");
    let activated = portal.receive_activated().await?;
    let changed = portal.receive_shortcuts_changed().await?;
    let closed = session.receive_closed().await?;
    // ListShortcuts can return a previous session's bindings. Bind once per new
    // session and use the compositor's actual shortcut description in the UI.
    let shortcut = NewShortcut::new(QUICK, format!("TockPaste · {}", locale.text("quick_panel")))
        .preferred_trigger("CTRL+ALT+o");
    let result = portal
        .bind_shortcuts(&session, &[shortcut], None)
        .await?
        .response()?;
    events.send(Event::Binding(binding(result.shortcuts())));

    enum Signal {
        Activate,
        Changed(Option<String>),
        Configure,
        Closed,
    }
    let signals = activated
        .filter(|a| a.session_handle().as_str() == path && a.shortcut_id() == QUICK)
        .map(|_| Signal::Activate)
        .or(changed
            .filter(|c| c.session_handle().as_str() == path)
            .map(|c| Signal::Changed(binding(c.shortcuts()))))
        .or(closed.map(|_| Signal::Closed))
        .or(configure
            .map(|()| Signal::Configure)
            .chain(stream::once(Signal::Closed)));
    futures_lite::pin!(signals);
    while let Some(signal) = signals.next().await {
        match signal {
            Signal::Activate => events.send(Event::Command(Command::Quick)),
            Signal::Changed(label) => events.send(Event::Binding(label)),
            Signal::Configure => {
                let options = std::collections::HashMap::<&str, zbus::zvariant::Value>::new();
                let result: zbus::Result<()> = portal
                    .call("ConfigureShortcuts", &(&session, "", options))
                    .await;
                if result.is_err() {
                    events.send(Event::ConfigureFailed);
                }
            }
            Signal::Closed => break,
        }
    }
    events.send(Event::Binding(None));
    let _ = session.close().await;
    Ok(())
}
