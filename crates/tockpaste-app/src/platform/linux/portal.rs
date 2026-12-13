use super::{Command, Event, Events, Locale, Message};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut, Shortcut};
use futures_lite::{StreamExt, stream};

const QUICK: &str = "quick-panel";

pub(super) fn start(
    events: Events,
    locale: Locale,
    preferred: String,
) -> async_channel::Sender<()> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        // The wlr portal does not implement GlobalShortcuts. On a minimal
        // labwc desktop even D-Bus activation can take several minutes.
        if let Some(settings) = super::labwc::Settings::detect() {
            let binding = settings.active(&preferred).then_some(preferred);
            events.send(Event::Labwc(settings, binding));
            return;
        }
        let mut settings = super::gnome::Settings::detect();
        if let Some(settings) = &mut settings
            && settings.missing_target(&preferred)
        {
            settings.restore = Some(preferred.clone());
        }
        if settings.as_ref().is_some_and(|s| s.active(&preferred)) {
            events.send(Event::CustomShortcut(settings.unwrap(), Some(preferred)));
        } else if async_io::block_on(listen(&events, locale, rx, &mut settings)).is_err() {
            events.send(if let Some(settings) = settings {
                Event::CustomShortcut(settings, None)
            } else {
                Event::Failed(Message::new("shortcut_unavailable"))
            });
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
    settings: &mut Option<super::gnome::Settings>,
) -> Result<(), ashpd::Error> {
    // A standalone executable has no sandbox ID. Plasma needs the desktop
    // entry ID on the same connection before it can assign a global shortcut.
    // Older portals can still provide shortcuts without the host registry.
    if let Ok(id) = ashpd::AppID::try_from(super::APP_ID) {
        let _ = ashpd::register_host_app(id).await;
    }
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session().await?;
    // ashpd serializes a session as its D-Bus object path.
    let path = serde_json::to_value(&session).expect("session path is a string");
    let activated = portal.receive_activated().await?;
    let changed = portal.receive_shortcuts_changed().await?;
    let closed = session.receive_closed().await?;
    // A first-time BindShortcuts may open a permission dialog. During login
    // only restore a binding the user has already approved.
    if events.ctx.waiting_for_ui() {
        let saved = portal
            .list_shortcuts(&session)
            .await
            .and_then(|request| request.response())
            .ok()
            .and_then(|result| binding(result.shortcuts()));
        if saved.is_none() {
            if let Some(settings) = settings.take() {
                let _ = session.close().await;
                events.send(Event::CustomShortcut(settings, None));
                return Ok(());
            }
            events.send(Event::Binding(None));
            if configure.recv().await.is_err() {
                return Ok(());
            }
        }
    }
    // ListShortcuts can return a previous session's bindings. Bind once per new
    // session and use the compositor's actual shortcut description in the UI.
    let shortcut = NewShortcut::new(QUICK, format!("TockPaste · {}", locale.text("quick_panel")))
        .preferred_trigger("CTRL+ALT+y");
    let result = portal
        .bind_shortcuts(&session, &[shortcut], None)
        .await?
        .response()?;
    let active = binding(result.shortcuts());
    if active.is_none()
        && let Some(settings) = settings.take()
    {
        let _ = session.close().await;
        events.send(Event::CustomShortcut(settings, None));
        return Ok(());
    }
    events.send(Event::Binding(active));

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
