use regex::Regex;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq)]
pub struct Cookie {
    pub host: String,
    pub path: String,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Store {
    pub db: PathBuf,
    pub browser: String,
}

// from least to most useful to show
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    SignedOut,
    Unreadable,
    Ended,
    Protected,
    NoKey,
    #[cfg_attr(windows, allow(dead_code))]
    Locked,
}

impl Problem {
    pub fn text(self, browser: &str) -> String {
        match self {
            Self::SignedOut => format!("No YouTube Music login found in {browser}. Sign in at music.youtube.com there, or paste your login"),
            Self::Unreadable => format!("The cookies of {browser} can't be read. Paste your login instead"),
            Self::Ended => format!("Your YouTube Music login in {browser} has ended. Sign in at music.youtube.com there again"),
            Self::Protected => format!("{browser} doesn't let other apps read its login. Sign in with Firefox, or paste your login"),
            Self::NoKey => format!("The key for the {browser} login isn't in your wallet. Paste your login instead"),
            Self::Locked => format!("Your wallet is locked, so the {browser} login can't be read. Unlock KWallet or GNOME Keyring and try again"),
        }
    }
}

// also inside flatpak and snap apps
fn roots() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else { return Vec::new() };
    let mut roots = vec![home.clone(), dirs::config_dir().unwrap_or_else(|| home.join(".config"))];
    roots.extend(dirs::data_local_dir().filter(|_| cfg!(windows)));
    for app in folders(&home.join(".var/app")) {
        roots.extend([app.join("config"), app.join(".config"), app]);
    }
    for app in folders(&home.join("snap")) {
        roots.extend(["common", "current", "current/.config", "common/.config"].map(|d| app.join(d)));
    }
    roots
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

// found by their files, so unknown browsers work too, newest first
pub fn stores() -> Vec<Store> {
    find(&roots())
}

fn find(roots: &[PathBuf]) -> Vec<Store> {
    let mut found: Vec<(SystemTime, Store)> = Vec::new();
    for root in roots {
        let mut dirs = folders(root);
        for _ in 0..3 {
            let mut deeper = Vec::new();
            for dir in &dirs {
                let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let firefox = dir.join("profiles.ini").is_file();
                if firefox || dir.join("Local State").is_file() {
                    let mut profiles = folders(dir);
                    profiles.extend(folders(&dir.join("Profiles")));
                    for p in profiles {
                        let files: &[&str] = if firefox { &["cookies.sqlite"] } else { &["Network/Cookies", "Cookies"] };
                        for db in files.iter().map(|f| p.join(f)) {
                            // a running browser writes only to the -wal file
                            let used = [db.clone(), with_suffix(&db, "-wal")].iter().filter_map(|f| f.metadata().ok()?.modified().ok()).max();
                            if db.is_file() && !found.iter().any(|(_, s)| s.db == db) {
                                found.push((used.unwrap_or(SystemTime::UNIX_EPOCH), Store { browser: label(&db), db }));
                            }
                        }
                    }
                } else if !matches!(name.as_str(), ".cache" | ".local" | ".var" | ".config") && (name.starts_with('.') || !root.join(".config").is_dir()) {
                    deeper.extend(folders(dir));
                }
            }
            dirs = deeper;
        }
    }
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found.into_iter().map(|(_, s)| s).collect()
}

fn label(db: &Path) -> String {
    let path = db.to_string_lossy().to_lowercase();
    let known = [
        ("librewolf", "LibreWolf"),
        ("waterfox", "Waterfox"),
        ("floorp", "Floorp"),
        ("zen", "Zen"),
        ("cachy", "Cachy Browser"),
        ("firefox", "Firefox"),
        ("brave", "Brave"),
        ("vivaldi", "Vivaldi"),
        ("edge", "Edge"),
        ("opera", "Opera"),
        ("chromium", "Chromium"),
        ("chrome", "Chrome"),
    ];
    known.iter().find(|(k, _)| path.contains(k)).map_or("your browser", |(_, n)| n).to_string()
}

pub async fn logins(store: &Store, ask: bool) -> Result<Vec<Login>, Problem> {
    let jars = if store.db.file_name().is_some_and(|f| f == "cookies.sqlite") {
        firefox_cookies(&store.db).ok_or(Problem::Unreadable)?
    } else {
        vec![chromium_cookies(&store.db, ask).await?]
    };
    let logins: Vec<Login> = jars.into_iter().filter_map(|(container, jar)| Some(Login { container, cookie: header(jar)? })).collect();
    if logins.is_empty() { Err(Problem::SignedOut) } else { Ok(logins) }
}

#[derive(Debug, PartialEq)]
pub struct Login {
    pub container: String,
    pub cookie: String,
}

pub fn value<'a>(cookie: &'a str, name: &str) -> Option<&'a str> {
    cookie.split(';').filter_map(|c| c.trim().split_once('=')).find(|(k, v)| *k == name && !v.is_empty()).map(|(_, v)| v)
}

pub fn with(cookie: &str, name: &str, value: &str) -> String {
    let mut jar: Vec<(&str, &str)> = cookie.split(';').filter_map(|c| c.trim().split_once('=')).collect();
    match jar.iter_mut().find(|(k, _)| *k == name) {
        Some(slot) => slot.1 = value,
        None => jar.push((name, value)),
    }
    jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")
}

// a curl command, request headers, a cookies.txt or bare cookies
pub fn pasted(text: &str) -> Option<String> {
    static HEADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?im)(?:^\s*|['"])cookie:?\s+([^'"\r\n]+)"#).unwrap());
    static CURL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:^|\s)(?:-b|--cookie)\s+\$?['"]([^'"\r\n]+)"#).unwrap());
    // windows cmd puts a ^ in front of special characters
    let text = if text.contains("^\"") { text.replace("^\"", "\"").replace('^', "") } else { text.to_string() };
    let jar = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.trim_end().split('\t').collect();
            let [host, _, path, _, _, name, value] = f[..] else { return None };
            let host = host.trim_start_matches("#HttpOnly_");
            matches!(host, ".youtube.com" | "music.youtube.com").then(|| Cookie { host: host.into(), path: path.into(), name: name.into(), value: value.into() })
        })
        .collect();
    if let Some(cookie) = header(jar) {
        return Some(cookie);
    }
    let found = CURL.captures(&text).or_else(|| HEADER.captures(&text)).map_or(text.trim(), |c| c.get(1).unwrap().as_str().trim());
    // it goes into a request header, so nothing but plain characters
    let clean = found.bytes().all(|b| (0x20..0x7f).contains(&b));
    (clean && (value(found, "SAPISID").is_some() || value(found, "__Secure-3PAPISID").is_some())).then(|| found.to_string())
}

// same order as the jar in yt-dlp, the last duplicate wins
pub fn header(cookies: Vec<Cookie>) -> Option<String> {
    let first = |c: &Cookie, by_path: bool| cookies.iter().position(|o| o.host == c.host && (!by_path || o.path == c.path));
    let mut grouped: Vec<&Cookie> = cookies.iter().collect();
    grouped.sort_by_key(|c| (first(c, false), first(c, true)));
    let mut jar: Vec<(&str, &str)> = Vec::new();
    // one odd value would make the whole request header invalid
    for c in grouped.into_iter().filter(|c| c.value.bytes().all(|b| (0x20..0x7f).contains(&b) && b != b';')) {
        match jar.iter_mut().find(|(name, _)| *name == c.name) {
            Some(slot) => slot.1 = &c.value,
            None => jar.push((&c.name, &c.value)),
        }
    }
    jar.iter().find(|(name, v)| matches!(*name, "SAPISID" | "__Secure-3PAPISID") && !v.is_empty())?;
    Some(jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
}

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    s.into()
}

// a running browser keeps its database locked, so read a copy
fn with_copy<T>(db: &Path, read: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Option<T> {
    static RUN: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("orang-ytmusic-{}-{}", std::process::id(), RUN.fetch_add(1, Ordering::Relaxed)));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    // the copy holds login cookies, only for this user
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir).ok()?;
    let _cleanup = Cleanup(dir.clone());
    let copy = dir.join("cookies");
    std::fs::copy(db, &copy).ok()?;
    // the newest cookies are only here while the browser runs
    let wal = with_suffix(db, "-wal");
    if wal.exists() {
        std::fs::copy(&wal, with_suffix(&copy, "-wal")).ok()?;
    }
    read(&Connection::open(&copy).ok()?).ok()
}

// one jar per container, two mixed accounts sign in to neither
pub fn firefox_cookies(db: &Path) -> Option<Vec<(String, Vec<Cookie>)>> {
    with_copy(db, |c| {
        let mut rows = c.prepare("SELECT host, path, name, value, originAttributes FROM moz_cookies WHERE host IN ('.youtube.com', 'music.youtube.com') ORDER BY rowid")?;
        let mut jars: Vec<(String, Vec<Cookie>)> = Vec::new();
        for row in rows.query_map([], |r| {
            let cookie = Cookie { host: r.get(0)?, path: r.get(1)?, name: r.get(2)?, value: r.get::<_, Option<String>>(3)?.unwrap_or_default() };
            Ok((r.get::<_, Option<String>>(4)?.unwrap_or_default(), cookie))
        })? {
            let (container, cookie) = row?;
            match jars.iter_mut().find(|(c, _)| *c == container) {
                Some((_, jar)) => jar.push(cookie),
                None => jars.push((container, vec![cookie])),
            }
        }
        jars.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(jars)
    })
}

pub async fn chromium_cookies(db: &Path, ask: bool) -> Result<(String, Vec<Cookie>), Problem> {
    let (version, rows) = with_copy(db, |c| {
        let version: i64 = c.query_row("SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'version'", [], |r| r.get(0)).unwrap_or(0);
        let sql = |own: &str| format!("SELECT host_key, path, name, value, encrypted_value FROM cookies WHERE host_key IN ('.youtube.com', 'music.youtube.com'){own} ORDER BY rowid");
        // cookies of youtube players inside other sites belong to those sites
        let mut rows = c.prepare(&sql(" AND top_frame_site_key = ''")).or_else(|_| c.prepare(&sql("")))?;
        let rows = rows
            .query_map([], |r| {
                let cookie = Cookie { host: r.get(0)?, path: r.get(1)?, name: r.get(2)?, value: r.get::<_, Option<String>>(3)?.unwrap_or_default() };
                Ok((cookie, r.get::<_, Option<Vec<u8>>>(4)?.unwrap_or_default()))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((version, rows))
    })
    .ok_or(Problem::Unreadable)?;
    // chromium uses an empty password when there was no keyring
    let v10 = [key(b"peanuts"), key(b"")];
    // dont bother the user with the wallet when there is no login
    let login = |name: &str| matches!(name, "SAPISID" | "__Secure-3PAPISID");
    let mut v11 = vec![key(b"")];
    let mut wallet = Ok(());
    if rows.iter().any(|(c, e)| login(&c.name) && e.starts_with(b"v11")) {
        match crate::keyring::passwords(ask).await {
            Ok(found) => v11.extend(found.iter().map(|p| key(p))),
            Err(e) => wallet = Err(e),
        }
    }
    let mut out = Vec::new();
    let mut lost = None;
    for (mut cookie, encrypted) in rows {
        if cookie.value.is_empty() && !encrypted.is_empty() {
            let (keys, problem) = match encrypted.get(..3) {
                Some(b"v10") if cfg!(not(windows)) => (&v10[..], Problem::NoKey),
                Some(b"v11") => (&v11[..], wallet.err().unwrap_or(Problem::NoKey)),
                // v12 and v20 can be read only by the browser itself
                _ => (&[][..], Problem::Protected),
            };
            // since database version 24 the value starts with a sha256 of its host
            let Some(value) = encrypted.get(3..).and_then(|e| decrypt(e, keys, version >= 24)) else {
                if login(&cookie.name) {
                    lost = Some(problem);
                }
                continue;
            };
            cookie.value = value;
        }
        out.push(cookie);
    }
    match lost {
        Some(problem) if !out.iter().any(|c| login(&c.name)) => Err(problem),
        _ => Ok((String::new(), out)),
    }
}

fn key(password: &[u8]) -> [u8; 16] {
    let mut k = [0; 16];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, b"saltysalt", 1, &mut k);
    k
}

pub fn decrypt(data: &[u8], keys: &[[u8; 16]], hash_prefix: bool) -> Option<String> {
    use cbc::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
    keys.iter().find_map(|k| {
        let mut buf = data.to_vec();
        let plain = cbc::Decryptor::<aes::Aes128>::new(&(*k).into(), &[b' '; 16].into()).decrypt_padded::<Pkcs7>(&mut buf).ok()?;
        let plain = if hash_prefix { plain.get(32..)? } else { plain };
        String::from_utf8(plain.to_vec()).ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(host: &str, name: &str, value: &str) -> Cookie {
        Cookie { host: host.into(), path: "/".into(), name: name.into(), value: value.into() }
    }

    fn unhex(s: &str) -> Vec<u8> {
        hex::decode(s).unwrap()
    }

    fn temp_db(name: &str) -> (PathBuf, Cleanup) {
        let dir = std::env::temp_dir().join(format!("orang-ytmusic-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (dir.join("cookies.db"), Cleanup(dir))
    }

    #[test]
    fn header_keeps_yt_dlp_jar_order() {
        // yt-dlp gives exactly this for the same rows
        let rows = vec![
            cookie("www.youtube.com", "PREF", "b"),
            cookie(".youtube.com", "PREF", "a"),
            cookie(".youtube.com", "__Secure-3PAPISID", "sid"),
            cookie(".youtube.com", "SID", "s"),
            cookie("music.youtube.com", "SID", "m"),
        ];
        assert_eq!(header(rows).unwrap(), "PREF=a; __Secure-3PAPISID=sid; SID=m");
    }

    #[test]
    fn no_sapisid_means_signed_out() {
        assert_eq!(header(vec![cookie(".youtube.com", "PREF", "a"), cookie(".youtube.com", "VISITOR_INFO1_LIVE", "v")]), None);
        assert_eq!(header(Vec::new()), None);
    }

    #[test]
    fn keys_match_chromium() {
        // keys made with python hashlib
        assert_eq!(key(b"peanuts"), unhex("fd621fe5a2b402539dfa147ca9272778")[..]);
        assert_eq!(key(b""), unhex("d0d0ec9c7d77d43ac54187fa4818d17f")[..]);
    }

    #[test]
    fn decrypts_with_the_first_key_that_fits() {
        // encrypted by yt-dlp with the empty password
        let blob = unhex("763131b8b54a0d1ced6d0090e320728250db87");
        assert_eq!(&blob[..3], b"v11");
        assert_eq!(decrypt(&blob[3..], &[key(b"wrong"), key(b"")], false).as_deref(), Some("plain-old"));
        assert_eq!(decrypt(&blob[3..], &[key(b"wrong")], false), None);
        assert_eq!(decrypt(&blob[3..10], &[key(b"")], false), None);
        assert_eq!(decrypt(&[], &[key(b"")], false), None);
    }

    #[test]
    fn reads_firefox_with_its_write_ahead_log() {
        let (db, _cleanup) = temp_db("firefox");
        let live = Connection::open(&db).unwrap();
        live.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
             CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT, name TEXT, value TEXT, host TEXT, path TEXT);
             INSERT INTO moz_cookies (originAttributes, name, value, host, path) VALUES
               ('^userContextId=2', 'SID', 'work', '.youtube.com', '/'),
               ('', 'SID', 'abc', '.youtube.com', '/'),
               ('', 'NID', 'nope', '.google.com', '/'),
               ('', '__Secure-3PAPISID', 'xyz/1', '.youtube.com', '/'),
               ('', 'PREF', 'f6=40000000', 'music.youtube.com', '/');",
        )
        .unwrap();
        // the browser is still running, the rows are only in the -wal file
        assert!(with_suffix(&db, "-wal").exists());
        let cookies = firefox_cookies(&db).unwrap();
        // the work container stays apart
        assert_eq!(cookies.len(), 2);
        assert_eq!(header(cookies[0].1.clone()).unwrap(), "SID=abc; __Secure-3PAPISID=xyz/1; PREF=f6=40000000");
        drop(live);
    }

    #[test]
    fn missing_database_is_skipped() {
        assert_eq!(firefox_cookies(Path::new("/nonexistent/cookies.sqlite")), None);
        let (db, _cleanup) = temp_db("broken");
        std::fs::write(&db, b"not a database").unwrap();
        assert_eq!(firefox_cookies(&db), None);
    }

    #[tokio::test]
    async fn reads_chromium_v10_with_host_hash_prefix() {
        let (db, _cleanup) = temp_db("chromium");
        let c = Connection::open(&db).unwrap();
        c.execute_batch(
            "CREATE TABLE meta (key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
             INSERT INTO meta VALUES ('version', '24');
             CREATE TABLE cookies (host_key TEXT, name TEXT, value TEXT, path TEXT, encrypted_value BLOB);",
        )
        .unwrap();
        // the "peanuts" password with a 32 byte host hash in front
        let v10 = unhex("7631304d4114329f1e692e807b8b044d67460f5e14d92ffb48b9f83be318ebd0d84c72efc9cd2a370f65240fe324bc243c2ec8995767ac36b59a29ea23f4f475a0c377");
        let mut add = c.prepare("INSERT INTO cookies VALUES (?1, ?2, ?3, '/', ?4)").unwrap();
        add.execute(rusqlite::params![".youtube.com", "PREF", "plain", Vec::<u8>::new()]).unwrap();
        add.execute(rusqlite::params![".youtube.com", "__Secure-3PAPISID", "", v10]).unwrap();
        add.execute(rusqlite::params![".google.com", "NID", "nope", Vec::<u8>::new()]).unwrap();
        add.execute(rusqlite::params![".youtube.com", "ODD", "", b"v99garbage".to_vec()]).unwrap();
        add.execute(rusqlite::params![".youtube.com", "BAD", "", b"v10notablock".to_vec()]).unwrap();
        drop(add);
        drop(c);
        let cookies = chromium_cookies(&db, false).await.unwrap().1;
        assert_eq!(header(cookies).unwrap(), "PREF=plain; __Secure-3PAPISID=sapisid-value/xyz");
    }

    #[tokio::test]
    async fn says_when_the_browser_keeps_its_key() {
        for (blob, want) in [(b"v20app-bound".to_vec(), Problem::Protected), (b"v12portal".to_vec(), Problem::Protected), (b"v10notablock".to_vec(), Problem::NoKey)] {
            let (db, _cleanup) = temp_db(&format!("protected-{}", String::from_utf8_lossy(&blob[..3])));
            let c = Connection::open(&db).unwrap();
            c.execute_batch("CREATE TABLE cookies (host_key TEXT, name TEXT, value TEXT, path TEXT, encrypted_value BLOB);").unwrap();
            c.execute("INSERT INTO cookies VALUES ('.youtube.com', 'SAPISID', '', '/', ?1)", [blob]).unwrap();
            assert_eq!(chromium_cookies(&db, false).await, Err(want));
        }
    }

    #[test]
    fn finds_every_kind_of_browser_folder() {
        let (db, _cleanup) = temp_db("folders");
        let home = db.parent().unwrap().to_path_buf();
        let paths = [
            ".mozilla/firefox/a.default/cookies.sqlite",
            ".librewolf/a.default/cookies.sqlite",
            ".cachy/a.default/cookies.sqlite",
            ".config/mozilla/firefox/b.default/cookies.sqlite",
            ".config/zen/a.Default/cookies.sqlite",
            ".config/google-chrome/Default/Cookies",
            ".config/google-chrome/Profile 2/Network/Cookies",
            ".config/BraveSoftware/Brave-Browser/Default/Cookies",
            ".config/brand.new/Default/Cookies",
            // windows
            "Roaming/Mozilla/Firefox/Profiles/a.default/cookies.sqlite",
            "Local/Google/Chrome/User Data/Default/Network/Cookies",
        ];
        for (age, p) in paths.iter().enumerate() {
            let p = home.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let f = std::fs::File::create(&p).unwrap();
            f.set_modified(SystemTime::now() - std::time::Duration::from_secs(age as u64 * 60)).unwrap();
        }
        for (dir, file) in [
            (".mozilla/firefox", "profiles.ini"),
            (".librewolf", "profiles.ini"),
            (".cachy", "profiles.ini"),
            (".config/mozilla/firefox", "profiles.ini"),
            (".config/zen", "profiles.ini"),
            (".config/google-chrome", "Local State"),
            (".config/BraveSoftware/Brave-Browser", "Local State"),
            (".config/brand.new", "Local State"),
            ("Roaming/Mozilla/Firefox", "profiles.ini"),
            ("Local/Google/Chrome/User Data", "Local State"),
        ] {
            std::fs::write(home.join(dir).join(file), "").unwrap();
        }
        let found = find(&[home.clone(), home.join(".config"), home.join("Roaming"), home.join("Local"), home.join("missing")]);
        let got: Vec<_> = found.iter().map(|s| s.db.strip_prefix(&home).unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(got, paths);
        let names: Vec<_> = found.iter().map(|s| s.browser.as_str()).collect();
        assert_eq!(names, ["Firefox", "LibreWolf", "Cachy Browser", "Firefox", "Zen", "Chrome", "Chrome", "Brave", "your browser", "Firefox", "Chrome"]);
    }

    #[test]
    fn reads_pasted_logins() {
        let want = "SID=a.b; SAPISID=x/y; PREF=f6=4&tz=UTC";
        for text in [
            want.to_string(),
            format!("  {want}\n"),
            format!("POST /youtubei/v1/browse HTTP/2\nHost: music.youtube.com\nCookie: {want}\nX-Goog-AuthUser: 0"),
            format!("accept\n*/*\ncookie\n{want}\norigin\nhttps://music.youtube.com"),
            format!("curl 'https://music.youtube.com/youtubei/v1/browse' \\\n  -H 'accept: */*' \\\n  -b '{want}' \\\n  --data-raw '{{}}'"),
            format!("curl 'https://music.youtube.com/' --compressed -X POST -H 'User-Agent: x' -H 'Cookie: {want}' -H 'TE: trailers'"),
            "curl ^\"https://music.youtube.com/^\" ^\n  -b ^\"SID=a.b; SAPISID=x/y; PREF=f6=4^&tz=UTC^\" ^\n".to_string(),
            "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tSID\ta.b\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tx/y\n.google.com\tTRUE\t/\tTRUE\t0\tNID\tno\n.youtube.com\tTRUE\t/\tTRUE\t0\tPREF\tf6=4&tz=UTC".to_string(),
        ] {
            assert_eq!(pasted(&text).as_deref(), Some(want), "{text}");
        }
        for text in ["", "hello", "SID=a; PREF=b", "SAPISID=", "https://music.youtube.com/"] {
            assert_eq!(pasted(text), None, "{text}");
        }
    }
}
