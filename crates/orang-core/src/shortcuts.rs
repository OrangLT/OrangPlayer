use crate::control::{Amount, Command, Control, WindowCommand};
use crate::settings::AppSettings;
use futures_util::StreamExt;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tokio::task::JoinHandle;
use zbus::zvariant::{OwnedVariant, Variant};
use zbus::{Connection, OwnedObjectPath, Proxy};

pub const KEY: &str = "desktop/globalShortcuts";
const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";

static CONTROL: OnceLock<Control> = OnceLock::new();
static TASK: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

type Options<'a> = HashMap<&'a str, Variant<'a>>;

fn all() -> [(&'static str, &'static str, Command); 9] {
    [
        ("play-pause", "Play or pause", Command::PlayPause),
        ("next", "Next song", Command::Next),
        ("previous", "Previous song", Command::Previous),
        ("volume-up", "Volume up", Command::Volume(Amount::By(5.0))),
        ("volume-down", "Volume down", Command::Volume(Amount::By(-5.0))),
        ("like", "Like this song", Command::Like(None)),
        ("toggle", "Show or hide the player", Command::Window(WindowCommand::Toggle)),
        ("mini", "Mini player", Command::Window(WindowCommand::Mini)),
        ("pip", "Picture in picture", Command::Window(WindowCommand::Pip)),
    ]
}

/// other desktops ask with a dialog, so there its off by default
pub fn enabled(s: &AppSettings) -> bool {
    s.store.get_bool(KEY, std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some())
}

pub fn init(control: Control, on: bool) {
    let _ = CONTROL.set(control);
    set(on);
}

pub fn set(on: bool) {
    let mut task = TASK.lock().unwrap();
    if let Some(t) = task.take() {
        // the portal closes the session with the connection
        t.abort();
    }
    if let Some(ctl) = CONTROL.get().filter(|_| on) {
        *task = Some(ctl.runtime.spawn(async move {
            if let Err(e) = listen(ctl).await {
                eprintln!("global shortcuts: {e}");
            }
        }));
    }
}

/// every portal call answers later with a signal on its own object
async fn ask<B>(conn: &Connection, method: &str, token: &str, body: &B) -> zbus::Result<HashMap<String, OwnedVariant>>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let name = conn.unique_name().map(|n| n.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
    let path = format!("/org/freedesktop/portal/desktop/request/{name}/{token}");
    let request = Proxy::new(conn, DEST, path, "org.freedesktop.portal.Request").await?;
    let mut answers = request.receive_signal("Response").await?;
    conn.call_method(Some(DEST), PATH, Some(IFACE), method, body).await?;
    let msg = answers.next().await.ok_or_else(|| zbus::Error::Failure("no answer".into()))?;
    let (code, results): (u32, HashMap<String, OwnedVariant>) = msg.body().deserialize()?;
    if code == 0 { Ok(results) } else { Err(zbus::Error::Failure(format!("{method} was refused"))) }
}

async fn listen(ctl: &Control) -> zbus::Result<()> {
    let conn = Connection::session().await?;
    let none: Options = HashMap::new();
    // without a sandbox the portal learns the app id only from this
    let _ = conn.call_method(Some(DEST), PATH, Some("org.freedesktop.host.portal.Registry"), "Register", &("orangplayer", none)).await;

    let opts: Options = HashMap::from([("handle_token", "orangsession".into()), ("session_handle_token", "orangplayer".into())]);
    let made = ask(&conn, "CreateSession", "orangsession", &(opts,)).await?;
    let handle = made.get("session_handle").and_then(|v| v.downcast_ref::<String>().ok()).unwrap_or_default();
    let session = OwnedObjectPath::try_from(handle).map_err(|e| zbus::Error::Failure(e.to_string()))?;

    let portal = Proxy::new(&conn, DEST, PATH, IFACE).await?;
    let mut pressed = portal.receive_signal("Activated").await?;
    let commands = all();
    let list: Vec<(&str, Options)> = commands.iter().map(|(id, text, _)| (*id, HashMap::from([("description", (*text).into())]))).collect();
    let opts: Options = HashMap::from([("handle_token", "orangbind".into())]);
    ask(&conn, "BindShortcuts", "orangbind", &(&session, list, "", opts)).await?;

    while let Some(msg) = pressed.next().await {
        let (from, id, _, _): (OwnedObjectPath, String, u64, HashMap<String, OwnedVariant>) = msg.body().deserialize()?;
        if let Some((_, _, cmd)) = commands.iter().find(|(name, _, _)| from == session && *name == id) {
            let _ = ctl.run(cmd.clone());
        }
    }
    Ok(())
}
