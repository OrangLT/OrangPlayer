use crate::tracks::Track;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub enum MprisCommand {
    Raise,
    Quit,
    Next,
    Previous,
    Play,
    Pause,
    PlayPause,
    Stop,
    /// offset in seconds
    Seek(f64),
    /// seconds
    SetPosition(f64),
    OpenUri(String),
    /// None, Track or Playlist
    SetLoopStatus(String),
    SetRate(f64),
    SetShuffle(bool),
    /// 0 to 1
    SetVolume(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MprisState {
    pub track: Option<Track>,
    pub paused: bool,
    pub idle: bool,
    pub position: f64,
    pub duration: f64,
    /// 0 to 100
    pub volume: f64,
    pub speed: f64,
    pub shuffle: bool,
    /// off, one or all
    pub repeat: String,
}

impl Default for MprisState {
    fn default() -> Self {
        Self {
            track: None,
            paused: true,
            idle: true,
            position: 0.0,
            duration: 0.0,
            volume: 80.0,
            speed: 1.0,
            shuffle: false,
            repeat: "off".to_string(),
        }
    }
}

pub fn mpris_loop_to_repeat(loop_status: &str) -> &'static str {
    match loop_status {
        "Track" => "one",
        "Playlist" => "all",
        _ => "off",
    }
}

pub fn repeat_to_mpris_loop(repeat: &str) -> &'static str {
    match repeat {
        "one" => "Track",
        "all" => "Playlist",
        _ => "None",
    }
}

#[cfg(unix)]
mod imp {
    use super::*;
    use crate::paths;
    use crate::tracks;
    use futures_util::StreamExt;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use zbus::names::BusName;
    use zbus::{Connection, Message, MessageStream, ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

    const OBJ_PATH: &str = "/org/mpris/MediaPlayer2";
    const IFACE_ROOT: &str = "org.mpris.MediaPlayer2";
    const IFACE_PLAYER: &str = "org.mpris.MediaPlayer2.Player";
    const IFACE_PROPS: &str = "org.freedesktop.DBus.Properties";
    const IFACE_INTROSPECT: &str = "org.freedesktop.DBus.Introspectable";
    const IFACE_PEER: &str = "org.freedesktop.DBus.Peer";

    const INTROSPECT_XML: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.freedesktop.DBus.Introspectable">
    <method name="Introspect">
      <arg name="xml" type="s" direction="out"/>
    </method>
  </interface>
  <interface name="org.freedesktop.DBus.Peer">
    <method name="Ping"/>
    <method name="GetMachineId">
      <arg name="machine_uuid" type="s" direction="out"/>
    </method>
  </interface>
  <interface name="org.freedesktop.DBus.Properties">
    <method name="Get">
      <arg name="interface" type="s" direction="in"/>
      <arg name="property" type="s" direction="in"/>
      <arg name="value" type="v" direction="out"/>
    </method>
    <method name="GetAll">
      <arg name="interface" type="s" direction="in"/>
      <arg name="properties" type="a{sv}" direction="out"/>
    </method>
    <method name="Set">
      <arg name="interface" type="s" direction="in"/>
      <arg name="property" type="s" direction="in"/>
      <arg name="value" type="v" direction="in"/>
    </method>
    <signal name="PropertiesChanged">
      <arg name="interface" type="s"/>
      <arg name="changed_properties" type="a{sv}"/>
      <arg name="invalidated_properties" type="as"/>
    </signal>
  </interface>
  <interface name="org.mpris.MediaPlayer2">
    <method name="Raise"/>
    <method name="Quit"/>
    <property name="CanQuit" type="b" access="read"/>
    <property name="CanRaise" type="b" access="read"/>
    <property name="HasTrackList" type="b" access="read"/>
    <property name="Identity" type="s" access="read"/>
    <property name="DesktopEntry" type="s" access="read"/>
    <property name="SupportedUriSchemes" type="as" access="read"/>
    <property name="SupportedMimeTypes" type="as" access="read"/>
  </interface>
  <interface name="org.mpris.MediaPlayer2.Player">
    <method name="Next"/>
    <method name="Previous"/>
    <method name="Pause"/>
    <method name="PlayPause"/>
    <method name="Stop"/>
    <method name="Play"/>
    <method name="Seek">
      <arg name="Offset" type="x" direction="in"/>
    </method>
    <method name="SetPosition">
      <arg name="TrackId" type="o" direction="in"/>
      <arg name="Position" type="x" direction="in"/>
    </method>
    <method name="OpenUri">
      <arg name="Uri" type="s" direction="in"/>
    </method>
    <signal name="Seeked">
      <arg name="Position" type="x"/>
    </signal>
    <property name="PlaybackStatus" type="s" access="read"/>
    <property name="LoopStatus" type="s" access="readwrite"/>
    <property name="Rate" type="d" access="readwrite"/>
    <property name="Shuffle" type="b" access="readwrite"/>
    <property name="Metadata" type="a{sv}" access="read"/>
    <property name="Volume" type="d" access="readwrite"/>
    <property name="Position" type="x" access="read"/>
    <property name="MinimumRate" type="d" access="read"/>
    <property name="MaximumRate" type="d" access="read"/>
    <property name="CanGoNext" type="b" access="read"/>
    <property name="CanGoPrevious" type="b" access="read"/>
    <property name="CanPlay" type="b" access="read"/>
    <property name="CanPause" type="b" access="read"/>
    <property name="CanSeek" type="b" access="read"/>
    <property name="CanControl" type="b" access="read"/>
  </interface>
</node>"#;

    struct Shared {
        state: MprisState,
        track_no: u64,
        last_pos: f64,
    }

    enum SignalEvent {
        PropertiesChanged(HashMap<String, OwnedVariant>),
        Seeked(i64),
    }

    struct Inner {
        shared: Mutex<Shared>,
        sig_tx: mpsc::UnboundedSender<SignalEvent>,
    }

    #[derive(Clone)]
    pub struct MprisService {
        inner: Arc<Inner>,
    }

    impl MprisService {
        pub fn start(rt: Handle, commands: mpsc::UnboundedSender<MprisCommand>) -> Self {
            let (sig_tx, sig_rx) = mpsc::unbounded_channel();
            let inner = Arc::new(Inner {
                shared: Mutex::new(Shared {
                    state: MprisState::default(),
                    track_no: 0,
                    last_pos: 0.0,
                }),
                sig_tx,
            });
            let bg_inner = inner.clone();
            rt.spawn(async move {
                run_dbus_server(bg_inner, commands, sig_rx).await;
            });
            Self { inner }
        }

        pub fn channel(rt: Handle) -> (Self, mpsc::UnboundedReceiver<MprisCommand>) {
            let (tx, rx) = mpsc::unbounded_channel();
            (Self::start(rt, tx), rx)
        }

        pub fn update(&self, next: MprisState) {
            let mut changed_props: Vec<&'static str> = Vec::new();
            let mut seeked_pos: Option<i64> = None;

            let (changed_map, seek_emit) = {
                let mut sh = self.inner.shared.lock().unwrap();
                let track_changed = {
                    let prev = &sh.state;
                    let tc = match (&prev.track, &next.track) {
                        (None, None) => false,
                        (Some(a), Some(b)) => {
                            a.key() != b.key()
                                || a.title != b.title
                                || a.artist != b.artist
                                || a.album != b.album
                                || a.art != b.art
                        }
                        _ => true,
                    };
                    if tc {
                        changed_props.push("Metadata");
                        changed_props.push("PlaybackStatus");
                    }
                    if prev.paused != next.paused || prev.idle != next.idle {
                        if !changed_props.contains(&"PlaybackStatus") {
                            changed_props.push("PlaybackStatus");
                        }
                    }
                    if (prev.duration - next.duration).abs() > 0.01
                        && !changed_props.contains(&"Metadata")
                    {
                        changed_props.push("Metadata");
                    }
                    if (prev.volume - next.volume).abs() > 0.001 {
                        changed_props.push("Volume");
                    }
                    if (prev.speed - next.speed).abs() > 0.001 {
                        changed_props.push("Rate");
                    }
                    if prev.shuffle != next.shuffle {
                        changed_props.push("Shuffle");
                    }
                    if prev.repeat != next.repeat {
                        changed_props.push("LoopStatus");
                    }
                    tc
                };
                if track_changed {
                    sh.track_no += 1;
                }
                if (next.position - sh.last_pos).abs() > 2.0 {
                    seeked_pos = Some((next.position.max(0.0) * 1e6) as i64);
                }
                sh.last_pos = next.position;
                sh.state = next;

                let map = if changed_props.is_empty() {
                    None
                } else {
                    let mut m = HashMap::new();
                    for p in changed_props {
                        if let Some(val) = player_property(&sh, p) {
                            m.insert(p.to_string(), val);
                        }
                    }
                    Some(m)
                };
                (map, seeked_pos)
            };

            if let Some(map) = changed_map
                && !map.is_empty()
            {
                let _ = self.inner.sig_tx.send(SignalEvent::PropertiesChanged(map));
            }
            if let Some(pos_us) = seek_emit {
                let _ = self.inner.sig_tx.send(SignalEvent::Seeked(pos_us));
            }
        }
    }

    fn to_owned_variant<'a>(v: Variant<'a>) -> OwnedVariant {
        v.try_into_owned().expect("valid D-Bus variant")
    }

    fn root_properties() -> HashMap<String, OwnedVariant> {
        let mut m = HashMap::new();
        m.insert("CanQuit".to_string(), OwnedVariant::from(true));
        m.insert("CanRaise".to_string(), OwnedVariant::from(true));
        m.insert("HasTrackList".to_string(), OwnedVariant::from(false));
        m.insert(
            "Identity".to_string(),
            to_owned_variant(Variant::from("OrangPlayer")),
        );
        m.insert(
            "DesktopEntry".to_string(),
            to_owned_variant(Variant::from("orangplayer")),
        );
        m.insert(
            "SupportedUriSchemes".to_string(),
            to_owned_variant(Variant::from(vec![
                "file".to_string(),
                "http".to_string(),
                "https".to_string(),
                "spotify".to_string(),
            ])),
        );
        m.insert(
            "SupportedMimeTypes".to_string(),
            to_owned_variant(Variant::from(vec![
                "audio/mpeg".to_string(),
                "audio/flac".to_string(),
                "audio/ogg".to_string(),
                "audio/mp4".to_string(),
                "video/mp4".to_string(),
                "video/x-matroska".to_string(),
                "video/webm".to_string(),
            ])),
        );
        m
    }

    fn build_metadata(sh: &Shared) -> HashMap<String, OwnedVariant> {
        let mut m = HashMap::new();
        let Some(ref t) = sh.state.track.as_ref().filter(|t| !t.is_empty()) else {
            let no_track =
                ObjectPath::try_from("/org/mpris/MediaPlayer2/TrackList/NoTrack").unwrap();
            m.insert("mpris:trackid".to_string(), OwnedVariant::from(no_track));
            return m;
        };

        let path_str = format!("/org/orangplayer/track/{}", sh.track_no);
        if let Ok(obj_path) = ObjectPath::try_from(path_str.as_str()) {
            m.insert("mpris:trackid".to_string(), OwnedVariant::from(obj_path));
        }
        m.insert(
            "xesam:title".to_string(),
            to_owned_variant(Variant::from(t.title.clone())),
        );
        let playable = tracks::playable(t);
        let url_str = if playable.starts_with('/') {
            paths::file_url(&playable)
        } else {
            playable
        };
        m.insert(
            "xesam:url".to_string(),
            to_owned_variant(Variant::from(url_str)),
        );
        if sh.state.duration > 0.0 {
            m.insert(
                "mpris:length".to_string(),
                OwnedVariant::from((sh.state.duration * 1e6) as i64),
            );
        }
        if !t.artist.is_empty() {
            m.insert(
                "xesam:artist".to_string(),
                to_owned_variant(Variant::from(vec![t.artist.clone()])),
            );
        }
        if !t.album.is_empty() {
            m.insert(
                "xesam:album".to_string(),
                to_owned_variant(Variant::from(t.album.clone())),
            );
        }
        if !t.art.is_empty() {
            m.insert(
                "mpris:artUrl".to_string(),
                to_owned_variant(Variant::from(t.art.clone())),
            );
        }
        m
    }

    fn player_property(sh: &Shared, prop: &str) -> Option<OwnedVariant> {
        let st = &sh.state;
        let v = match prop {
            "PlaybackStatus" => {
                let s = if st.idle && st.track.as_ref().is_none_or(|t| t.is_empty()) {
                    "Stopped"
                } else if st.paused {
                    "Paused"
                } else {
                    "Playing"
                };
                to_owned_variant(Variant::from(s))
            }
            "LoopStatus" => to_owned_variant(Variant::from(repeat_to_mpris_loop(&st.repeat))),
            "Rate" => OwnedVariant::from(if st.speed > 0.0 { st.speed } else { 1.0 }),
            "Shuffle" => OwnedVariant::from(st.shuffle),
            "Metadata" => to_owned_variant(Variant::from(build_metadata(sh))),
            "Volume" => OwnedVariant::from((st.volume / 100.0).clamp(0.0, 1.0)),
            "Position" => OwnedVariant::from((st.position.max(0.0) * 1e6) as i64),
            "MinimumRate" => OwnedVariant::from(0.25_f64),
            "MaximumRate" => OwnedVariant::from(4.0_f64),
            "CanGoNext" | "CanGoPrevious" | "CanPlay" | "CanPause" | "CanSeek" | "CanControl" => {
                OwnedVariant::from(true)
            }
            _ => return None,
        };
        Some(v)
    }

    fn player_properties(sh: &Shared) -> HashMap<String, OwnedVariant> {
        const NAMES: &[&str] = &[
            "PlaybackStatus",
            "LoopStatus",
            "Rate",
            "Shuffle",
            "Metadata",
            "Volume",
            "Position",
            "MinimumRate",
            "MaximumRate",
            "CanGoNext",
            "CanGoPrevious",
            "CanPlay",
            "CanPause",
            "CanSeek",
            "CanControl",
        ];
        let mut m = HashMap::new();
        for &name in NAMES {
            if let Some(v) = player_property(sh, name) {
                m.insert(name.to_string(), v);
            }
        }
        m
    }

    async fn run_dbus_server(
        inner: Arc<Inner>,
        commands: mpsc::UnboundedSender<MprisCommand>,
        mut sig_rx: mpsc::UnboundedReceiver<SignalEvent>,
    ) {
        let Ok(conn) = Connection::session().await else {
            return;
        };

        if conn
            .request_name("org.mpris.MediaPlayer2.orangplayer")
            .await
            .is_err()
        {
            let fallback = format!(
                "org.mpris.MediaPlayer2.orangplayer.instance{}",
                std::process::id()
            );
            let _ = conn.request_name(fallback.as_str()).await;
        }

        let mut stream = MessageStream::from(&conn);
        loop {
            tokio::select! {
                ev = sig_rx.recv() => {
                    let Some(ev) = ev else { break };
                    match ev {
                        SignalEvent::PropertiesChanged(changed) => {
                            let invalidated: Vec<String> = Vec::new();
                            let _ = conn
                                .emit_signal(
                                    None::<BusName<'_>>,
                                    OBJ_PATH,
                                    IFACE_PROPS,
                                    "PropertiesChanged",
                                    &(IFACE_PLAYER, changed, invalidated),
                                )
                                .await;
                        }
                        SignalEvent::Seeked(pos_us) => {
                            let _ = conn
                                .emit_signal(
                                    None::<BusName<'_>>,
                                    OBJ_PATH,
                                    IFACE_PLAYER,
                                    "Seeked",
                                    &(pos_us,),
                                )
                                .await;
                        }
                    }
                }
                msg = stream.next() => {
                    let Some(msg) = msg else { break };
                    if let Ok(msg) = msg {
                        handle_message(&conn, &inner, &commands, &msg).await;
                    }
                }
            }
        }
    }

    async fn handle_message(
        conn: &Connection,
        inner: &Inner,
        commands: &mpsc::UnboundedSender<MprisCommand>,
        msg: &Message,
    ) {
        let header = msg.header();
        if header.message_type() != zbus::message::Type::MethodCall {
            return;
        }
        if header.path().map(|p| p.as_str()) != Some(OBJ_PATH) {
            return;
        }
        let iface = header.interface().map(|i| i.as_str()).unwrap_or("");
        let member = header.member().map(|m| m.as_str()).unwrap_or("");

        match (iface, member) {
            (IFACE_INTROSPECT, "Introspect") | ("", "Introspect") => {
                let _ = conn.reply(&header, &INTROSPECT_XML).await;
            }
            (IFACE_PEER, "Ping") => {
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PEER, "GetMachineId") => {
                let id = std::fs::read_to_string("/etc/machine-id")
                    .or_else(|_| std::fs::read_to_string("/var/lib/dbus/machine-id"))
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let _ = conn.reply(&header, &id).await;
            }
            (IFACE_PROPS, "Get") => {
                let Ok((req_iface, req_prop)): Result<(String, String), _> =
                    msg.body().deserialize()
                else {
                    let _ = conn
                        .reply_error(
                            &header,
                            "org.freedesktop.DBus.Error.InvalidArgs",
                            &"Invalid Get arguments",
                        )
                        .await;
                    return;
                };
                let val = match req_iface.as_str() {
                    IFACE_ROOT => root_properties().remove(&req_prop),
                    IFACE_PLAYER => {
                        let sh = inner.shared.lock().unwrap();
                        player_property(&sh, &req_prop)
                    }
                    _ => None,
                };
                match val {
                    Some(v) => {
                        let _ = conn.reply(&header, &v).await;
                    }
                    None => {
                        let _ = conn
                            .reply_error(
                                &header,
                                "org.freedesktop.DBus.Error.UnknownProperty",
                                &format!("Unknown property {req_iface}.{req_prop}"),
                            )
                            .await;
                    }
                }
            }
            (IFACE_PROPS, "GetAll") => {
                let Ok(req_iface): Result<String, _> = msg.body().deserialize() else {
                    let _ = conn
                        .reply_error(
                            &header,
                            "org.freedesktop.DBus.Error.InvalidArgs",
                            &"Invalid GetAll arguments",
                        )
                        .await;
                    return;
                };
                let map = match req_iface.as_str() {
                    IFACE_ROOT => root_properties(),
                    IFACE_PLAYER => {
                        let sh = inner.shared.lock().unwrap();
                        player_properties(&sh)
                    }
                    _ => HashMap::new(),
                };
                let _ = conn.reply(&header, &map).await;
            }
            (IFACE_PROPS, "Set") => {
                let Ok((req_iface, req_prop, val)): Result<(String, String, OwnedVariant), _> =
                    msg.body().deserialize()
                else {
                    let _ = conn
                        .reply_error(
                            &header,
                            "org.freedesktop.DBus.Error.InvalidArgs",
                            &"Invalid Set arguments",
                        )
                        .await;
                    return;
                };
                if req_iface == IFACE_PLAYER {
                    match req_prop.as_str() {
                        "LoopStatus" => {
                            if let Ok(s) = String::try_from(val) {
                                let _ = commands.send(MprisCommand::SetLoopStatus(s));
                            }
                        }
                        "Rate" => {
                            if let Ok(r) = f64::try_from(val) {
                                let _ = commands.send(MprisCommand::SetRate(r));
                            }
                        }
                        "Shuffle" => {
                            if let Ok(b) = bool::try_from(val) {
                                let _ = commands.send(MprisCommand::SetShuffle(b));
                            }
                        }
                        "Volume" => {
                            if let Ok(v) = f64::try_from(val) {
                                let _ = commands.send(MprisCommand::SetVolume(v));
                            }
                        }
                        _ => {}
                    }
                }
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_ROOT, "Raise") => {
                let _ = commands.send(MprisCommand::Raise);
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_ROOT, "Quit") => {
                let _ = commands.send(MprisCommand::Quit);
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "Next") => {
                let _ = commands.send(MprisCommand::Next);
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "Previous") => {
                let _ = commands.send(MprisCommand::Previous);
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "Pause") => {
                let _ = commands.send(MprisCommand::Pause);
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "PlayPause") => {
                let _ = commands.send(MprisCommand::PlayPause);
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "Stop") => {
                let _ = commands.send(MprisCommand::Stop);
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "Play") => {
                let _ = commands.send(MprisCommand::Play);
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "Seek") => {
                if let Ok(offset_us) = msg.body().deserialize::<i64>() {
                    let _ = commands.send(MprisCommand::Seek(offset_us as f64 / 1e6));
                }
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "SetPosition") => {
                if let Ok((_track_id, pos_us)) =
                    msg.body().deserialize::<(OwnedObjectPath, i64)>()
                {
                    let _ = commands.send(MprisCommand::SetPosition(pos_us as f64 / 1e6));
                }
                let _ = conn.reply(&header, &()).await;
            }
            (IFACE_PLAYER, "OpenUri") => {
                if let Ok(uri) = msg.body().deserialize::<String>() {
                    let _ = commands.send(MprisCommand::OpenUri(uri));
                }
                let _ = conn.reply(&header, &()).await;
            }
            _ => {
                let _ = conn
                    .reply_error(
                        &header,
                        "org.freedesktop.DBus.Error.UnknownMethod",
                        &format!("Unknown method {iface}.{member}"),
                    )
                    .await;
            }
        }
    }
}

#[cfg(windows)]
#[path = "smtc.rs"]
mod imp;

pub use imp::MprisService;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_loop_status_mapping() {
        assert_eq!(repeat_to_mpris_loop("off"), "None");
        assert_eq!(repeat_to_mpris_loop("one"), "Track");
        assert_eq!(repeat_to_mpris_loop("all"), "Playlist");
        assert_eq!(mpris_loop_to_repeat("None"), "off");
        assert_eq!(mpris_loop_to_repeat("Track"), "one");
        assert_eq!(mpris_loop_to_repeat("Playlist"), "all");
    }
}
