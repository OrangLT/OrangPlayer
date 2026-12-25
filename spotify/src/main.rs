use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method, Request};
use librespot_core::{
    authentication::Credentials, cache::Cache, config::SessionConfig, session::Session,
    spotify_id::SpotifyId, spotify_uri::SpotifyUri,
};
use librespot_audio::AudioFile;
use librespot_metadata::audio::{AudioFileFormat, AudioItem};
use librespot_oauth::OAuthClientBuilder;
use librespot_playback::{
    audio_backend,
    config::{AudioFormat, PlayerConfig, VolumeCtrl},
    mixer::{Mixer, MixerConfig, softmixer::SoftMixer},
    player::{Player, PlayerEvent},
};
use librespot_protocol::{
    extended_metadata::{BatchedEntityRequest, EntityRequest, ExtensionQuery},
    extension_kind::ExtensionKind,
    metadata::Track as TrackProto,
    playlist4_external::{Add, ChangeInfo, Delta, Item, ListChanges, Op, Rem, SelectedListContent, op::Kind},
};
use protobuf::{CodedInputStream, CodedOutputStream, EnumOrUnknown, Message, MessageField};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::mpsc,
};

mod effects;

const DESKTOP_ID: &str = "65b708073fc0480ea92a077233ca87bd";
// ncspot client, the only one spotify lets search
const SEARCH_ID: &str = "d420a117a32841c2b3474932e49fb54b";
const REDIRECT_PORT: u16 = 5588;
const SCOPES: &[&str] = &[
    "app-remote-control", "playlist-modify", "playlist-modify-private", "playlist-modify-public",
    "playlist-read", "playlist-read-collaborative", "playlist-read-private", "streaming",
    "ugc-image-upload", "user-follow-modify", "user-follow-read", "user-library-modify",
    "user-library-read", "user-modify", "user-modify-playback-state", "user-modify-private",
    "user-personalized", "user-read-birthdate", "user-read-currently-playing", "user-read-email",
    "user-read-play-history", "user-read-playback-position", "user-read-playback-state",
    "user-read-private", "user-read-recently-played", "user-top-read",
];
const SEARCH_SCOPES: &[&str] = &["user-read-private", "user-library-read", "playlist-read-private"];
// played songs stay on disk still encrypted, like the official client
const AUDIO_CACHE_BYTES: u64 = 2 << 30;

type Out = mpsc::UnboundedSender<Value>;
type Res = Result<Value, String>;

#[derive(Default)]
struct State {
    session: Option<Session>,
    player: Option<Arc<Player>>,
    mixer: Option<Arc<SoftMixer>>,
    name: String,
    image: String,
    premium: bool,
}

struct App {
    dir: PathBuf,
    out: Out,
    state: Mutex<State>,
    search: tokio::sync::Mutex<Option<Value>>,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn track_uri(id: &str) -> String {
    format!("spotify:track:{id}")
}

// collection2v2 isnt in the protocol crate, so its fields are written by hand
fn page_request(username: &str, token: &str) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let mut os = CodedOutputStream::vec(&mut buf);
    os.write_string(1, username).map_err(err)?;
    os.write_string(2, "collection").map_err(err)?;
    if !token.is_empty() {
        os.write_string(3, token).map_err(err)?;
    }
    os.write_int32(4, 300).map_err(err)?;
    os.flush().map_err(err)?;
    drop(os);
    Ok(buf)
}

fn write_request(username: &str, uri: &str, on: bool) -> Result<Vec<u8>, String> {
    let mut item = Vec::new();
    let mut os = CodedOutputStream::vec(&mut item);
    os.write_string(1, uri).map_err(err)?;
    os.write_int32(2, now() as i32).map_err(err)?;
    os.write_bool(3, !on).map_err(err)?;
    os.flush().map_err(err)?;
    drop(os);
    let mut buf = Vec::new();
    let mut os = CodedOutputStream::vec(&mut buf);
    os.write_string(1, username).map_err(err)?;
    os.write_string(2, "collection").map_err(err)?;
    os.write_bytes(3, &item).map_err(err)?;
    os.flush().map_err(err)?;
    drop(os);
    Ok(buf)
}

fn skip(is: &mut CodedInputStream, tag: u32) -> Result<(), String> {
    match tag & 7 {
        0 => is.read_raw_varint64().map(drop),
        1 => is.read_fixed64().map(drop),
        2 => is.read_bytes().map(drop),
        5 => is.read_fixed32().map(drop),
        _ => return Err("bad wire type".into()),
    }
    .map_err(err)
}

fn page_response(body: &[u8]) -> Result<(Vec<String>, String), String> {
    // even a list without songs has a token in it
    if body.is_empty() {
        return Err("empty answer".into());
    }
    let (mut uris, mut next) = (Vec::new(), String::new());
    let mut is = CodedInputStream::from_bytes(body);
    while let Some(tag) = is.read_raw_tag_or_eof().map_err(err)? {
        match tag >> 3 {
            1 => {
                let item = is.read_bytes().map_err(err)?;
                let (mut uri, mut removed) = (String::new(), false);
                let mut it = CodedInputStream::from_bytes(&item);
                while let Some(t) = it.read_raw_tag_or_eof().map_err(err)? {
                    match t >> 3 {
                        1 => uri = it.read_string().map_err(err)?,
                        3 => removed = it.read_bool().map_err(err)?,
                        _ => skip(&mut it, t)?,
                    }
                }
                if !removed && uri.starts_with("spotify:track:") {
                    uris.push(uri);
                }
            }
            2 => next = is.read_string().map_err(err)?,
            _ => skip(&mut is, tag)?,
        }
    }
    Ok((uris, next))
}

/// a liked song without details is still liked, so the player has to hear about it
fn with_missing(uris: &[String], found: Vec<Value>) -> Vec<Value> {
    let mut found: HashMap<String, Value> = found.into_iter().map(|t| (t["uri"].as_str().unwrap_or_default().to_string(), t)).collect();
    uris.iter()
        .map(|u| found.remove(u).unwrap_or_else(|| json!({ "source": "spotify", "id": u.rsplit(':').next(), "uri": u })))
        .collect()
}

fn track_json(t: &TrackProto) -> Option<Value> {
    let id = SpotifyId::from_raw(t.gid()).ok()?.to_base62().ok()?;
    let album = t.album.as_ref();
    let art = album
        .and_then(|a| a.cover_group.as_ref().map(|g| g.image.clone()).filter(|v| !v.is_empty()).or(Some(a.cover.clone())))
        .and_then(|imgs| imgs.into_iter().max_by_key(|i| i.width()))
        .map(|i| format!("https://i.scdn.co/image/{}", hex(i.file_id())));
    let isrc = t.external_id.iter().find(|e| e.type_().eq_ignore_ascii_case("isrc")).map(|e| e.id().to_string());
    Some(json!({
        "source": "spotify",
        "id": id,
        "uri": track_uri(&id),
        "title": t.name(),
        "artist": t.artist.iter().map(|a| a.name()).collect::<Vec<_>>().join(", "),
        "album": album.map(|a| a.name()).unwrap_or_default(),
        "duration": t.duration() as f64 / 1000.0,
        "art": art.unwrap_or_default(),
        "isrc": isrc.unwrap_or_default(),
        "explicit": t.explicit(),
    }))
}

impl App {
    fn send(&self, v: Value) {
        let _ = self.out.send(v);
    }

    fn session(&self) -> Result<Session, String> {
        self.state.lock().unwrap().session.clone().filter(|s| !s.is_invalid()).ok_or_else(|| "not logged in".into())
    }

    fn status(&self) -> Value {
        let st = self.state.lock().unwrap();
        let logged = st.session.as_ref().is_some_and(|s| !s.is_invalid());
        json!({
            "event": "status",
            "loggedIn": logged,
            "user": st.session.as_ref().map(|s| s.username()).unwrap_or_default(),
            "name": st.name,
            "image": st.image,
            "premium": st.premium,
            "search": self.dir.join("search-token.json").exists(),
        })
    }

    fn cache(&self) -> Result<Cache, String> {
        Cache::new(Some(self.dir.join("librespot")), Some(self.dir.join("librespot")), None, None).map_err(err)
    }

    async fn connect(&self, creds: Credentials) -> Result<(), String> {
        let audio = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| if cfg!(windows) { std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("cache")) } else { None })
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"))
            .join("orangplayer/spotify");
        let creds_dir = Some(self.dir.join("librespot"));
        let cache = Cache::new(creds_dir.clone(), creds_dir, Some(audio), Some(AUDIO_CACHE_BYTES)).map_err(err)?;
        let session = Session::new(SessionConfig { client_id: DESKTOP_ID.into(), ..Default::default() }, Some(cache));
        session.connect(creds, true).await.map_err(err)?;

        let mut premium = false;
        // account type arrives a moment after connecting
        for _ in 0..30 {
            if let Some(t) = session.get_user_attribute("type") {
                premium = t == "premium";
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let profile = match session.spclient().get_user_profile(&session.username(), Some(0), Some(0)).await {
            Ok(body) => serde_json::from_slice::<Value>(&body).unwrap_or_default(),
            Err(_) => Value::Null,
        };
        let name = profile["name"].as_str().map(String::from).unwrap_or_else(|| session.username());
        let image = profile["image_url"].as_str().unwrap_or_default().to_string();

        let mut st = self.state.lock().unwrap();
        if let Some(player) = &st.player {
            player.set_session(session.clone());
        } else if premium {
            let mixer = Arc::new(
                SoftMixer::open(MixerConfig { volume_ctrl: VolumeCtrl::Linear, ..Default::default() })
                    .map_err(err)?,
            );
            mixer.set_volume(u16::MAX);
            let backend = audio_backend::find(Some("pulseaudio".into())).or_else(|| audio_backend::find(None)).ok_or("no audio backend")?;
            // no dither and linear mixer, the visualizer can only undo plain scaling
            let config = PlayerConfig { position_update_interval: Some(Duration::from_millis(100)), ditherer: None, ..Default::default() };
            let player = Player::new(config, session.clone(), mixer.get_soft_volume(), move || {
                Box::new(effects::EffectsSink::new(backend(None, AudioFormat::F32))) as Box<dyn audio_backend::Sink>
            });
            spawn_events(player.clone(), self.out.clone());
            st.player = Some(player);
            st.mixer = Some(mixer);
        }
        st.session = Some(session);
        st.name = name;
        st.image = image;
        st.premium = premium;
        Ok(())
    }

    async fn reconnect_if_needed(&self) {
        let stale = self.state.lock().unwrap().session.as_ref().is_some_and(|s| s.is_invalid());
        if stale && let Some(creds) = self.cache().ok().and_then(|c| c.credentials()) {
            let _ = self.connect(creds).await;
            self.send(self.status());
        }
    }

    async fn login(&self) -> Res {
        let client = OAuthClientBuilder::new(DESKTOP_ID, &format!("http://127.0.0.1:{REDIRECT_PORT}/login"), SCOPES.to_vec())
            .open_in_browser()
            .with_custom_message("Logged in to OrangPlayer. You can close this tab.")
            .build()
            .map_err(err)?;
        let token = client.get_access_token_async().await.map_err(err)?;
        self.connect(Credentials::with_access_token(token.access_token)).await?;
        let status = self.status();
        self.send(status.clone());
        Ok(status)
    }

    fn logout(&self) -> Res {
        let mut st = self.state.lock().unwrap();
        if let Some(p) = st.player.take() {
            p.stop();
        }
        if let Some(s) = st.session.take() {
            s.shutdown();
        }
        *st = State::default();
        drop(st);
        let _ = std::fs::remove_file(self.dir.join("librespot/credentials.json"));
        let _ = std::fs::remove_file(self.dir.join("search-token.json"));
        self.send(self.status());
        Ok(Value::Null)
    }

    async fn tracks(&self, session: &Session, uris: &[String]) -> Result<Vec<Value>, String> {
        let mut found: HashMap<String, Value> = HashMap::new();
        for chunk in uris.chunks(200) {
            let req = BatchedEntityRequest {
                entity_request: chunk
                    .iter()
                    .map(|uri| EntityRequest {
                        entity_uri: uri.clone(),
                        query: vec![ExtensionQuery { extension_kind: EnumOrUnknown::new(ExtensionKind::TRACK_V4), ..Default::default() }],
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            let res = session.spclient().get_extended_metadata(req).await.map_err(err)?;
            for array in res.extended_metadata {
                for data in array.extension_data {
                    let Some(any) = data.extension_data.as_ref() else { continue };
                    if let Some(t) = TrackProto::parse_from_bytes(&any.value).ok().as_ref().and_then(track_json) {
                        found.insert(data.entity_uri.clone(), t);
                    }
                }
            }
        }
        Ok(uris.iter().filter_map(|u| found.remove(u)).collect())
    }

    async fn radio(&self, uri: &str, count: usize) -> Res {
        let session = self.session()?;
        let body = session.spclient().get_apollo_station("tracks", uri, Some(count), vec![], true).await.map_err(err)?;
        let v: Value = serde_json::from_slice(&body).map_err(err)?;
        let uris: Vec<String> = v["tracks"].as_array().into_iter().flatten().filter_map(|t| t["uri"].as_str().map(String::from)).filter(|u| u.starts_with("spotify:track:")).collect();
        Ok(Value::Array(self.tracks(&session, &uris).await?))
    }

    async fn playlists(&self) -> Res {
        let session = self.session()?;
        let body = session.spclient().get_rootlist(0, Some(500)).await.map_err(err)?;
        let list = SelectedListContent::parse_from_bytes(&body).map_err(err)?;
        let contents = list.contents.as_ref().ok_or("empty rootlist")?;
        let out: Vec<Value> = contents
            .items
            .iter()
            .zip(contents.meta_items.iter())
            .filter(|(item, _)| item.uri().starts_with("spotify:playlist:"))
            .map(|(item, meta)| {
                let attrs = meta.attributes.as_ref();
                let picture = attrs
                    .map(|a| {
                        if !a.picture().is_empty() {
                            format!("https://i.scdn.co/image/{}", hex(a.picture()))
                        } else {
                            let sizes = &a.picture_size;
                            sizes.iter().find(|p| p.target_name() == "large").or(sizes.first()).map(|p| p.url().to_string()).unwrap_or_default()
                        }
                    })
                    .unwrap_or_default();
                json!({
                    "uri": item.uri(),
                    "name": attrs.map(|a| a.name()).unwrap_or_default(),
                    "picture": picture,
                    "count": meta.length(),
                    "owner": meta.owner_username(),
                })
            })
            .collect();
        Ok(Value::Array(out))
    }

    async fn follow(&self, uri: &str, on: bool) -> Res {
        let session = self.session()?;
        let body = session.spclient().get_rootlist(0, Some(1000)).await.map_err(err)?;
        let list = SelectedListContent::parse_from_bytes(&body).map_err(err)?;
        let index = list.contents.as_ref().and_then(|c| c.items.iter().position(|i| i.uri() == uri));
        let mut item = Item::new();
        item.set_uri(uri.to_string());
        let mut op = Op::new();
        match (on, index) {
            (true, None) => {
                let mut add = Add::new();
                add.set_from_index(0);
                add.items.push(item);
                op.set_kind(Kind::ADD);
                op.add = MessageField::some(add);
            }
            (false, Some(i)) => {
                let mut rem = Rem::new();
                rem.set_from_index(i as i32);
                rem.set_length(1);
                rem.items.push(item);
                op.set_kind(Kind::REM);
                op.rem = MessageField::some(rem);
            }
            _ => return Ok(Value::Null),
        }
        let mut info = ChangeInfo::new();
        info.set_user(session.username());
        info.set_timestamp(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0));
        let mut delta = Delta::new();
        delta.ops.push(op);
        delta.info = MessageField::some(info);
        let mut changes = ListChanges::new();
        changes.set_base_revision(list.revision().to_vec());
        changes.deltas.push(delta);
        let mut h = HeaderMap::new();
        h.insert("Content-Type", HeaderValue::from_static("application/x-protobuf"));
        let endpoint = format!("/playlist/v2/user/{}/rootlist/changes", session.username());
        session.spclient().request(&Method::POST, &endpoint, Some(h), Some(&changes.write_to_bytes().map_err(err)?)).await.map_err(err)?;
        Ok(Value::Null)
    }

    async fn playlist(&self, uri: &str) -> Res {
        let session = self.session()?;
        let id = SpotifyUri::from_uri(uri).map_err(err)?.to_id().map_err(err)?;
        let (mut name, mut uris, mut from) = (String::new(), Vec::new(), 0usize);
        loop {
            let endpoint = format!("/playlist/v2/playlist/{id}?from={from}&length=300");
            let body = session.spclient().request(&Method::GET, &endpoint, None, None).await.map_err(err)?;
            let list = SelectedListContent::parse_from_bytes(&body).map_err(err)?;
            if name.is_empty() {
                name = list.attributes.as_ref().map(|a| a.name().to_string()).unwrap_or_default();
            }
            let items: Vec<String> = list.contents.as_ref().map(|c| c.items.iter().map(|i| i.uri().to_string()).collect()).unwrap_or_default();
            from += items.len();
            uris.extend(items.into_iter().filter(|u| u.starts_with("spotify:track:")));
            if from >= list.length() as usize || from == 0 || !list.contents.as_ref().is_some_and(|c| c.truncated()) {
                break;
            }
        }
        let tracks = self.tracks(&session, &uris).await?;
        Ok(json!({ "uri": uri, "name": name, "tracks": tracks }))
    }

    fn collection_headers() -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert("content-type", HeaderValue::from_static("application/vnd.collection-v2.spotify.proto"));
        h
    }

    async fn liked(&self) -> Res {
        let session = self.session()?;
        let (mut uris, mut token) = (Vec::new(), String::new());
        loop {
            let req = page_request(&session.username(), &token)?;
            let body = session.spclient().request(&Method::POST, "/collection/v2/paging", Some(Self::collection_headers()), Some(&req)).await.map_err(err)?;
            let (page, next) = page_response(&body)?;
            uris.extend(page);
            if next.is_empty() {
                break;
            }
            token = next;
        }
        let found = self.tracks(&session, &uris).await?;
        Ok(Value::Array(with_missing(&uris, found)))
    }

    async fn like(&self, uri: &str, on: bool) -> Res {
        let session = self.session()?;
        let req = write_request(&session.username(), uri, on)?;
        session.spclient().request(&Method::POST, "/collection/v2/write", Some(Self::collection_headers()), Some(&req)).await.map_err(err)?;
        Ok(Value::Null)
    }

    async fn lyrics(&self, id: &str) -> Res {
        let session = self.session()?;
        let mut h = HeaderMap::new();
        h.insert("app-platform", HeaderValue::from_static("WebPlayer"));
        h.insert("accept", HeaderValue::from_static("application/json"));
        let endpoint = format!("/color-lyrics/v2/track/{id}?format=json&market=from_token");
        let body = match session.spclient().request(&Method::GET, &endpoint, Some(h), None).await {
            Ok(b) => b,
            Err(_) => return Ok(Value::Null),
        };
        let v: Value = serde_json::from_slice(&body).map_err(err)?;
        let lyrics = &v["lyrics"];
        let synced = lyrics["syncType"] == "LINE_SYNCED";
        let mut text = String::new();
        for line in lyrics["lines"].as_array().into_iter().flatten() {
            let words = line["words"].as_str().unwrap_or_default();
            if synced {
                let ms: u64 = line["startTimeMs"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                text += &format!("[{:02}:{:02}.{:02}]{}\n", ms / 60000, ms / 1000 % 60, ms % 1000 / 10, words);
            } else {
                text += words;
                text += "\n";
            }
        }
        if text.is_empty() {
            return Ok(Value::Null);
        }
        Ok(json!({ "synced": synced, "body": text, "provider": lyrics["provider"] }))
    }

    fn with_player<F: FnOnce(&Player)>(&self, f: F) -> Res {
        let st = self.state.lock().unwrap();
        let p = st.player.as_ref().ok_or("playback needs Spotify Premium")?;
        f(p);
        Ok(Value::Null)
    }

    fn play(&self, uri: &str, position: f64, paused: bool) -> Res {
        let uri = SpotifyUri::from_uri(uri).map_err(err)?;
        self.with_player(|p| p.load(uri, !paused, (position * 1000.0) as u32))
    }

    fn preload(&self, uri: &str) -> Res {
        let uri = SpotifyUri::from_uri(uri).map_err(err)?;
        self.with_player(|p| p.preload(uri))
    }

    // librespot only keeps fully downloaded songs, so pull the whole file
    async fn cache_track(&self, uri: &str) -> Res {
        static BUSY: Mutex<Option<HashSet<String>>> = Mutex::new(None);
        let session = self.session()?;
        let item = AudioItem::get_file(&session, SpotifyUri::from_uri(uri).map_err(err)?).await.map_err(err)?;
        let formats = [
            AudioFileFormat::OGG_VORBIS_160,
            AudioFileFormat::MP3_160,
            AudioFileFormat::OGG_VORBIS_96,
            AudioFileFormat::MP3_96,
            AudioFileFormat::MP3_256,
            AudioFileFormat::OGG_VORBIS_320,
            AudioFileFormat::MP3_320,
        ];
        let Some(&file_id) = formats.iter().find_map(|f| item.files.get(f)) else { return Ok(Value::Null) };
        if session.cache().and_then(|c| c.file(file_id)).is_some() || !BUSY.lock().unwrap().get_or_insert_default().insert(uri.to_string()) {
            return Ok(Value::Null);
        }
        let file = AudioFile::open(&session, file_id, 40 * 1024).await;
        let done = match file {
            Ok(mut file) if !file.is_cached() => tokio::task::spawn_blocking(move || std::io::copy(&mut file, &mut std::io::sink()).map(|_| ()))
                .await
                .map_err(err)
                .and_then(|r| r.map_err(err)),
            Ok(_) => Ok(()),
            Err(e) => Err(err(e)),
        };
        BUSY.lock().unwrap().get_or_insert_default().remove(uri);
        done.map(|_| Value::Null)
    }

    fn volume(&self, v: f64) -> Res {
        let st = self.state.lock().unwrap();
        if let Some(m) = &st.mixer {
            m.set_volume((v.clamp(0.0, 100.0) / 100.0 * u16::MAX as f64) as u16);
        }
        Ok(Value::Null)
    }

    async fn search_token(&self) -> Result<String, String> {
        let path = self.dir.join("search-token.json");
        let mut guard = self.search.lock().await;
        if guard.is_none() {
            *guard = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
        }
        let tok = guard.as_ref().ok_or("search login needed")?;
        if tok["expires"].as_u64().unwrap_or(0) > now() + 60 {
            return Ok(tok["access"].as_str().unwrap_or_default().into());
        }
        let refresh = tok["refresh"].as_str().unwrap_or_default().to_string();
        let client = OAuthClientBuilder::new(SEARCH_ID, &format!("http://127.0.0.1:{REDIRECT_PORT}/ncspot_login"), SEARCH_SCOPES.to_vec())
            .build()
            .map_err(err)?;
        let fresh = client.refresh_token_async(&refresh).await.map_err(err)?;
        let saved = self.save_search_token(&fresh)?;
        let access = saved["access"].as_str().unwrap_or_default().to_string();
        *guard = Some(saved);
        Ok(access)
    }

    fn save_search_token(&self, t: &librespot_oauth::OAuthToken) -> Result<Value, String> {
        let left = t.expires_at.saturating_duration_since(std::time::Instant::now()).as_secs();
        // the refresh token changes on every refresh, always save the new one
        let v = json!({ "access": t.access_token, "refresh": t.refresh_token, "expires": now() + left });
        let path = self.dir.join("search-token.json");
        std::fs::write(&path, v.to_string()).map_err(err)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(v)
    }

    async fn search_login(&self) -> Res {
        let client = OAuthClientBuilder::new(SEARCH_ID, &format!("http://127.0.0.1:{REDIRECT_PORT}/ncspot_login"), SEARCH_SCOPES.to_vec())
            .open_in_browser()
            .with_custom_message("Spotify search is on in OrangPlayer. You can close this tab.")
            .build()
            .map_err(err)?;
        let token = client.get_access_token_async().await.map_err(err)?;
        *self.search.lock().await = Some(self.save_search_token(&token)?);
        self.send(self.status());
        Ok(Value::Null)
    }

    async fn search(&self, query: &str) -> Res {
        let token = self.search_token().await?;
        let session = self.session()?;
        let mut url = url::Url::parse("https://api.spotify.com/v1/search").map_err(err)?;
        url.query_pairs_mut().append_pair("q", query).append_pair("type", "track").append_pair("limit", "25");
        let req = Request::get(url.as_str())
            .header("authorization", format!("Bearer {token}"))
            .body(Bytes::new())
            .map_err(err)?;
        let body = session.http_client().request_body(req).await.map_err(err)?;
        let v: Value = serde_json::from_slice(&body).map_err(err)?;
        let items = v["tracks"]["items"].as_array().cloned().unwrap_or_default();
        let out: Vec<Value> = items
            .iter()
            .filter_map(|t| {
                let id = t["id"].as_str()?;
                let art = t["album"]["images"].as_array().and_then(|i| i.first()).and_then(|i| i["url"].as_str()).unwrap_or_default();
                Some(json!({
                    "source": "spotify",
                    "id": id,
                    "uri": track_uri(id),
                    "title": t["name"],
                    "artist": t["artists"].as_array().map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
                    "album": t["album"]["name"],
                    "duration": t["duration_ms"].as_f64().unwrap_or(0.0) / 1000.0,
                    "art": art,
                    "isrc": t["external_ids"]["isrc"],
                    "explicit": t["explicit"],
                }))
            })
            .collect();
        Ok(Value::Array(out))
    }

    async fn handle(&self, msg: &Value) -> Res {
        let cmd = msg["cmd"].as_str().unwrap_or_default();
        let s = |k: &str| msg[k].as_str().unwrap_or_default().to_string();
        if !matches!(cmd, "login" | "logout" | "status") {
            self.reconnect_if_needed().await;
        }
        match cmd {
            "status" => Ok(self.status()),
            "login" => self.login().await,
            "logout" => self.logout(),
            "playlists" => self.playlists().await,
            "playlist" => self.playlist(&s("uri")).await,
            "liked" => self.liked().await,
            "like" => self.like(&s("uri"), msg["on"].as_bool().unwrap_or(true)).await,
            "follow" => self.follow(&s("uri"), msg["on"].as_bool().unwrap_or(true)).await,
            "lyrics" => self.lyrics(&s("track")).await,
            "radio" => self.radio(&s("uri"), msg["count"].as_u64().unwrap_or(50) as usize).await,
            "tracks" => {
                let session = self.session()?;
                let uris: Vec<String> = msg["uris"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(String::from)).collect();
                Ok(Value::Array(self.tracks(&session, &uris).await?))
            }
            "play" => self.play(&s("uri"), msg["position"].as_f64().unwrap_or(0.0), msg["paused"].as_bool().unwrap_or(false)),
            "cache" => self.cache_track(&s("uri")).await,
            "preload" => self.preload(&s("uri")),
            "pause" => self.with_player(|p| p.pause()),
            "resume" => self.with_player(|p| p.play()),
            "seek" => self.with_player(|p| p.seek((msg["position"].as_f64().unwrap_or(0.0).max(0.0) * 1000.0) as u32)),
            "stop" => self.with_player(|p| p.stop()),
            "volume" => self.volume(msg["value"].as_f64().unwrap_or(100.0)),
            "effects" => {
                let mut fx = effects::SETTINGS.lock().unwrap();
                fx.gains = [0.0; 10];
                for (i, g) in msg["eq"].as_array().into_iter().flatten().take(10).enumerate() {
                    fx.gains[i] = g.as_f64().unwrap_or(0.0).clamp(-20.0, 20.0);
                }
                fx.balance = msg["balance"].as_f64().unwrap_or(0.0).clamp(-1.0, 1.0);
                fx.width = msg["width"].as_f64().unwrap_or(1.0).clamp(0.0, 3.0);
                Ok(Value::Null)
            }
            "search_login" => self.search_login().await,
            "search_logout" => {
                let _ = std::fs::remove_file(self.dir.join("search-token.json"));
                *self.search.lock().await = None;
                self.send(self.status());
                Ok(Value::Null)
            }
            "search" => self.search(&s("query")).await,
            _ => Err(format!("unknown command {cmd}")),
        }
    }
}

fn spawn_events(player: Arc<Player>, out: Out) {
    let mut events = player.get_player_event_channel();
    tokio::spawn(async move {
        while let Some(ev) = events.recv().await {
            let secs = |ms: u32| ms as f64 / 1000.0;
            let uri = |id: &SpotifyUri| id.to_uri().unwrap_or_default();
            let v = match ev {
                PlayerEvent::Loading { track_id, .. } => json!({ "event": "loading", "uri": uri(&track_id) }),
                PlayerEvent::Playing { track_id, position_ms, .. } => json!({ "event": "playing", "uri": uri(&track_id), "position": secs(position_ms) }),
                PlayerEvent::Paused { track_id, position_ms, .. } => json!({ "event": "paused", "uri": uri(&track_id), "position": secs(position_ms) }),
                PlayerEvent::PositionChanged { track_id, position_ms, .. }
                | PlayerEvent::PositionCorrection { track_id, position_ms, .. }
                | PlayerEvent::Seeked { track_id, position_ms, .. } => json!({ "event": "position", "uri": uri(&track_id), "position": secs(position_ms) }),
                PlayerEvent::EndOfTrack { track_id, .. } => json!({ "event": "end", "uri": uri(&track_id) }),
                PlayerEvent::Unavailable { track_id, .. } => json!({ "event": "unavailable", "uri": uri(&track_id) }),
                PlayerEvent::Stopped { track_id, .. } => json!({ "event": "stopped", "uri": uri(&track_id) }),
                _ => continue,
            };
            let _ = out.send(v);
        }
    });
}

#[tokio::main]
async fn main() {
    let dir = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| {
        let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
        base.join("orangplayer")
    });
    let _ = std::fs::create_dir_all(dir.join("librespot"));
    // the login is saved in here
    #[cfg(unix)]
    let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));

    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        use std::io::Write;
        while let Some(v) = rx.recv().await {
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout, "{v}");
            let _ = stdout.flush();
        }
    });

    let app = Arc::new(App { dir, out: tx, state: Mutex::new(State::default()), search: tokio::sync::Mutex::new(None) });

    {
        let app = app.clone();
        tokio::spawn(async move {
            if let Some(creds) = app.cache().ok().and_then(|c| c.credentials())
                && let Err(e) = app.connect(creds).await
            {
                app.send(json!({ "event": "error", "message": format!("Spotify login failed: {e}") }));
            }
            app.send(app.status());
        });
    }

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        if msg["cmd"] == "quit" {
            break;
        }
        let app = app.clone();
        tokio::spawn(async move {
            let id = msg["id"].clone();
            let reply = match app.handle(&msg).await {
                Ok(result) => json!({ "id": id, "result": result }),
                Err(error) => json!({ "id": id, "error": error }),
            };
            app.send(reply);
        });
    }
    if let Some(p) = app.state.lock().unwrap().player.take() {
        p.stop();
    }
    drop(app);
    writer.abort();
    // a cache copy still running would hold the runtime open
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn likes_without_details_are_still_reported() {
        let uris = ["spotify:track:a".to_string(), "spotify:track:b".to_string()];
        let all = with_missing(&uris, vec![json!({ "uri": "spotify:track:b", "id": "b", "title": "B" })]);
        assert_eq!((all[0]["id"].as_str(), all[1]["title"].as_str()), (Some("a"), Some("B")));
        assert!(page_response(b"").is_err());
    }
}
