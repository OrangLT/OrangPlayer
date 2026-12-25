// json goes to stdout, errors are one line on stderr with exit 1
mod cookies;
mod keyring;
mod parse;

use cookies::Problem;
use parse::{Item, Result, arr, text};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ORIGIN: &str = "https://music.youtube.com";
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";
const USAGE: &str = "usage: orang-ytmusic login | paste | account | home | playlists | albums | playlist ID | likes | rate ID like|none";
const COMMANDS: [&str; 9] = ["login", "paste", "account", "home", "playlists", "albums", "playlist", "likes", "rate"];
const ENDED: &str = "Your YouTube Music login has ended. Connect again";

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args).await {
        Ok(out) => println!("{out}"),
        Err(e) => {
            eprintln!("{}", one_line(&e));
            std::process::exit(1);
        }
    }
}

fn one_line(e: &str) -> String {
    e.trim().lines().next().unwrap_or("error").chars().take(200).collect()
}

fn out<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|e| e.to_string())
}

async fn run(args: &[&str]) -> Result<String> {
    if !matches!(args, ["login" | "paste" | "account" | "home" | "playlists" | "albums" | "likes"] | ["playlist", _] | ["rate", _, _]) {
        return Err(match args.first() {
            Some(cmd) if !COMMANDS.contains(cmd) => format!("unknown command {cmd}"),
            _ => USAGE.into(),
        });
    }
    let server = server();
    let file = login_file();
    match args {
        ["login"] => return out(&login(&server, &file).await?),
        ["paste"] => {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).map_err(|_| "That isn't a login copied from YouTube Music")?;
            return out(&paste(&server, &file, &text).await?);
        }
        _ => {}
    }
    // the login file is missing, so look for a login first
    let Some(saved) = Saved::read(&file) else { login(&server, &file).await?; return Box::pin(run(args)).await };
    if args == ["account"] {
        let yt = Api::open(&server, saved.cookie().await?, saved).await?;
        let account = yt.account().await?;
        yt.resave(&file);
        return out(&account);
    }
    let yt = Api::new(&server, saved.cookie().await?, saved.clone())?;
    let res = match command(&yt, args).await {
        // the account order in the browser may have changed since
        Err(e) if e == ENDED => {
            let yt = Api::open(&server, saved.cookie().await?, saved).await?;
            let res = command(&yt, args).await;
            yt.resave(&file);
            res
        }
        res => {
            if yt.saved.cookie.is_some() {
                yt.resave(&file);
            }
            res
        }
    };
    res
}

// only a fake server on this computer can stand in for youtube
fn server() -> String {
    std::env::var("ORANG_YTMUSIC_SERVER").ok().filter(|s| s.starts_with("http://127.0.0.1:")).unwrap_or_else(|| ORIGIN.into())
}

fn login_file() -> PathBuf {
    std::env::var_os("ORANG_YTMUSIC_LOGIN").filter(|p| !p.is_empty()).map_or_else(|| dirs::data_local_dir().unwrap_or_default().join("orangplayer/ytmusic-login.json"), PathBuf::from)
}

// an old login in one browser must not hide a good one in the next
async fn login(server: &str, file: &Path) -> Result<parse::Account> {
    let mut worst: Option<(Problem, String)> = None;
    let mut note = |problem: Problem, browser: &str| {
        if worst.as_ref().is_none_or(|(p, _)| problem > *p) {
            worst = Some((problem, browser.to_string()));
        }
    };
    for store in cookies::stores() {
        let logins = match cookies::logins(&store, true).await {
            Ok(l) => l,
            Err(p) => {
                note(p, &store.browser);
                continue;
            }
        };
        for l in logins {
            let saved = Saved { browser: store.browser.clone(), db: Some(store.db.clone()), container: l.container, ..Saved::default() };
            let account = match Api::open(server, l.cookie, saved).await {
                Ok(yt) => yt.account().await.map(|a| (yt, a)),
                Err(e) => Err(e),
            };
            match account {
                Ok((yt, account)) => {
                    yt.save(file);
                    return Ok(account);
                }
                Err(e) if e == ENDED => note(Problem::Ended, &store.browser),
                Err(e) => return Err(e),
            }
        }
    }
    Err(match worst {
        None => "No browser found on this computer. Paste your login instead".into(),
        Some((Problem::SignedOut, _)) => "No browser here is signed in to YouTube Music. Sign in at music.youtube.com, wait a minute and try again".into(),
        Some((p, browser)) => p.text(&browser),
    })
}

async fn paste(server: &str, file: &Path, copied: &str) -> Result<parse::Account> {
    let cookie = cookies::pasted(copied).ok_or("No login in that text. Copy a request from music.youtube.com as cURL while signed in")?;
    // a page script or some extensions only see part of the cookies
    if !["SID", "__Secure-1PSID", "__Secure-3PSID"].iter().any(|n| cookies::value(&cookie, n).is_some()) {
        return Err("That copy has only part of the login. Use Copy as cURL".into());
    }
    let saved = Saved { cookie: Some(cookie.clone()), ..Saved::default() };
    let ended = |e| if e == ENDED { "YouTube Music says this login has ended. Sign in again and copy a new one".to_string() } else { e };
    let yt = Api::open(server, cookie, saved).await.map_err(ended)?;
    let account = yt.account().await.map_err(ended)?;
    yt.save(file);
    Ok(account)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    browser: String,
    db: Option<PathBuf>,
    container: String,
    // only for a pasted login, a browser one is read fresh each time
    cookie: Option<String>,
    index: u32,
    brand: Option<String>,
    user: Option<String>,
    version: Option<String>,
}

impl Saved {
    fn read(file: &Path) -> Option<Self> {
        serde_json::from_slice::<Self>(&std::fs::read(file).ok()?).ok().filter(|s| s.db.is_some() || s.cookie.is_some())
    }

    async fn cookie(&self) -> Result<String> {
        if let Some(c) = &self.cookie {
            return Ok(c.clone());
        }
        let store = cookies::Store { db: self.db.clone().unwrap_or_default(), browser: self.browser.clone() };
        let logins = cookies::logins(&store, false).await.map_err(|p| p.text(&self.browser))?;
        logins.into_iter().find(|l| l.container == self.container).map(|l| l.cookie).ok_or_else(|| Problem::Ended.text(&self.browser))
    }
}

async fn command(yt: &Api, args: &[&str]) -> Result<String> {
    match args {
        ["playlists"] => {
            let body = json!({"browseId": "FEmusic_liked_playlists"});
            let res = yt.browse(body.clone()).await?;
            let Some(grid) = parse::library_grid(&res) else { return Ok("[]".into()) };
            // the first tile is the new playlist button
            let mut lists = parse::library_playlists(arr(grid, "/items").get(1..).unwrap_or_default());
            lists.extend(yt.continued(&body, grid, "gridContinuation", None, parse::library_playlists).await?);
            out(&lists)
        }
        ["home"] => {
            let body = json!({"browseId": "FEmusic_home"});
            let res = yt.browse(body.clone()).await?;
            let list = parse::need_part(&res, "sectionListRenderer")?;
            let mut shelves = parse::shelves(arr(list, "/contents"));
            let rest = 12usize.saturating_sub(shelves.len());
            shelves.extend(yt.continued(&body, list, "sectionListContinuation", Some(rest), parse::shelves).await?);
            shelves.retain(|s| !s.items.is_empty());
            out(&shelves)
        }
        ["albums"] => {
            let body = json!({"browseId": "FEmusic_liked_albums"});
            let res = yt.browse(body.clone()).await?;
            let Some(grid) = parse::library_grid(&res) else { return Ok("[]".into()) };
            let mut albums = parse::library_albums(arr(grid, "/items"));
            albums.extend(yt.continued(&body, grid, "gridContinuation", None, parse::library_albums).await?);
            out(&albums)
        }
        ["playlist", id] if id.starts_with("MPREb") => out(&parse::album_page(&yt.browse(json!({"browseId": id})).await?)?),
        // mixes can have 1000s of songs, about 200 is plenty
        ["playlist", id] => out(&yt.playlist(id, id.starts_with("RD").then_some(200)).await?),
        ["likes"] => out(&yt.playlist("LM", None).await?.tracks),
        ["rate", id, rating] => {
            let endpoint = if *rating == "like" { "like/like" } else { "like/removelike" };
            yt.send(endpoint, json!({"target": {"videoId": id}}), "").await?;
            Ok("{}".into())
        }
        _ => Err(USAGE.into()),
    }
}

struct Api {
    http: reqwest::Client,
    server: String,
    cookie: Mutex<String>,
    saved: Saved,
}

impl Api {
    fn new(server: &str, cookie: String, saved: Saved) -> Result<Self> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().map_err(err)?;
        // the EU gets a consent page without this cookie
        let cookie = if cookies::value(&cookie, "SOCS").is_some() { cookie } else { format!("SOCS=CAI; {cookie}") };
        Ok(Self { http, server: server.into(), cookie: Mutex::new(cookie), saved })
    }

    // only the start page tells which account and channel are picked
    async fn open(server: &str, cookie: String, saved: Saved) -> Result<Self> {
        let mut yt = Self::new(server, cookie, saved)?;
        let req = yt.http.get(format!("{server}/")).header("user-agent", USER_AGENT).header("accept-language", "en").header("cookie", yt.cookie());
        let res = yt.checked(req.send().await.map_err(err)?)?;
        let page = res.text().await.map_err(err)?;
        if setting(&page, "LOGGED_IN").as_deref() == Some("false") {
            return Err(ENDED.into());
        }
        let ids = setting(&page, "DATASYNC_ID").unwrap_or_default();
        // "channel||account" for a brand channel, "account||" otherwise
        let (channel, user) = match ids.split_once("||") {
            Some((channel, user)) if !user.is_empty() => (Some(channel.to_string()), Some(user.to_string())),
            Some((user, _)) if !user.is_empty() => (None, Some(user.to_string())),
            _ => (None, None),
        };
        yt.saved.index = setting(&page, "SESSION_INDEX").and_then(|i| i.parse().ok()).unwrap_or(0);
        yt.saved.brand = setting(&page, "DELEGATED_SESSION_ID").or(channel);
        yt.saved.user = setting(&page, "USER_SESSION_ID").or(user);
        yt.saved.version = setting(&page, "INNERTUBE_CLIENT_VERSION");
        Ok(yt)
    }

    async fn account(&self) -> Result<parse::Account> {
        parse::account(&self.send("account/account_menu", json!({}), "").await?)
    }

    fn cookie(&self) -> String {
        self.cookie.lock().unwrap().clone()
    }

    fn save(&self, file: &Path) {
        let mut saved = self.saved.clone();
        if saved.cookie.is_some() {
            saved.cookie = Some(self.cookie());
        }
        if Saved::read(file).as_ref() != Some(&saved) {
            let _ = write_private(file, &serde_json::to_vec(&saved).unwrap_or_default());
        }
    }

    // no file means the user disconnected meanwhile, keep it that way
    fn resave(&self, file: &Path) {
        if file.exists() {
            self.save(file);
        }
    }

    // also saves renewed cookies, a pasted login has no browser for that
    fn checked(&self, res: reqwest::Response) -> Result<reqwest::Response> {
        let status = res.status().as_u16();
        if status == 401 || status == 403 {
            return Err(ENDED.into());
        }
        if status >= 400 {
            return Err(format!("YouTube Music has a problem right now (error {status}). Try again later"));
        }
        let mut cookie = self.cookie.lock().unwrap();
        for set in res.headers().get_all("set-cookie") {
            let Some((name, value)) = set.to_str().ok().and_then(|s| s.split(';').next()?.split_once('=')) else { continue };
            // dont lose the login over it, signed_out catches a dead one
            if !value.is_empty() {
                *cookie = cookies::with(&cookie, name.trim(), value.trim());
            }
        }
        drop(cookie);
        Ok(res)
    }

    async fn send(&self, endpoint: &str, mut body: Value, params: &str) -> Result<Value> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        body["context"] = context(now, self.saved.version.as_deref());
        let cookie = self.cookie();
        let mut req = self
            .http
            .post(format!("{}/youtubei/v1/{endpoint}?alt=json{params}", self.server))
            .header("user-agent", USER_AGENT)
            .header("accept", "*/*")
            .header("origin", ORIGIN)
            .header("x-origin", ORIGIN)
            .header("referer", format!("{ORIGIN}/"))
            .header("x-goog-authuser", self.saved.index)
            .header("authorization", authorization(&cookie, now, self.saved.user.as_deref()).ok_or(ENDED)?)
            .header("cookie", cookie);
        if let Some(brand) = &self.saved.brand {
            req = req.header("x-goog-pageid", brand);
        }
        let res = self.checked(req.json(&body).send().await.map_err(err)?)?;
        let res: Value = res.json().await.map_err(err)?;
        // a dead login gets a page for guests, not an error
        if parse::signed_out(&res) {
            return Err(ENDED.into());
        }
        Ok(res)
    }

    async fn browse(&self, body: Value) -> Result<Value> {
        self.send("browse", body, "").await
    }

    // these pages still use the older ctoken parameters
    async fn continued<T>(&self, body: &Value, first: &Value, kind: &str, limit: Option<usize>, parse: fn(&[Value]) -> Vec<T>) -> Result<Vec<T>> {
        let mut items = Vec::new();
        let mut token = text(first, "/continuations/0/nextContinuationData/continuation").map(String::from);
        while let Some(t) = token {
            if limit.is_some_and(|l| items.len() >= l) {
                break;
            }
            let res = self.send("browse", body.clone(), &format!("&ctoken={t}&continuation={t}")).await?;
            let Some(results) = res.pointer(&format!("/continuationContents/{kind}")) else { break };
            let parsed = parse(results.get("contents").or(results.get("items")).and_then(Value::as_array).map_or(&[], Vec::as_slice));
            if parsed.is_empty() {
                break;
            }
            items.extend(parsed);
            token = text(results, "/continuations/0/nextContinuationData/continuation").map(String::from);
        }
        Ok(items)
    }

    async fn playlist(&self, id: &str, limit: Option<usize>) -> Result<parse::Playlist> {
        let browse_id = if id.starts_with("VL") { id.to_string() } else { format!("VL{id}") };
        let res = self.browse(json!({"browseId": browse_id})).await?;
        let page = parse::playlist_page(&res, id.starts_with("OLA") || id.starts_with("VLOLA"))?;
        let mut items = page.items;
        let mut token = page.token;
        let mut more = 0;
        while let Some(t) = token {
            if limit.is_some_and(|l| more >= l) {
                break;
            }
            let res = self.browse(json!({"continuation": t})).await?;
            let next = arr(&res, "/onResponseReceivedActions/0/appendContinuationItemsAction/continuationItems");
            let parsed = parse::playlist_items(next, false, page.collaborative);
            if parsed.is_empty() {
                break;
            }
            more += parsed.len();
            items.extend(parsed);
            token = parse::continuation_token(next);
        }
        // audio playlists (OLA...) without a header are named after their album
        let name = page.title.or_else(|| items.first().and_then(|t: &Item| t.album.clone())).unwrap_or_default();
        Ok(parse::Playlist { name, tracks: parse::tracks(&items, None, None) })
    }
}

fn err(e: reqwest::Error) -> String {
    if e.is_decode() || e.is_body() { "YouTube Music sent an answer that can't be read. Try again later" } else { "Can't reach YouTube Music. Check your connection" }.into()
}

fn setting(page: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(r#""{name}"\s*:\s*(?:"([^"]*)"|(\w+))"#)).ok()?;
    let c = re.captures(page)?;
    let v = c.get(1).or(c.get(2))?.as_str();
    (!v.is_empty() && v != "null").then(|| v.to_string())
}

fn write_private(file: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    std::io::Write::write_all(&mut open.open(&tmp)?, data)?;
    std::fs::rename(&tmp, file)
}

// brand channels need the account in the signature
fn authorization(cookie: &str, ts: u64, user: Option<&str>) -> Option<String> {
    let third = cookies::value(cookie, "__Secure-3PAPISID");
    let schemes = [("SAPISIDHASH", cookies::value(cookie, "SAPISID").or(third)), ("SAPISID1PHASH", cookies::value(cookie, "__Secure-1PAPISID")), ("SAPISID3PHASH", third)];
    let (before, after) = user.map_or_else(Default::default, |u| (format!("{u} "), "_u"));
    let signed: Vec<String> = schemes
        .iter()
        .filter_map(|(scheme, sid)| Some(format!("{scheme} {ts}_{}{after}", hex::encode(Sha1::digest(format!("{before}{ts} {} {ORIGIN}", (*sid)?))))))
        .collect();
    (!signed.is_empty()).then(|| signed.join(" "))
}

fn context(ts: u64, version: Option<&str>) -> Value {
    let (y, m, d) = civil(ts / 86400);
    let version = version.map_or_else(|| format!("1.{y:04}{m:02}{d:02}.01.00"), String::from);
    json!({"client": {"clientName": "WEB_REMIX", "clientVersion": version, "hl": "en"}, "user": {}})
}

// days since 1970 to a date, civil_from_days by Howard Hinnant
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + u64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_like_the_web_player() {
        // digests made with python hashlib
        assert_eq!(
            authorization("__Secure-3PAPISID=AbC-dEf/123", 1_700_000_000, None).unwrap(),
            "SAPISIDHASH 1700000000_934cbb20cd5902f89a2a1eb8c553825dd8bd85e9 SAPISID3PHASH 1700000000_934cbb20cd5902f89a2a1eb8c553825dd8bd85e9"
        );
        assert_eq!(
            authorization("SAPISID=abc; __Secure-1PAPISID=one; __Secure-3PAPISID=three", 1_700_000_000, Some("100000000000000000001")).unwrap(),
            "SAPISIDHASH 1700000000_f0bd48bef376b84351fca7f94655ff60bed5cd04_u SAPISID1PHASH 1700000000_c2a67dc6e6fb9173caa977f080ffbc131da2d4dc_u SAPISID3PHASH 1700000000_25ea2be4f2475e0d972330fc15f33fd4e7a88680_u"
        );
        assert_eq!(authorization("SID=x", 1, None), None);
    }

    #[test]
    fn reads_page_settings() {
        let page = r#"ytcfg.set({"LOGGED_IN":true,"SESSION_INDEX":"1","DATASYNC_ID":"123||456","DELEGATED_SESSION_ID":null})"#;
        assert_eq!(setting(page, "LOGGED_IN").as_deref(), Some("true"));
        assert_eq!(setting(page, "SESSION_INDEX").as_deref(), Some("1"));
        assert_eq!(setting(page, "DATASYNC_ID").as_deref(), Some("123||456"));
        assert_eq!(setting(page, "DELEGATED_SESSION_ID"), None);
        assert_eq!(setting(page, "USER_SESSION_ID"), None);
    }

    #[test]
    fn client_version_is_todays_date() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(20_797), (2026, 12, 10));
        let c = context(20_797 * 86400 + 3600, None);
        assert_eq!(c["client"]["clientName"], "WEB_REMIX");
        assert_eq!(c["client"]["clientVersion"], "1.20261210.01.00");
        assert_eq!(c["client"]["hl"], "en");
    }

    #[test]
    fn errors_are_one_short_line() {
        assert_eq!(one_line("  first\nsecond"), "first");
        assert_eq!(one_line(&"x".repeat(500)).len(), 200);
        assert_eq!(one_line(""), "error");
    }

    #[tokio::test]
    async fn bad_arguments_fail_before_touching_the_browser() {
        assert_eq!(run(&[]).await.unwrap_err(), USAGE);
        assert_eq!(run(&["playlist"]).await.unwrap_err(), USAGE);
        assert_eq!(run(&["rate", "abc"]).await.unwrap_err(), USAGE);
        assert_eq!(run(&["dance"]).await.unwrap_err(), "unknown command dance");
    }
}
