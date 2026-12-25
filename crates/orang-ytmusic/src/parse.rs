// follows the parsers of ytmusicapi, the output has to stay the same
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::sync::LazyLock;

pub type Result<T> = std::result::Result<T, String>;

const MTRIR: &str = "musicTwoRowItemRenderer";
const MRLIR: &str = "musicResponsiveListItemRenderer";
const MMRIR: &str = "musicMultiRowListItemRenderer";
const TITLE_TEXT: &str = "/title/runs/0/text";
const TITLE_BROWSE_ID: &str = "/title/runs/0/navigationEndpoint/browseEndpoint/browseId";
const TITLE_PAGE_TYPE: &str = "/title/runs/0/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType";
const THUMBNAILS: &str = "/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails";
const THUMBNAIL_RENDERER: &str = "/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails";
const PLAY_VIDEO_ID: &str = "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId";
const LIBRARY: &str = "/contents/singleColumnBrowseResultsRenderer/tabs";

static DURATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+:)*\d+:\d+$").unwrap());
static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{4}$").unwrap());
static STARTS_WITH_DIGIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d").unwrap());
static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+ ").unwrap());
// a views word in front ("조회수 17억회") or a text direction mark
static VIEWS_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\D*?[\s:\x{ff1a}\x{200e}-\x{200f}\x{202a}-\x{202e}]").unwrap());

pub fn text<'a>(v: &'a Value, path: &str) -> Option<&'a str> {
    v.pointer(path)?.as_str()
}

pub fn arr<'a>(v: &'a Value, path: &str) -> &'a [Value] {
    v.pointer(path).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn missing(path: &str) -> String {
    format!("YouTube Music changed something OrangPlayer can't read yet. Update OrangPlayer ({})", path.rsplit('/').next().unwrap_or(path))
}

fn need_text(v: &Value, path: &str) -> Result<String> {
    text(v, path).map(String::from).ok_or_else(|| missing(path))
}

fn owned(s: Option<&str>) -> Option<String> {
    s.map(String::from)
}

fn filled(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Item {
    pub video_id: Option<String>,
    pub browse_id: Option<String>,
    pub playlist_id: Option<String>,
    pub title: Option<String>,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration: Option<u64>,
    // none without thumbnails, then the art of the album is used
    pub art: Option<String>,
    pub description: Option<String>,
    pub year: Option<String>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Track {
    pub source: &'static str,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: u64,
    pub art: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Entry {
    pub id: Option<String>,
    pub name: Option<String>,
    pub subtitle: String,
    pub picture: String,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(untagged)]
pub enum ShelfItem {
    Track(Track),
    Entry(Entry),
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Shelf {
    pub title: Option<String>,
    pub items: Vec<ShelfItem>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct LibraryPlaylist {
    pub id: String,
    pub name: Option<String>,
    pub count: u64,
    pub picture: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<Track>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Account {
    pub name: String,
    pub image: String,
}

#[derive(Debug)]
pub struct PlaylistPage {
    pub title: Option<String>,
    pub items: Vec<Item>,
    pub token: Option<String>,
    pub collaborative: bool,
}

// rev because max_by_key takes the last of equals
pub fn art(thumbs: &[Value]) -> String {
    let area = |t: &&Value| t["width"].as_u64().unwrap_or(0).saturating_mul(t["height"].as_u64().unwrap_or(0));
    thumbs.iter().rev().max_by_key(area).and_then(|t| t["url"].as_str()).unwrap_or("").to_string()
}

fn thumbs(v: &Value, path: &str) -> Option<String> {
    let t = arr(v, path);
    (!t.is_empty()).then(|| art(t))
}

pub fn parse_duration(s: &str) -> Option<u64> {
    let s = s.trim();
    let parts: Vec<&str> = s.split(':').collect();
    if s.is_empty() || !parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    // anything past hours is ignored, same in ytmusicapi
    parts.iter().rev().zip([1, 60, 3600]).map(|(p, m)| p.parse::<u64>().ok().map(|v| v * m)).sum()
}

enum Run<'a> {
    Album(&'a str),
    Artist(&'a str),
    Duration(&'a str),
    Year(&'a str),
    Views,
}

fn is_views(text: &str) -> bool {
    let mut t = text;
    let mut prefixed = false;
    // not for latin text, "Maroon 5" would look like a count
    if !t.chars().any(|c| c.is_ascii_alphabetic())
        && let Some(m) = VIEWS_PREFIX.find(t)
    {
        t = &t[m.end()..];
        prefixed = true;
    }
    // "2Pac" is an artist, not a count
    STARTS_WITH_DIGIT.is_match(t) && (prefixed || !t.is_ascii() || t.contains(' '))
}

fn song_run(run: &Value) -> Run<'_> {
    let t = run["text"].as_str().unwrap_or("");
    if run.get("navigationEndpoint").is_some() {
        return match text(run, "/navigationEndpoint/browseEndpoint/browseId") {
            Some(id) if id.starts_with("MPRE") || id.contains("release_detail") => Run::Album(t),
            _ => Run::Artist(t),
        };
    }
    if DURATION.is_match(t) {
        Run::Duration(t)
    } else if YEAR.is_match(t) {
        Run::Year(t)
    } else if is_views(t) {
        Run::Views
    } else {
        Run::Artist(t)
    }
}

#[derive(Default)]
struct Runs {
    artists: Vec<String>,
    album: Option<String>,
    duration: Option<u64>,
    year: Option<String>,
}

fn song_runs(mut runs: &[Value], skip_type: bool) -> Runs {
    let dot = |r: &Value| r.as_object().is_some_and(|o| o.len() == 1) && r["text"] == " • ";
    // the type word in "Song • Eminem" is not an artist
    if skip_type
        && runs.len() > 2
        && runs[0].get("navigationEndpoint").is_none()
        && matches!(song_run(&runs[0]), Run::Artist(_))
        && dot(&runs[1])
        && !matches!(song_run(&runs[2]), Run::Album(_))
    {
        runs = &runs[2..];
    }
    let mut out = Runs::default();
    for run in runs.iter().step_by(2) {
        match song_run(run) {
            Run::Album(name) => out.album = Some(name.into()),
            Run::Artist(name) => out.artists.push(name.into()),
            Run::Duration(d) => out.duration = parse_duration(d),
            Run::Year(y) => out.year = Some(y.into()),
            Run::Views => {}
        }
    }
    out
}

fn artist_names(runs: &[Value]) -> Vec<String> {
    runs.iter().step_by(2).filter_map(|r| r["text"].as_str()).map(String::from).collect()
}

fn flex(data: &Value, i: usize) -> Option<&Value> {
    let col = data.pointer(&format!("/flexColumns/{i}/musicResponsiveListItemFlexColumnRenderer"))?;
    col.pointer("/text/runs").is_some().then_some(col)
}

fn flex_text(data: &Value, i: usize) -> Option<&str> {
    text(flex(data, i)?, "/text/runs/0/text")
}

pub fn track(t: &Item, album: Option<&str>, album_art: Option<&str>) -> Track {
    Track {
        source: "ytmusic",
        id: t.video_id.clone().unwrap_or_default(),
        title: t.title.clone().unwrap_or_default(),
        artist: t.artists.join(", "),
        album: t.album.as_deref().or(album).unwrap_or("").into(),
        duration: t.duration.unwrap_or(0),
        art: t.art.as_deref().or(album_art).unwrap_or("").into(),
    }
}

// removed and region locked songs come without an id
pub fn tracks(items: &[Item], album: Option<&str>, album_art: Option<&str>) -> Vec<Track> {
    items.iter().filter(|t| filled(&t.video_id).is_some()).map(|t| track(t, album, album_art)).collect()
}

// artists (UC...) and podcasts (MPSP...) have no page here
pub fn shelf_item(c: &Item) -> Option<ShelfItem> {
    if filled(&c.video_id).is_some() {
        return Some(ShelfItem::Track(track(c, None, None)));
    }
    let id = match filled(&c.browse_id) {
        Some(b) if b.starts_with("MPREb") => b,
        None => filled(&c.playlist_id)?,
        Some(_) => return None,
    };
    let names = c.artists.join(", ");
    let subtitle = [Some(names.as_str()), c.description.as_deref(), c.year.as_deref()].into_iter().flatten().find(|s| !s.is_empty());
    Some(ShelfItem::Entry(Entry { id: Some(id.into()), name: c.title.clone(), subtitle: subtitle.unwrap_or("").into(), picture: c.art.clone().unwrap_or_default() }))
}

// guests get normal answers too, only this number tells them apart
pub fn signed_out(res: &Value) -> bool {
    arr(res, "/responseContext/serviceTrackingParams").iter().flat_map(|s| arr(s, "/params")).any(|p| p["key"] == "logged_in" && p["value"] == "0")
}

pub fn account(res: &Value) -> Result<Account> {
    let h = need_part(res, "activeAccountHeaderRenderer")?;
    Ok(Account { name: owned(text(h, "/accountName/runs/0/text").or(text(h, "/accountName/simpleText"))).unwrap_or_default(), image: owned(text(h, "/accountPhoto/thumbnails/0/url")).unwrap_or_default() })
}

// youtube moves parts around, so search the whole tree
pub fn find<'a>(v: &'a Value, name: &str) -> Option<&'a Value> {
    match v {
        Value::Object(o) => o.get(name).or_else(|| o.values().find_map(|x| find(x, name))),
        Value::Array(a) => a.iter().find_map(|x| find(x, name)),
        _ => None,
    }
}

pub fn need_part<'a>(v: &'a Value, name: &str) -> Result<&'a Value> {
    find(v, name).ok_or_else(|| missing(name))
}

pub fn shelves(rows: &[Value]) -> Vec<Shelf> {
    let mut out = Vec::new();
    for row in rows {
        if let Some(desc) = row.get("musicDescriptionShelfRenderer") {
            out.push(Shelf { title: owned(text(desc, "/header/runs/0/text")), items: Vec::new() });
            continue;
        }
        let Some(results) = row.as_object().and_then(|o| o.values().next()) else { continue };
        let Some(contents) = results.get("contents").and_then(Value::as_array) else { continue };
        // some carousels only have a strapline ("MORE FROM")
        let title = text(results, "/header/musicCarouselShelfBasicHeaderRenderer/title/runs/0/text")
            .filter(|t| !t.is_empty())
            .or(text(results, "/header/musicCarouselShelfBasicHeaderRenderer/strapline/runs/0/text"));
        let items = contents.iter().filter_map(home_item).filter_map(|i| shelf_item(&i)).collect();
        out.push(Shelf { title: owned(title), items });
    }
    out
}

fn home_item(r: &Value) -> Option<Item> {
    if let Some(d) = r.get(MTRIR) {
        return match text(d, TITLE_PAGE_TYPE) {
            None if text(d, "/navigationEndpoint/watchPlaylistEndpoint/playlistId").is_some() => Some(Item {
                title: owned(text(d, TITLE_TEXT)),
                playlist_id: owned(text(d, "/navigationEndpoint/watchPlaylistEndpoint/playlistId")),
                art: thumbs(d, THUMBNAIL_RENDERER),
                ..Item::default()
            }),
            None if text(d, "/navigationEndpoint/watchEndpoint/videoId").is_some() => {
                let runs = song_runs(arr(d, "/subtitle/runs"), true);
                Some(Item {
                    title: owned(text(d, TITLE_TEXT)),
                    video_id: owned(text(d, "/navigationEndpoint/watchEndpoint/videoId")),
                    playlist_id: owned(text(d, "/navigationEndpoint/watchEndpoint/playlistId")),
                    art: thumbs(d, THUMBNAIL_RENDERER),
                    artists: runs.artists,
                    album: runs.album,
                    duration: runs.duration,
                    year: runs.year,
                    ..Item::default()
                })
            }
            Some("MUSIC_PAGE_TYPE_ALBUM" | "MUSIC_PAGE_TYPE_AUDIOBOOK") => Some(two_row_album(d)),
            Some("MUSIC_PAGE_TYPE_PLAYLIST") => Some(two_row_playlist(d)),
            // deleted uploads, artists, channels and podcasts dont open here
            _ => None,
        };
    }
    if let Some(d) = r.get(MRLIR) {
        return Some(song_flat(d));
    }
    // podcast episodes
    r.get(MMRIR).map(|d| Item {
        title: owned(text(d, TITLE_TEXT)),
        video_id: owned(text(d, "/onTap/watchEndpoint/videoId")),
        browse_id: owned(text(d, TITLE_BROWSE_ID)),
        description: owned(text(d, "/description/runs/0/text")),
        art: thumbs(d, THUMBNAILS),
        ..Item::default()
    })
}

fn two_row_album(d: &Value) -> Item {
    let runs = arr(d, "/subtitle/runs");
    let numeric = |s: &&str| !s.is_empty() && s.chars().all(char::is_numeric);
    // "2023" alone, or "Album • 2023"
    let year = text(d, "/subtitle/runs/0/text").filter(|s| !s.is_empty()).and_then(|first| {
        if numeric(&first) { Some(first) } else { text(d, "/subtitle/runs/2/text").filter(numeric) }
    });
    Item {
        title: owned(text(d, TITLE_TEXT)),
        browse_id: owned(text(d, TITLE_BROWSE_ID)),
        artists: runs.iter().filter(|r| r.get("navigationEndpoint").is_some()).filter_map(|r| r["text"].as_str()).map(String::from).collect(),
        art: thumbs(d, THUMBNAIL_RENDERER),
        year: owned(year),
        ..Item::default()
    }
}

fn two_row_playlist(d: &Value) -> Item {
    Item {
        title: owned(text(d, TITLE_TEXT)),
        // browse ids are the playlist id behind VL
        playlist_id: text(d, TITLE_BROWSE_ID).map(|b| b.get(2..).unwrap_or("").into()),
        art: thumbs(d, THUMBNAIL_RENDERER),
        description: d.pointer("/subtitle/runs").and_then(Value::as_array).map(|runs| runs.iter().filter_map(|r| r["text"].as_str()).collect()),
        ..Item::default()
    }
}

fn song_flat(d: &Value) -> Item {
    let runs = song_runs(flex(d, 1).map(|c| arr(c, "/text/runs")).unwrap_or_default(), true);
    let album = flex(d, 2).filter(|c| c.pointer("/text/runs/0/navigationEndpoint").is_some()).and_then(|c| text(c, "/text/runs/0/text"));
    let first = flex(d, 0);
    // podcast titles link to the episode page, the play button has the video
    let video_id = first.and_then(|c| text(c, "/text/runs/0/navigationEndpoint/watchEndpoint/videoId")).filter(|v| !v.is_empty()).or(text(d, PLAY_VIDEO_ID));
    Item {
        title: owned(first.and_then(|c| text(c, "/text/runs/0/text"))),
        video_id: owned(video_id),
        art: thumbs(d, THUMBNAILS),
        artists: runs.artists,
        album: owned(album).or(runs.album),
        duration: runs.duration,
        year: runs.year,
        ..Item::default()
    }
}

pub fn library_grid(res: &Value) -> Option<&Value> {
    match res.pointer(&format!("{LIBRARY}/0/tabRenderer/content/sectionListRenderer/contents")) {
        // an empty library, accounts without premium have no downloads tab
        None => {
            let tab = if arr(res, LIBRARY).len() < 3 { 1 } else { 2 };
            res.pointer(&format!("{LIBRARY}/{tab}/tabRenderer/content/sectionListRenderer/contents/0/gridRenderer"))
        }
        Some(section) => match arr(section, "").iter().find(|s| s.get("itemSectionRenderer").is_some()) {
            Some(s) => s.pointer("/itemSectionRenderer/contents/0/gridRenderer"),
            None => res.pointer(&format!("{LIBRARY}/0/tabRenderer/content/sectionListRenderer/contents/0/gridRenderer")),
        },
    }
}

// LM is already Liked Songs here, SE is the podcast queue
pub fn library_playlists(items: &[Value]) -> Vec<LibraryPlaylist> {
    items
        .iter()
        .filter_map(|r| r.get(MTRIR))
        .filter_map(|d| {
            let p = two_row_playlist(d);
            let count = match arr(d, "/subtitle/runs") {
                [_, _, c] => c["text"].as_str().filter(|t| COUNT.is_match(t)).and_then(|t| t.split(' ').next()),
                _ => None,
            };
            Some(LibraryPlaylist {
                id: p.playlist_id?,
                name: p.title,
                count: count.map_or(0, |c| c.replace(',', "").parse().unwrap_or(0)),
                picture: p.art.unwrap_or_default(),
            })
        })
        .filter(|p| p.id != "LM" && p.id != "SE")
        .collect()
}

pub fn library_albums(items: &[Value]) -> Vec<Entry> {
    items
        .iter()
        .filter_map(|r| r.get(MTRIR))
        .map(|d| {
            let runs = d.pointer("/subtitle/runs").and_then(Value::as_array).map(|r| song_runs(r.get(2..).unwrap_or_default(), false)).unwrap_or_default();
            let names = runs.artists.join(", ");
            let subtitle: Vec<&str> = ["Album", &names, runs.year.as_deref().unwrap_or("")].into_iter().filter(|s| !s.is_empty()).collect();
            Entry {
                id: owned(text(d, TITLE_BROWSE_ID)),
                name: Some(text(d, TITLE_TEXT).unwrap_or("").into()),
                subtitle: subtitle.join(" · "),
                picture: thumbs(d, THUMBNAIL_RENDERER).unwrap_or_default(),
            }
        })
        .collect()
}

pub fn album_page(res: &Value) -> Result<Playlist> {
    let header = need_part(res, "musicResponsiveHeaderRenderer")?;
    let title = need_text(header, TITLE_TEXT)?;
    let artists = artist_names(arr(header, "/straplineTextOne/runs"));
    let shelf = need_part(res, "musicShelfRenderer")?;
    // album songs come without their own art and album
    let items: Vec<Item> = playlist_items(arr(shelf, "/contents"), true, false)
        .into_iter()
        .map(|mut t| {
            t.album = Some(title.clone());
            if t.artists.is_empty() {
                t.artists.clone_from(&artists);
            }
            t
        })
        .collect();
    let tracks = tracks(&items, Some(&title), thumbs(header, THUMBNAILS).as_deref());
    Ok(Playlist { name: title, tracks })
}

pub fn playlist_page(res: &Value, audio: bool) -> Result<PlaylistPage> {
    let (title, collaborative) = match need_part(res, "musicResponsiveHeaderRenderer") {
        // audio playlists (OLA...) can come without a header
        Err(_) if audio => (None, false),
        Err(e) => return Err(e),
        Ok(header) => {
            let title = arr(header, "/title/runs").iter().filter_map(|r| r["text"].as_str()).collect();
            let tag = text(header, "/facepile/avatarStackViewModel/rendererContext/commandContext/onTap/innertubeCommand/showEngagementPanelEndpoint/identifier/tag");
            (Some(title), tag == Some("PAplaylist_collaborate"))
        }
    };
    let contents = arr(need_part(res, "musicPlaylistShelfRenderer")?, "/contents");
    Ok(PlaylistPage { title, items: playlist_items(contents, false, collaborative), token: continuation_token(contents), collaborative })
}

pub fn continuation_token(results: &[Value]) -> Option<String> {
    let last = results.last()?;
    if let Some(t) = text(last, "/continuationItemRenderer/continuationEndpoint/continuationCommand/token").filter(|t| !t.is_empty()) {
        return Some(t.into());
    }
    // or nested next to other commands
    arr(last, "/continuationItemRenderer/continuationEndpoint/commandExecutorCommand/commands")
        .iter()
        .find(|c| text(c, "/continuationCommand/request") == Some("CONTINUATION_REQUEST_TYPE_BROWSE"))
        .and_then(|c| owned(text(c, "/continuationCommand/token")))
}

pub fn playlist_items(results: &[Value], is_album: bool, collaborative: bool) -> Vec<Item> {
    results.iter().filter_map(|r| r.get(MRLIR)).filter_map(|d| playlist_item(d, is_album, collaborative)).collect()
}

fn playlist_item(data: &Value, is_album: bool, collaborative: bool) -> Option<Item> {
    let mut video_id = None;
    // unplayable songs only have their id in the remove menu
    for item in arr(data, "/menu/menuRenderer/items") {
        if let Some(edit) = item.pointer("/menuServiceItemRenderer/serviceEndpoint/playlistEditEndpoint") {
            video_id = owned(text(edit, "/actions/0/removedVideoId"));
        }
    }
    if let Some(id) = text(data, PLAY_VIDEO_ID) {
        video_id = Some(id.into());
    }
    let available = data["musicItemRendererDisplayPolicy"] != "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT";
    // greyed out songs and album songs have no links but fixed columns
    let preset = !available || is_album;
    let (mut title_i, mut artist_i) = (preset.then_some(0), preset.then_some(1));
    // collaborative playlists have the duration between artist and album
    let mut album_i = if collaborative { Some(3) } else { preset.then_some(2) };
    let (mut duration_i, mut unrecognized, mut channels) = (None, None, Vec::new());
    for i in 0..arr(data, "/flexColumns").len() {
        let col = flex(data, i);
        let endpoint = col.and_then(|c| c.pointer("/text/runs/0/navigationEndpoint")).filter(|e| e.as_object().is_some_and(|o| !o.is_empty()));
        let Some(endpoint) = endpoint else {
            if let Some(run) = col.and_then(|c| c.pointer("/text/runs/0")).filter(|r| r.get("text").is_some()) {
                if matches!(song_run(run), Run::Duration(_)) {
                    duration_i = Some(i);
                } else if unrecognized.is_none() {
                    unrecognized = Some(i);
                }
            }
            continue;
        };
        if endpoint.get("watchEndpoint").is_some() {
            title_i = Some(i);
        } else if endpoint.get("browseEndpoint").is_some() {
            match text(endpoint, "/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType") {
                // uploads link their artist as UNKNOWN
                Some("MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_UNKNOWN") => artist_i = Some(i),
                Some("MUSIC_PAGE_TYPE_ALBUM" | "MUSIC_PAGE_TYPE_AUDIOBOOK") => album_i = Some(i),
                Some("MUSIC_PAGE_TYPE_USER_CHANNEL") => channels.push(i),
                Some("MUSIC_PAGE_TYPE_NON_MUSIC_AUDIO_TRACK_PAGE") => title_i = Some(i),
                _ => {}
            }
        }
    }
    // an artist without a link, or the last channel for plain videos
    let artist_i = artist_i.or(unrecognized).or(channels.last().copied());
    let title = title_i.and_then(|i| flex_text(data, i));
    if title == Some("Song deleted") {
        return None;
    }
    let mut duration = duration_i.filter(|&i| i > 0).and_then(|i| flex_text(data, i));
    if let Some(fixed) = data.pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text") {
        duration = text(fixed, "/simpleText").or(text(fixed, "/runs/0/text"));
    }
    Some(Item {
        video_id,
        title: owned(title),
        artists: artist_i.and_then(|i| flex(data, i)).map(|c| artist_names(arr(c, "/text/runs"))).unwrap_or_default(),
        album: owned(album_i.and_then(|i| flex_text(data, i))),
        duration: duration.and_then(parse_duration),
        art: thumbs(data, THUMBNAILS),
        ..Item::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ARTIST: &str = "MUSIC_PAGE_TYPE_ARTIST";
    const ALBUM: &str = "MUSIC_PAGE_TYPE_ALBUM";

    fn dot() -> Value {
        json!({"text": " • "})
    }

    fn plain(t: &str) -> Value {
        json!({"text": t})
    }

    fn link(t: &str, id: &str, page: &str) -> Value {
        json!({"text": t, "navigationEndpoint": {"browseEndpoint": {"browseId": id, "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": page}}}}})
    }

    fn watch(t: &str, video: &str) -> Value {
        json!({"text": t, "navigationEndpoint": {"watchEndpoint": {"videoId": video}}})
    }

    fn col(runs: Vec<Value>) -> Value {
        json!({"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": runs}}})
    }

    fn pics(url: &str) -> Value {
        json!({"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [{"url": format!("{url}-small"), "width": 60, "height": 60}, {"url": url, "width": 544, "height": 544}]}}})
    }

    fn row(video: Option<&str>, cols: Vec<Value>, duration: Option<&str>, thumbnail: Option<Value>) -> Value {
        let mut r = json!({"flexColumns": cols});
        if let Some(v) = video {
            r["overlay"] = json!({"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchEndpoint": {"videoId": v}}}}}});
        }
        if let Some(d) = duration {
            r["fixedColumns"] = json!([{"musicResponsiveListItemFixedColumnRenderer": {"text": {"runs": [{"text": d}]}}}]);
        }
        if let Some(t) = thumbnail {
            r["thumbnail"] = t;
        }
        json!({MRLIR: r})
    }

    fn two_row(title: Value, subtitle: Vec<Value>, extra: Value) -> Value {
        let mut d = json!({"title": {"runs": [title]}, "subtitle": {"runs": subtitle}, "thumbnailRenderer": pics("https://img/tile")});
        for (k, v) in extra.as_object().unwrap() {
            d[k] = v.clone();
        }
        json!({MTRIR: d})
    }

    fn to_json<T: Serialize + ?Sized>(v: &T) -> Value {
        serde_json::to_value(v).unwrap()
    }

    #[test]
    fn durations_like_ytmusicapi() {
        assert_eq!(parse_duration("3:45"), Some(225));
        assert_eq!(parse_duration("1:02:03"), Some(3723));
        assert_eq!(parse_duration(" 4:05 "), Some(245));
        assert_eq!(parse_duration("59"), Some(59));
        assert_eq!(parse_duration("1:00:00:05"), Some(5));
        for bad in ["2,343", "", " ", "1::2", "-1:00", "3:4a"] {
            assert_eq!(parse_duration(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn art_is_the_biggest_thumbnail() {
        assert_eq!(art(&[]), "");
        let t = json!([{"url": "a", "width": 10, "height": 10}, {"url": "b", "width": 20, "height": 20}, {"url": "c", "width": 20, "height": 20}]);
        assert_eq!(art(t.as_array().unwrap()), "b");
        let t = json!([{"url": "first"}, {"url": "second"}]);
        assert_eq!(art(t.as_array().unwrap()), "first");
        assert_eq!(art(json!([{"width": 5, "height": 5}]).as_array().unwrap()), "");
    }

    #[test]
    fn song_runs_like_ytmusicapi() {
        let r = song_runs(&[plain("Song"), dot(), link("Eminem", "UC1", ARTIST), dot(), plain("3:45")], true);
        assert_eq!((r.artists, r.duration), (vec!["Eminem".to_string()], Some(225)));
        let r = song_runs(&[plain("Song"), dot(), plain("2Pac"), dot(), plain("1.2M views")], true);
        assert_eq!(r.artists, vec!["2Pac"]);
        let r = song_runs(&[link("Artist", "UC2", ARTIST), dot(), link("Album", "MPREb_x", ALBUM), dot(), plain("2015")], true);
        assert_eq!((r.artists, r.album, r.year), (vec!["Artist".to_string()], Some("Album".into()), Some("2015".into())));
        let r = song_runs(&[plain("Song"), dot(), plain("X")], false);
        assert_eq!(r.artists, vec!["Song", "X"]);
        let r = song_runs(&[link("A", "UC", ARTIST), plain(" & "), link("B", "UC", ARTIST), dot(), plain("2019")], false);
        assert_eq!((r.artists, r.year), (vec!["A".to_string(), "B".into()], Some("2019".into())));
    }

    #[test]
    fn views_are_not_artists() {
        assert!(is_views("1.2M views"));
        assert!(is_views("조회수 17억회"));
        // ytmusicapi reads this one as a count too
        assert!(is_views("88 Keys"));
        assert!(!is_views("Maroon 5"));
        assert!(!is_views("2Pac"));
    }

    #[test]
    fn account() {
        let res = json!({"actions": [{"openPopupAction": {"popup": {"multiPageMenuRenderer": {"header": {"activeAccountHeaderRenderer": {
            "accountName": {"runs": [{"text": "Tester"}]},
            "channelHandle": {"runs": [{"text": "@tester"}]},
            "accountPhoto": {"thumbnails": [{"url": "https://yt3/photo=s88", "width": 88, "height": 88}]}
        }}}}}}]});
        let a = super::account(&res).unwrap();
        assert_eq!(serde_json::to_string(&a).unwrap(), r#"{"name":"Tester","image":"https://yt3/photo=s88"}"#);
        let err = super::account(&json!({"responseContext": {}})).unwrap_err();
        assert!(err.starts_with("YouTube Music changed something"), "{err}");
        let guest = json!({"responseContext": {"serviceTrackingParams": [{"params": [{"key": "c", "value": "0"}]}, {"params": [{"key": "logged_in", "value": "0"}]}]}});
        assert!(signed_out(&guest));
        assert!(!signed_out(&res));
    }

    fn home_response() -> Value {
        let quick_picks = json!({"musicCarouselShelfRenderer": {
            "header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": "Quick picks"}]}}},
            "contents": [
                row(None, vec![
                    col(vec![watch("Lose Yourself", "vid1")]),
                    col(vec![plain("Song"), dot(), link("Eminem", "UC1", ARTIST)]),
                    col(vec![link("8 Mile", "MPREb_8mile", ALBUM)]),
                ], None, Some(pics("https://img/lose"))),
                two_row(plain("Clip"), vec![plain("Video"), dot(), link("Band", "UC2", ARTIST), dot(), plain("3:21")],
                    json!({"navigationEndpoint": {"watchEndpoint": {"videoId": "vid2"}}})),
                {"musicResponsiveListItemRenderer": {"flexColumns": [col(vec![plain("Episode")]), col(vec![plain("Pod")])],
                  "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchEndpoint": {"videoId": "vid3"}}}}}}}}
            ]
        }});
        let more = json!({"musicCarouselShelfRenderer": {
            "header": {"musicCarouselShelfBasicHeaderRenderer": {"strapline": {"runs": [{"text": "MORE FROM"}]}}},
            "contents": [
                two_row(link("Recovery", "MPREb_rec", ALBUM), vec![plain("Album"), dot(), link("Eminem", "UC1", ARTIST)], json!({})),
                two_row(link("Old One", "MPREb_old", ALBUM), vec![plain("Album"), dot(), plain("2002")], json!({})),
                two_row(link("Eminem", "UC1", ARTIST), vec![plain("1M subscribers")], json!({})),
                two_row(link("Gym", "VLPLgym", "MUSIC_PAGE_TYPE_PLAYLIST"), vec![plain("Playlist"), dot(), plain("Tester")], json!({})),
                two_row(link("Some Pod", "MPSPpod", "MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE"), vec![plain("Host")], json!({})),
                two_row(plain("Mix"), vec![plain("Eminem, 50 Cent")], json!({"navigationEndpoint": {"watchPlaylistEndpoint": {"playlistId": "RDmix"}}})),
                two_row(plain("Gone"), vec![], json!({})),
                {"musicMultiRowListItemRenderer": {"title": {"runs": [{"text": "Ep 1"}]}, "onTap": {"watchEndpoint": {"videoId": "ep1"}},
                  "thumbnail": pics("https://img/ep")}}
            ]
        }});
        let artists = json!({"musicCarouselShelfRenderer": {
            "header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": "Artists"}]}}},
            "contents": [two_row(link("Eminem", "UC1", ARTIST), vec![], json!({}))]
        }});
        json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {
            "contents": [quick_picks, more, artists, {"musicTastebuilderShelfRenderer": {"title": "pick"}}],
            "continuations": [{"nextContinuationData": {"continuation": "HOME2"}}]
        }}}}]}}})
    }

    #[test]
    fn home() {
        let res = home_response();
        let list = need_part(&res, "sectionListRenderer").unwrap();
        let shelves = shelves(arr(list, "/contents"));
        // the caller drops empty shelves
        assert_eq!(shelves.len(), 3);
        assert!(shelves[2].items.is_empty());
        assert_eq!(text(list, "/continuations/0/nextContinuationData/continuation"), Some("HOME2"));
        assert_eq!(
            to_json(&shelves[..2]),
            json!([
                {"title": "Quick picks", "items": [
                    {"source": "ytmusic", "id": "vid1", "title": "Lose Yourself", "artist": "Eminem", "album": "8 Mile", "duration": 0, "art": "https://img/lose"},
                    {"source": "ytmusic", "id": "vid2", "title": "Clip", "artist": "Band", "album": "", "duration": 201, "art": "https://img/tile"},
                    {"source": "ytmusic", "id": "vid3", "title": "Episode", "artist": "Pod", "album": "", "duration": 0, "art": ""}
                ]},
                {"title": "MORE FROM", "items": [
                    {"id": "MPREb_rec", "name": "Recovery", "subtitle": "Eminem", "picture": "https://img/tile"},
                    {"id": "MPREb_old", "name": "Old One", "subtitle": "2002", "picture": "https://img/tile"},
                    {"id": "PLgym", "name": "Gym", "subtitle": "Playlist • Tester", "picture": "https://img/tile"},
                    {"id": "RDmix", "name": "Mix", "subtitle": "", "picture": "https://img/tile"},
                    {"source": "ytmusic", "id": "ep1", "title": "Ep 1", "artist": "", "album": "", "duration": 0, "art": "https://img/ep"}
                ]}
            ])
        );
    }

    #[test]
    fn track_json_keeps_python_key_order() {
        let t = track(&Item { video_id: Some("v".into()), title: Some("T".into()), artists: vec!["A".into(), "B".into()], duration: Some(61), ..Item::default() }, Some("Al"), Some("pic"));
        assert_eq!(serde_json::to_string(&t).unwrap(), r#"{"source":"ytmusic","id":"v","title":"T","artist":"A, B","album":"Al","duration":61,"art":"pic"}"#);
    }

    fn library(grid: Value) -> Value {
        json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [
            {"musicSideAlignedItemRenderer": {}},
            {"itemSectionRenderer": {"contents": [{"gridRenderer": grid}]}}
        ]}}}}]}}})
    }

    #[test]
    fn playlists() {
        let res = library(json!({"items": [
            two_row(plain("New playlist"), vec![], json!({})),
            two_row(link("Liked Music", "VLLM", "MUSIC_PAGE_TYPE_PLAYLIST"), vec![plain("Auto playlist")], json!({})),
            two_row(link("Episodes for Later", "VLSE", "MUSIC_PAGE_TYPE_PLAYLIST"), vec![plain("Auto playlist")], json!({})),
            two_row(link("Gym", "VLPLgym", "MUSIC_PAGE_TYPE_PLAYLIST"), vec![plain("Tester"), dot(), plain("1,234 tracks")], json!({})),
            two_row(link("Chill", "VLPLchill", "MUSIC_PAGE_TYPE_PLAYLIST"), vec![plain("Playlist"), dot(), plain("Tester"), dot(), plain("5 tracks")], json!({}))
        ], "continuations": [{"nextContinuationData": {"continuation": "LIB2"}}]}));
        let grid = library_grid(&res).unwrap();
        assert_eq!(text(grid, "/continuations/0/nextContinuationData/continuation"), Some("LIB2"));
        assert_eq!(
            to_json(&library_playlists(&arr(grid, "/items")[1..])),
            json!([
                {"id": "PLgym", "name": "Gym", "count": 1234, "picture": "https://img/tile"},
                {"id": "PLchill", "name": "Chill", "count": 0, "picture": "https://img/tile"}
            ])
        );
    }

    #[test]
    fn library_grid_without_item_section() {
        let grid = json!({"items": []});
        let tab0 = json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [{"gridRenderer": grid}]}}}}]}}});
        assert_eq!(library_grid(&tab0), Some(&grid));
        // an empty library moves the grid to the library tab
        let tabbed = json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": [{}, {"tabRenderer": {"content": {"sectionListRenderer": {"contents": [{"gridRenderer": grid}]}}}}]}}});
        assert_eq!(library_grid(&tabbed), Some(&grid));
        assert_eq!(library_grid(&json!({})), None);
    }

    #[test]
    fn albums() {
        let res = library(json!({"items": [
            two_row(link("Recovery", "MPREb_rec", ALBUM), vec![plain("Album"), dot(), link("Eminem", "UC1", ARTIST), dot(), plain("2010")], json!({})),
            two_row(link("Single One", "MPREb_one", ALBUM), vec![plain("Single"), dot(), plain("2020")], json!({})),
            two_row(link("Duo", "MPREb_duo", ALBUM), vec![plain("EP"), dot(), link("A", "UC", ARTIST), plain(" & "), link("B", "UC", ARTIST), dot(), plain("2019")], json!({})),
            json!({"musicResponsiveListItemRenderer": {}})
        ]}));
        assert_eq!(
            to_json(&library_albums(arr(library_grid(&res).unwrap(), "/items"))),
            json!([
                {"id": "MPREb_rec", "name": "Recovery", "subtitle": "Album · Eminem · 2010", "picture": "https://img/tile"},
                {"id": "MPREb_one", "name": "Single One", "subtitle": "Album · 2020", "picture": "https://img/tile"},
                {"id": "MPREb_duo", "name": "Duo", "subtitle": "Album · A, B · 2019", "picture": "https://img/tile"}
            ])
        );
    }

    #[test]
    fn album_tracks_inherit_album_and_art() {
        let res = json!({"contents": {"twoColumnBrowseResultsRenderer": {
            "tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [{"musicResponsiveHeaderRenderer": {
                "title": {"runs": [{"text": "Recovery"}]},
                "straplineTextOne": {"runs": [link("Eminem", "UC1", ARTIST)]},
                "thumbnail": pics("https://img/recovery")
            }}]}}}}],
            "secondaryContents": {"sectionListRenderer": {"contents": [{"musicShelfRenderer": {"contents": [
                row(Some("a1"), vec![col(vec![plain("Cold Wind Blows")]), json!({"musicResponsiveListItemFlexColumnRenderer": {"text": {}}}), col(vec![plain("200M plays")])], Some("5:03"), None),
                row(Some("a2"), vec![col(vec![plain("Won't Back Down")]), col(vec![link("Pink", "UC3", ARTIST)]), col(vec![plain("90M plays")])], Some("4:25"), None),
                json!({"musicResponsiveListItemRenderer": {"musicItemRendererDisplayPolicy": "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT", "flexColumns": [col(vec![plain("Locked")])]}})
            ]}}]}}
        }}});
        assert_eq!(
            to_json(&album_page(&res).unwrap()),
            json!({"name": "Recovery", "tracks": [
                {"source": "ytmusic", "id": "a1", "title": "Cold Wind Blows", "artist": "Eminem", "album": "Recovery", "duration": 303, "art": "https://img/recovery"},
                {"source": "ytmusic", "id": "a2", "title": "Won't Back Down", "artist": "Pink", "album": "Recovery", "duration": 265, "art": "https://img/recovery"}
            ]})
        );
    }

    fn playlist_response(header: Value, rows: Vec<Value>) -> Value {
        json!({"contents": {"twoColumnBrowseResultsRenderer": {
            "tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [header]}}}}],
            "secondaryContents": {"sectionListRenderer": {"contents": [{"musicPlaylistShelfRenderer": {"contents": rows}}]}}
        }}})
    }

    fn playlist_rows() -> Vec<Value> {
        vec![
            row(Some("p1"), vec![col(vec![watch("Mockingbird", "p1")]), col(vec![link("Eminem", "UC1", ARTIST)]), col(vec![link("Encore", "MPREb_enc", ALBUM)])], Some("4:11"), Some(pics("https://img/p1"))),
            row(None, vec![col(vec![plain("Song deleted")]), col(vec![plain("")])], None, None),
            // greyed out
            json!({"musicResponsiveListItemRenderer": {
                "musicItemRendererDisplayPolicy": "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT",
                "menu": {"menuRenderer": {"items": [{"menuServiceItemRenderer": {"serviceEndpoint": {"playlistEditEndpoint": {"actions": [{"removedVideoId": "p3"}]}}}}]}},
                "flexColumns": [col(vec![plain("Region Locked")]), col(vec![plain("Someone")]), col(vec![plain("Some Album")])]
            }}),
            // an artist without a link, and the duration in a flex column
            row(Some("p4"), vec![col(vec![watch("Upload", "p4")]), col(vec![plain("Me")]), col(vec![plain("2:00")])], None, None),
            json!({"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": "NEXT"}}}}),
        ]
    }

    #[test]
    fn playlist_and_likes() {
        let header = json!({"musicResponsiveHeaderRenderer": {"title": {"runs": [{"text": "Liked "}, {"text": "Music"}]}}});
        let page = playlist_page(&playlist_response(header, playlist_rows()), false).unwrap();
        assert_eq!(page.title.as_deref(), Some("Liked Music"));
        assert_eq!(page.token.as_deref(), Some("NEXT"));
        assert!(!page.collaborative);
        assert_eq!(
            to_json(&tracks(&page.items, None, None)),
            json!([
                {"source": "ytmusic", "id": "p1", "title": "Mockingbird", "artist": "Eminem", "album": "Encore", "duration": 251, "art": "https://img/p1"},
                {"source": "ytmusic", "id": "p3", "title": "Region Locked", "artist": "Someone", "album": "Some Album", "duration": 0, "art": ""},
                {"source": "ytmusic", "id": "p4", "title": "Upload", "artist": "Me", "album": "", "duration": 120, "art": ""}
            ])
        );
    }

    #[test]
    fn owned_and_collaborative_playlists() {
        let header = json!({"musicEditablePlaylistDetailHeaderRenderer": {"header": {"musicResponsiveHeaderRenderer": {
            "title": {"runs": [{"text": "Road Trip"}]},
            "facepile": {"avatarStackViewModel": {"rendererContext": {"commandContext": {"onTap": {"innertubeCommand": {"showEngagementPanelEndpoint": {"identifier": {"tag": "PAplaylist_collaborate"}}}}}}}}
        }}}});
        let rows = vec![row(Some("c1"), vec![col(vec![watch("Song", "c1")]), col(vec![link("Band", "UC2", ARTIST)]), col(vec![plain("3:00")]), col(vec![plain("Unlinked Album")])], None, None)];
        let page = playlist_page(&playlist_response(header, rows), false).unwrap();
        assert_eq!(page.title.as_deref(), Some("Road Trip"));
        assert!(page.collaborative);
        assert_eq!(page.token, None);
        let t = &tracks(&page.items, None, None)[0];
        assert_eq!((t.album.as_str(), t.duration), ("Unlinked Album", 180));
    }

    #[test]
    fn audio_playlists_without_header() {
        let mut res = playlist_response(json!({}), playlist_rows());
        res["contents"]["twoColumnBrowseResultsRenderer"]["tabs"] = json!([]);
        let page = playlist_page(&res, true).unwrap();
        assert_eq!(page.title, None);
        assert_eq!(page.items[0].album.as_deref(), Some("Encore"));
        let err = playlist_page(&res, false).err().unwrap();
        assert!(err.starts_with("YouTube Music changed something"), "{err}");
    }

    #[test]
    fn continuation_tokens() {
        assert_eq!(continuation_token(&[]), None);
        assert_eq!(continuation_token(&[json!({MRLIR: {}})]), None);
        let nested = json!({"continuationItemRenderer": {"continuationEndpoint": {"commandExecutorCommand": {"commands": [
            {"playlistVotingRefreshPopupCommand": {}},
            {"continuationCommand": {"request": "CONTINUATION_REQUEST_TYPE_BROWSE", "token": "DEEP"}}
        ]}}}});
        assert_eq!(continuation_token(&[nested]).as_deref(), Some("DEEP"));
    }

    #[test]
    fn shelf_items_skip_artists_and_podcasts() {
        let artist = Item { browse_id: Some("UC1".into()), playlist_id: Some("RDx".into()), ..Item::default() };
        assert_eq!(shelf_item(&artist), None);
        let podcast = Item { browse_id: Some("MPSPx".into()), ..Item::default() };
        assert_eq!(shelf_item(&podcast), None);
        let untitled = Item { playlist_id: Some("PLx".into()), ..Item::default() };
        assert_eq!(serde_json::to_string(&shelf_item(&untitled)).unwrap(), r#"{"id":"PLx","name":null,"subtitle":"","picture":""}"#);
    }

    #[test]
    fn reads_saved_pages() {
        let page = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        let list = playlist_page(&page(include_str!("../tests/playlist.json")), false).unwrap();
        assert!(!list.title.unwrap().is_empty());
        assert_eq!(tracks(&list.items, None, None).len(), 3);
        assert!(list.items.iter().all(|t| t.video_id.is_some() && t.title.is_some() && !t.artists.is_empty()));

        let album = page(include_str!("../tests/album.json"));
        assert_eq!(album_page(&album).unwrap().tracks.len(), 3);
        // the same parts one level deeper still work
        assert_eq!(album_page(&serde_json::json!({"contents": {"newRenderer": [album]}})).unwrap().tracks.len(), 3);

        let home = page(include_str!("../tests/home.json"));
        let home = shelves(arr(find(&home, "sectionListRenderer").unwrap(), "/contents"));
        assert!(!home.is_empty() && home.iter().all(|s| !s.items.is_empty()));
    }

    #[test]
    fn unknown_parts_are_an_error_or_skipped() {
        let junk = serde_json::json!({"contents": {"newRenderer": {"a": [1, null, "x"]}}});
        assert!(playlist_page(&junk, false).unwrap_err().contains("Update OrangPlayer"));
        assert!(album_page(&junk).is_err() && super::account(&junk).is_err() && library_grid(&junk).is_none());
        let rows = [serde_json::json!({"newRenderer": {"contents": [{"x": 1}]}}), Value::Null, serde_json::json!(5)];
        assert!(shelves(&rows).iter().all(|s| s.items.is_empty()));
        assert!(library_playlists(&rows).is_empty() && library_albums(&rows).is_empty() && playlist_items(&rows, false, false).is_empty());
    }
}
