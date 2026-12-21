//! Native YouTube Music client (InnerTube web-remix API) - pure Rust, no Python.
//!
//! Everything here is blocking and meant to be called from worker threads. Requests are signed
//! the way the music.youtube.com web app signs them (cookies + SAPISIDHASH). Anonymous calls
//! (search, home, albums, artists, radio, lyrics) work without signing in.

use crate::engine::{cookie_file, Track};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const ORIGIN: &str = "https://music.youtube.com";
const WWW: &str = "https://www.youtube.com";
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0";

// ---------------- public data ----------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Song,
    Album,
    Artist,
    Playlist,
}

/// One tile: a song, album, artist or playlist.
#[derive(Clone, Debug)]
pub struct Card {
    pub kind: Kind,
    /// videoId (Song), browseId (Album / Artist) or playlistId without "VL" (Playlist).
    pub id: String,
    pub title: String,
    pub sub: String,
    pub thumb: String,
}

impl Card {
    pub fn to_track(&self) -> Option<Track> {
        if self.kind != Kind::Song {
            return None;
        }
        Some(Track {
            id: self.id.clone(),
            title: self.title.clone(),
            artist: artist_from_plain(&self.sub),
            thumb: self.thumb.clone(),
            ..Default::default()
        })
    }
}

#[derive(Clone, Debug)]
pub struct Shelf {
    pub title: String,
    pub cards: Vec<Card>,
    /// Songs in the shelf (YouTube Music's "Quick picks" / song suggestion rows, and song cards).
    pub tracks: Vec<Track>,
}

#[derive(Clone, Default, Debug)]
pub struct SearchOut {
    pub songs: Vec<Track>,
    pub albums: Vec<Card>,
    pub artists: Vec<Card>,
    pub playlists: Vec<Card>,
}

impl SearchOut {
    pub fn is_empty(&self) -> bool {
        self.songs.is_empty() && self.albums.is_empty() && self.artists.is_empty() && self.playlists.is_empty()
    }
}

/// An album, playlist or artist page.
#[derive(Clone, Default, Debug)]
pub struct Detail {
    pub title: String,
    pub sub: String,
    pub thumb: String,
    /// Album artist (from the page header), when the page has one.
    pub artist: String,
    pub tracks: Vec<Track>,
    pub shelves: Vec<Shelf>,
    /// Playlist id that can be saved to the library (albums: the OLAK5uy… audio playlist).
    pub playlist_id: String,
}

pub enum Link {
    Playlist(String),
    Video(String),
    Artist(String),
}

// ---------------- small helpers ----------------

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Percent-encodes a string for use in a URL path or query.
pub fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{:02X}", b));
        }
    }
    o
}

fn ymd_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn client_version() -> String {
    let days = (now_secs() / 86_400) as i64 - 1;
    let (y, m, d) = ymd_from_days(days);
    format!("1.{:04}{:02}{:02}.01.00", y, m, d)
}

fn region() -> String {
    std::env::var("RUSTYM_REGION").unwrap_or_else(|_| "IN".to_string())
}

fn is_yt(d: &str) -> bool {
    let d = d.trim_start_matches('.').to_lowercase();
    d == "youtube.com" || d.ends_with(".youtube.com")
}

fn is_google(d: &str) -> bool {
    let d = d.trim_start_matches('.').to_lowercase();
    d == "google.com" || d.ends_with(".google.com") || d.starts_with("google.") || d.contains(".google.")
}

// ---------------- cookie jar ----------------

struct Rec {
    domain: String,
    path: String,
    secure: bool,
    expiry: String,
    name: String,
    value: String,
    httponly: bool,
}

struct Jar {
    recs: Vec<Rec>,
    dirty: bool,
}

impl Jar {
    fn load() -> Jar {
        let mut recs = vec![];
        if let Ok(text) = std::fs::read_to_string(cookie_file()) {
            for raw in text.lines() {
                let mut line = raw.trim_end_matches('\r').to_string();
                let mut httponly = false;
                if let Some(rest) = line.strip_prefix("#HttpOnly_") {
                    line = rest.to_string();
                    httponly = true;
                } else if line.starts_with('#') || line.trim().is_empty() {
                    continue;
                }
                let p: Vec<&str> = line.split('\t').collect();
                if p.len() < 7 {
                    continue;
                }
                if is_yt(p[0]) || is_google(p[0]) {
                    recs.push(Rec {
                        domain: p[0].to_string(),
                        path: p[2].to_string(),
                        secure: p[3].eq_ignore_ascii_case("TRUE"),
                        expiry: p[4].to_string(),
                        name: p[5].to_string(),
                        value: p[6].to_string(),
                        httponly,
                    });
                }
            }
        }
        Jar { recs, dirty: false }
    }

    /// Cookie name -> value as the browser would send them to music.youtube.com.
    /// youtube.com cookies win; google.com ones only fill in names youtube.com lacks.
    fn values(&self) -> HashMap<String, String> {
        let mut out: HashMap<String, String> = HashMap::new();
        for r in &self.recs {
            if is_google(&r.domain) && !is_yt(&r.domain) {
                out.entry(r.name.clone()).or_insert_with(|| r.value.clone());
            }
        }
        for r in &self.recs {
            if is_yt(&r.domain) {
                out.insert(r.name.clone(), r.value.clone());
            }
        }
        out
    }

    /// Applies Set-Cookie headers (YouTube rotates *PSIDCC / *PSIDTS this way).
    fn merge_set_cookie(&mut self, headers: &[String]) {
        for raw in headers {
            let mut parts = raw.split(';');
            let Some(first) = parts.next() else { continue };
            let Some((name, value)) = first.split_once('=') else { continue };
            let (name, value) = (name.trim().to_string(), value.trim().to_string());
            let mut domain = ".youtube.com".to_string();
            let mut path = "/".to_string();
            let mut secure = false;
            let mut httponly = false;
            let mut gone = value.is_empty();
            let mut expiry = "0".to_string();
            for a in parts {
                let a = a.trim();
                let (k, v) = match a.split_once('=') {
                    Some((k, v)) => (k.trim().to_lowercase(), v.trim().to_string()),
                    None => (a.to_lowercase(), String::new()),
                };
                match k.as_str() {
                    "domain" => domain = if v.starts_with('.') { v } else { format!(".{v}") },
                    "path" => path = v,
                    "secure" => secure = true,
                    "httponly" => httponly = true,
                    "max-age" => {
                        if let Ok(n) = v.parse::<i64>() {
                            if n <= 0 {
                                gone = true;
                            } else {
                                expiry = (now_secs() + n as u64).to_string();
                            }
                        }
                    }
                    "expires" => {
                        if v.contains("1970") {
                            gone = true;
                        } else if expiry == "0" {
                            expiry = (now_secs() + 180 * 86_400).to_string();
                        }
                    }
                    _ => {}
                }
            }
            if !is_yt(&domain) {
                continue;
            }
            let before = self.recs.len();
            if gone {
                self.recs.retain(|r| !(r.name == name && is_yt(&r.domain)));
                if self.recs.len() != before {
                    self.dirty = true;
                }
                continue;
            }
            let mut hit = false;
            for r in self.recs.iter_mut() {
                if r.name == name && is_yt(&r.domain) {
                    hit = true;
                    if r.value != value {
                        r.value = value.clone();
                        self.dirty = true;
                    }
                    if expiry != "0" {
                        r.expiry = expiry.clone();
                    }
                }
            }
            if !hit {
                self.recs.push(Rec { domain: domain.clone(), path, secure, expiry, name, value, httponly });
                self.dirty = true;
            }
        }
    }

    fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let mut s = String::from("# Netscape HTTP Cookie File\n");
        for r in &self.recs {
            s.push_str(&format!(
                "{}{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                if r.httponly { "#HttpOnly_" } else { "" },
                r.domain,
                if r.domain.starts_with('.') { "TRUE" } else { "FALSE" },
                r.path,
                if r.secure { "TRUE" } else { "FALSE" },
                r.expiry,
                r.name,
                r.value
            ));
        }
        let dest = cookie_file();
        let tmp = dest.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&tmp, s).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
            }
            if std::fs::rename(&tmp, &dest).is_ok() {
                self.dirty = false;
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}

fn sapisid_header(vals: &HashMap<String, String>, ts: u64) -> String {
    let mut parts: Vec<String> = vec![];
    for (scheme, key) in [
        ("SAPISIDHASH", "SAPISID"),
        ("SAPISID1PHASH", "__Secure-1PAPISID"),
        ("SAPISID3PHASH", "__Secure-3PAPISID"),
    ] {
        let mut v = vals.get(key).cloned();
        if v.is_none() && scheme == "SAPISIDHASH" {
            v = vals.get("__Secure-3PAPISID").cloned();
        }
        if let Some(v) = v {
            let mut h = Sha1::new();
            h.update(format!("{ts} {v} {ORIGIN}").as_bytes());
            parts.push(format!("{scheme} {ts}_{:x}", h.finalize()));
        }
    }
    parts.join(" ")
}

// ---------------- transport ----------------

/// Plain HTTPS GET for non-YouTube pages (used by the Spotify playlist import).
pub fn fetch_text(url: &str) -> Result<String, String> {
    match agent().get(url).set("Accept", "text/html,application/json").call() {
        Ok(resp) => resp.into_string().map_err(|e| format!("unreadable reply: {e}")),
        Err(ureq::Error::Status(code, _)) => Err(format!("HTTP {code}")),
        Err(e) => Err(e.to_string()),
    }
}

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| ureq::AgentBuilder::new().timeout(Duration::from_secs(25)).user_agent(UA).build())
}

/// Signs and sends one InnerTube request. `extra_query` is appended to the URL (continuations).
fn call(endpoint: &str, extra_query: &str, extra_body: Value, auth_required: bool) -> Result<Value, String> {
    let mut jar = Jar::load();
    let vals = jar.values();
    let has_login = vals.contains_key("SAPISID") || vals.contains_key("__Secure-3PAPISID");
    if auth_required && !has_login {
        return Err("Not signed in - please sign in again".into());
    }
    let ver = client_version();
    let mut body = json!({"context": {"client": {"clientName": "WEB_REMIX", "clientVersion": ver, "hl": "en", "gl": region()}}});
    if let (Some(b), Some(e)) = (body.as_object_mut(), extra_body.as_object()) {
        for (k, v) in e {
            b.insert(k.clone(), v.clone());
        }
    }
    let url = format!("{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false{extra_query}");
    let mut last_err = String::new();
    for attempt in 0..2 {
        let mut req = agent()
            .post(&url)
            .set("Accept", "*/*")
            .set("Content-Type", "application/json")
            .set("Origin", ORIGIN)
            .set("X-Origin", ORIGIN)
            .set("Referer", "https://music.youtube.com/")
            .set("X-Youtube-Client-Name", "67")
            .set("X-Youtube-Client-Version", &ver);
        if has_login {
            let mut cookie: Vec<String> = vals.iter().map(|(k, v)| format!("{k}={v}")).collect();
            if !vals.contains_key("SOCS") {
                cookie.push("SOCS=CAI".into());
            }
            req = req
                .set("Cookie", &cookie.join("; "))
                .set("Authorization", &sapisid_header(&vals, now_secs()))
                .set("X-Goog-AuthUser", "0");
        } else {
            req = req.set("Cookie", "SOCS=CAI");
        }
        match req.send_json(body.clone()) {
            Ok(resp) => {
                let sc: Vec<String> = resp.all("set-cookie").iter().map(|s| s.to_string()).collect();
                if has_login && !sc.is_empty() {
                    jar.merge_set_cookie(&sc);
                    jar.save();
                }
                return resp.into_json::<Value>().map_err(|e| format!("YouTube Music sent an unreadable reply: {e}"));
            }
            Err(ureq::Error::Status(code, resp)) => {
                let snippet: String = resp.into_string().unwrap_or_default().chars().take(160).collect();
                if (code == 401 || code == 403) && has_login {
                    return Err(format!("YouTube rejected the saved session (HTTP {code}) - please sign in again"));
                }
                return Err(format!("YouTube Music replied HTTP {code} ({})", snippet.replace('\n', " ")));
            }
            Err(e) => {
                last_err = format!("network error: {e}");
                if attempt == 0 {
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }
    }
    Err(last_err)
}

/// Runs an authenticated operation.
fn authed<T>(f: impl Fn() -> Result<T, String>) -> Result<T, String> {
    f()
}

fn logged_in(resp: &Value) -> Option<bool> {
    let params = resp.pointer("/responseContext/serviceTrackingParams")?.as_array()?;
    for p in params {
        if let Some(kv) = p.get("params").and_then(|x| x.as_array()) {
            for e in kv {
                if e.get("key").and_then(|k| k.as_str()) == Some("logged_in") {
                    let v = e.get("value").map(|v| v.to_string().trim_matches('"').to_string()).unwrap_or_default();
                    return Some(v == "1");
                }
            }
        }
    }
    None
}

fn need_login(resp: &Value, what: &str) -> Result<(), String> {
    if logged_in(resp) == Some(false) {
        return Err(format!("YouTube says this session is signed out ({what}) - please sign in again"));
    }
    Ok(())
}

// ---------------- JSON walking ----------------

fn walk<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            out.push(v);
            for x in m.values() {
                walk(x, out);
            }
        }
        Value::Array(a) => {
            for x in a {
                walk(x, out);
            }
        }
        _ => {}
    }
}

/// Every value stored under `key` anywhere in the tree (document order).
fn find_all<'a>(v: &'a Value, key: &str) -> Vec<&'a Value> {
    let mut all = vec![];
    walk(v, &mut all);
    all.into_iter().filter_map(|o| o.get(key)).collect()
}

fn runs_text(node: &Value) -> String {
    match node.get("runs").and_then(|r| r.as_array()) {
        Some(a) => a.iter().filter_map(|r| r.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join(""),
        None => node.get("simpleText").and_then(|t| t.as_str()).unwrap_or("").to_string(),
    }
}

fn text_at(v: &Value, ptr: &str) -> String {
    v.pointer(ptr).map(runs_text).unwrap_or_default()
}

fn thumb_of(v: &Value) -> String {
    for t in find_all(v, "thumbnails") {
        if let Some(u) = t.as_array().and_then(|a| a.last()).and_then(|l| l.get("url")).and_then(|u| u.as_str()) {
            return u.to_string();
        }
    }
    String::new()
}

fn parse_dur(t: &str) -> Option<f64> {
    let t = t.trim();
    if !t.contains(':') {
        return None;
    }
    let mut sec = 0u64;
    for part in t.split(':') {
        sec = sec * 60 + part.trim().parse::<u64>().ok()?;
    }
    Some(sec as f64)
}

const LABELS: [&str; 9] = ["Song", "Video", "Single", "Album", "EP", "Playlist", "Artist", "Podcast", "Episode"];

fn artist_from_plain(plain: &str) -> String {
    for seg in plain.split(" • ") {
        let s = seg.trim();
        if s.is_empty() || LABELS.contains(&s) || parse_dur(s).is_some() {
            continue;
        }
        if s.ends_with(" plays") || s.ends_with(" views") || s.ends_with("subscribers") {
            continue;
        }
        return s.to_string();
    }
    String::new()
}

struct Meta {
    artist: String,
    artist_id: String,
    album: String,
    album_id: String,
    dur: Option<f64>,
}

fn meta_from_runs(runs: &[&Value]) -> Meta {
    let mut artists: Vec<String> = vec![];
    let mut m = Meta { artist: String::new(), artist_id: String::new(), album: String::new(), album_id: String::new(), dur: None };
    let mut plain = String::new();
    for r in runs {
        let text = r.get("text").and_then(|t| t.as_str()).unwrap_or("");
        plain.push_str(text);
        let bid = r.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(|b| b.as_str()).unwrap_or("");
        if bid.starts_with("UC") {
            artists.push(text.to_string());
            if m.artist_id.is_empty() {
                m.artist_id = bid.to_string();
            }
        } else if bid.starts_with("MPRE") {
            m.album = text.to_string();
            m.album_id = bid.to_string();
        } else if let Some(d) = parse_dur(text) {
            m.dur = Some(d);
        }
    }
    m.artist = if artists.is_empty() { artist_from_plain(&plain) } else { artists.join(", ") };
    m
}

fn col_runs<'a>(r: &'a Value, i: usize) -> Vec<&'a Value> {
    r.get("flexColumns")
        .and_then(|c| c.get(i))
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(|r| r.as_array())
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

fn first_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    let mut all = vec![];
    walk(v, &mut all);
    for o in all {
        if let Some(s) = o.get(key).and_then(|x| x.as_str()) {
            return Some(s);
        }
    }
    None
}

// ---------------- row parsers ----------------

/// The browseId a list row / tile navigates to, if any.
fn nav_browse(r: &Value) -> Option<&str> {
    r.pointer("/navigationEndpoint/browseEndpoint/browseId").and_then(|b| b.as_str())
}

fn track_from_row(r: &Value) -> Option<Track> {
    if r.get("musicItemRendererDisplayPolicy").map(|v| v.to_string().contains("GREY_OUT")).unwrap_or(false) {
        return None;
    }
    if nav_browse(r).is_some() {
        return None; // album / artist / playlist row
    }
    let vid = r
        .pointer("/playlistItemData/videoId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| first_str(r, "videoId").map(|s| s.to_string()))?;
    let title: String = col_runs(r, 0).iter().filter_map(|x| x.get("text").and_then(|t| t.as_str())).collect();
    if title.is_empty() {
        return None;
    }
    let mut meta = meta_from_runs(&col_runs(r, 1));
    // a third column often holds the album
    if meta.album.is_empty() {
        let c2 = col_runs(r, 2);
        if !c2.is_empty() {
            let m2 = meta_from_runs(&c2);
            meta.album = c2.iter().filter_map(|x| x.get("text").and_then(|t| t.as_str())).collect::<String>();
            meta.album_id = m2.album_id;
        }
    }
    if meta.dur.is_none() {
        meta.dur = r
            .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text")
            .map(runs_text)
            .and_then(|t| parse_dur(&t));
    }
    let set_id = first_str(r, "playlistSetVideoId").or_else(|| first_str(r, "setVideoId")).unwrap_or("").to_string();
    Some(Track {
        id: vid,
        title,
        artist: meta.artist,
        dur: meta.dur,
        album: meta.album,
        artist_id: meta.artist_id,
        album_id: meta.album_id,
        set_id,
        local: String::new(),
        thumb: thumb_of(r),
        suggested: false,
        autoplay: false,
    })
}

fn kind_of_browse(b: &str) -> Option<(Kind, String)> {
    if b.starts_with("MPRE") {
        Some((Kind::Album, b.to_string()))
    } else if b.starts_with("UC") {
        Some((Kind::Artist, b.to_string()))
    } else if b == "VLLM" || b == "VLSE" {
        None
    } else if let Some(rest) = b.strip_prefix("VL") {
        Some((Kind::Playlist, rest.to_string()))
    } else {
        None
    }
}

fn card_from_row(r: &Value) -> Option<Card> {
    let (kind, id) = kind_of_browse(nav_browse(r)?)?;
    let title: String = col_runs(r, 0).iter().filter_map(|x| x.get("text").and_then(|t| t.as_str())).collect();
    if title.is_empty() {
        return None;
    }
    let sub: String = col_runs(r, 1).iter().filter_map(|x| x.get("text").and_then(|t| t.as_str())).collect();
    Some(Card { kind, id, title, sub, thumb: thumb_of(r) })
}

fn card_from_two_row(r: &Value) -> Option<Card> {
    let title = text_at(r, "/title");
    if title.is_empty() {
        return None;
    }
    let sub = text_at(r, "/subtitle");
    let thumb = thumb_of(r);
    if let Some(b) = nav_browse(r) {
        let (kind, id) = kind_of_browse(b)?;
        return Some(Card { kind, id, title, sub, thumb });
    }
    if let Some(v) = r.pointer("/navigationEndpoint/watchEndpoint/videoId").and_then(|v| v.as_str()) {
        return Some(Card { kind: Kind::Song, id: v.to_string(), title, sub, thumb });
    }
    if let Some(p) = r.pointer("/navigationEndpoint/watchPlaylistEndpoint/playlistId").and_then(|v| v.as_str()) {
        return Some(Card { kind: Kind::Playlist, id: p.to_string(), title, sub, thumb });
    }
    None
}

fn tracks_in(v: &Value) -> Vec<Track> {
    find_all(v, "musicResponsiveListItemRenderer").into_iter().filter_map(track_from_row).collect()
}

fn cards_in(v: &Value) -> Vec<Card> {
    let mut out: Vec<Card> = vec![];
    for r in find_all(v, "musicTwoRowItemRenderer") {
        if let Some(c) = card_from_two_row(r) {
            out.push(c);
        }
    }
    for r in find_all(v, "musicResponsiveListItemRenderer") {
        if let Some(c) = card_from_row(r) {
            out.push(c);
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert(format!("{:?}{}", c.kind, c.id)));
    out
}

fn dedup(tracks: Vec<Track>) -> Vec<Track> {
    let mut seen = std::collections::HashSet::new();
    tracks.into_iter().filter(|t| seen.insert(t.id.clone())).collect()
}

fn next_token(resp: &Value) -> Option<String> {
    let mut all = vec![];
    walk(resp, &mut all);
    for d in all {
        if let Some(c) = d.pointer("/nextContinuationData/continuation").and_then(|c| c.as_str()) {
            return Some(c.to_string());
        }
        if let Some(t) = d.pointer("/continuationCommand/token").and_then(|c| c.as_str()) {
            return Some(t.to_string());
        }
    }
    None
}

fn continuation(tok: &str) -> Result<Value, String> {
    let q = enc(tok);
    call("browse", &format!("&ctoken={q}&continuation={q}&type=next"), json!({}), false)
}

fn header_of(resp: &Value) -> (String, String, String) {
    for key in ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer", "musicImmersiveHeaderRenderer", "musicVisualHeaderRenderer"] {
        if let Some(h) = find_all(resp, key).into_iter().next() {
            let title = text_at(h, "/title");
            let mut sub = text_at(h, "/subtitle");
            if sub.is_empty() {
                sub = text_at(h, "/straplineTextOne");
            }
            return (title, sub, thumb_of(h));
        }
    }
    (String::new(), String::new(), String::new())
}

fn header_artist(resp: &Value) -> String {
    for key in ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer"] {
        if let Some(h) = find_all(resp, key).into_iter().next() {
            let a = text_at(h, "/straplineTextOne");
            if !a.is_empty() {
                return a;
            }
            if let Some(runs) = h.pointer("/subtitle/runs").and_then(|r| r.as_array()) {
                let rr: Vec<&Value> = runs.iter().collect();
                return meta_from_runs(&rr).artist;
            }
        }
    }
    String::new()
}

fn carousel_shelves(resp: &Value) -> Vec<Shelf> {
    let mut out = vec![];
    for key in ["musicCarouselShelfRenderer", "musicImmersiveCarouselShelfRenderer"] {
        for s in find_all(resp, key) {
            let title = s
                .pointer("/header/musicCarouselShelfBasicHeaderRenderer/title")
                .map(runs_text)
                .unwrap_or_default();
            let mut cards: Vec<Card> = vec![];
            let mut tracks: Vec<Track> = vec![];
            if let Some(items) = s.get("contents").and_then(|c| c.as_array()) {
                for it in items {
                    if let Some(r) = it.get("musicTwoRowItemRenderer") {
                        if let Some(c) = card_from_two_row(r) {
                            // Song tiles are song suggestions: keep them as playable tracks.
                            if c.kind == Kind::Song {
                                if let Some(t) = c.to_track() {
                                    tracks.push(t);
                                }
                            } else {
                                cards.push(c);
                            }
                        }
                    } else if let Some(r) = it.get("musicResponsiveListItemRenderer") {
                        if let Some(c) = card_from_row(r) {
                            if c.kind == Kind::Song {
                                if let Some(t) = c.to_track() {
                                    tracks.push(t);
                                }
                            } else {
                                cards.push(c);
                            }
                        } else if let Some(t) = track_from_row(r) {
                            tracks.push(t);
                        }
                    }
                }
            }
            let tracks = dedup(tracks);
            if !cards.is_empty() || !tracks.is_empty() {
                out.push(Shelf {
                    title: if title.is_empty() { "More".into() } else { title },
                    cards,
                    tracks,
                });
            }
        }
    }
    out
}

// ---------------- public API: discovery ----------------

pub fn parse_link(s: &str) -> Option<Link> {
    let s = s.trim();
    if !(s.starts_with("http://") || s.starts_with("https://")) {
        return None;
    }
    let param = |k: &str| -> Option<String> {
        let q = s.split_once('?')?.1;
        for kv in q.split('&') {
            if let Some((a, b)) = kv.split_once('=') {
                if a == k && !b.is_empty() {
                    return Some(b.split('#').next().unwrap_or(b).to_string());
                }
            }
        }
        None
    };
    if let Some(l) = param("list") {
        if !l.starts_with("RD") || param("v").is_none() {
            return Some(Link::Playlist(l));
        }
    }
    if let Some(v) = param("v") {
        return Some(Link::Video(v));
    }
    if s.contains("youtu.be/") {
        let id = s.split("youtu.be/").nth(1)?.split(['?', '&', '/']).next()?.to_string();
        if !id.is_empty() {
            return Some(Link::Video(id));
        }
    }
    if let Some(rest) = s.split("/channel/").nth(1) {
        let id = rest.split(['?', '&', '/']).next()?.to_string();
        if id.starts_with("UC") {
            return Some(Link::Artist(id));
        }
    }
    None
}

pub fn suggestions(q: &str) -> Result<Vec<String>, String> {
    let resp = call("music/get_search_suggestions", "", json!({"input": q}), false)?;
    let mut out: Vec<String> = vec![];
    for key in ["searchSuggestionRenderer", "historySuggestionRenderer"] {
        for r in find_all(&resp, key) {
            let t = text_at(r, "/suggestion");
            // normalise whitespace
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if t.is_empty() { continue; }
            // dedup case-insensitively
            let low = t.to_lowercase();
            if out.iter().any(|s| s.to_lowercase() == low) { continue; }
            out.push(t);
        }
    }
    // Rank: exact/close prefix matches first, then others.
    let ql = q.trim().to_lowercase();
    out.sort_by(|a, b| {
        let al = a.to_lowercase();
        let bl = b.to_lowercase();
        let a_pref = al.starts_with(&ql);
        let b_pref = bl.starts_with(&ql);
        if a_pref != b_pref { return b_pref.cmp(&a_pref); }
        a.len().cmp(&b.len())
    });
    out.truncate(6);
    Ok(out)
}

/// filter: 0 all, 1 songs, 2 albums, 3 artists, 4 videos
pub fn search(q: &str, filter: usize) -> Result<SearchOut, String> {
    let params = match filter {
        1 => Some("EgWKAQIIAWoMEA4QChADEAQQCRAF"),
        2 => Some("EgWKAQIYAWoMEA4QChADEAQQCRAF"),
        3 => Some("EgWKAQIgAWoMEA4QChADEAQQCRAF"),
        4 => Some("EgWKAQIQAWoMEA4QChADEAQQCRAF"),
        _ => None,
    };
    let mut body = json!({"query": q});
    if let Some(p) = params {
        body["params"] = json!(p);
    }
    let resp = call("search", "", body, false)?;
    let mut out = SearchOut::default();
    out.songs = dedup(tracks_in(&resp));
    for c in cards_in(&resp) {
        match c.kind {
            Kind::Album => out.albums.push(c),
            Kind::Artist => out.artists.push(c),
            Kind::Playlist => out.playlists.push(c),
            Kind::Song => {}
        }
    }
    if out.is_empty() {
        return Err("No results.".into());
    }
    Ok(out)
}

pub fn home() -> Result<Vec<Shelf>, String> {
    let resp = authed(|| call("browse", "", json!({"browseId": "FEmusic_home"}), false))?;
    let mut shelves = carousel_shelves(&resp);
    let mut tok = next_token(&resp);
    for _ in 0..2 {
        let Some(t) = tok.take() else { break };
        match continuation(&t) {
            Ok(more) => {
                shelves.extend(carousel_shelves(&more));
                tok = next_token(&more);
            }
            Err(_) => break,
        }
    }
    if shelves.is_empty() {
        return Err("YouTube Music returned an empty home page.".into());
    }
    Ok(shelves)
}

#[allow(dead_code)] // Kept as a supported API operation for the Explore page.
pub fn explore_charts() -> Result<Vec<Shelf>, String> {
    let resp = call("browse", "", json!({"browseId": "FEmusic_explore"}), false)?;
    let s = carousel_shelves(&resp);
    if s.is_empty() {
        Err("Nothing to explore right now.".into())
    } else {
        Ok(s)
    }
}

fn fetch_tracks(browse_id: &str, limit: usize) -> Result<Detail, String> {
    let resp = authed(|| call("browse", "", json!({"browseId": browse_id}), false))?;
    let (title, mut sub, thumb) = header_of(&resp);
    let mut tracks = tracks_in(&resp);
    if tracks.is_empty() {
        need_login(&resp, "empty library response")?;
    }
    let mut cur = resp.clone();
    for _ in 0..12 {
        if tracks.len() >= limit {
            break;
        }
        let Some(tok) = next_token(&cur) else { break };
        let more = continuation(&tok)?;
        let t = tracks_in(&more);
        if t.is_empty() {
            break;
        }
        tracks.extend(t);
        cur = more;
    }
    let tracks = dedup(tracks);
    let playlist_id = find_all(&resp, "playlistId")
        .into_iter()
        .filter_map(|v| v.as_str())
        .find(|s| s.starts_with("OLAK"))
        .unwrap_or("")
        .to_string();
    if sub.is_empty() {
        sub = format!("{} songs", tracks.len());
    }
    let artist = header_artist(&resp);
    Ok(Detail { title, sub, thumb, artist, tracks, shelves: vec![], playlist_id })
}

pub fn liked() -> Result<Vec<Track>, String> {
    Ok(fetch_tracks("VLLM", 2000)?.tracks)
}

pub fn playlist(id: &str) -> Result<Detail, String> {
    let bid = if id.starts_with("VL") || id.starts_with("MPRE") { id.to_string() } else { format!("VL{id}") };
    let mut d = fetch_tracks(&bid, 2000)?;
    if d.playlist_id.is_empty() {
        d.playlist_id = id.trim_start_matches("VL").to_string();
    }
    Ok(d)
}

pub fn album(browse_id: &str) -> Result<Detail, String> {
    let mut d = fetch_tracks(browse_id, 500)?;
    // album rows have no artist column: take it from the page header
    let artist = d.artist.clone();
    for t in d.tracks.iter_mut() {
        if t.artist.is_empty() {
            t.artist = artist.clone();
        }
        if t.album.is_empty() {
            t.album = d.title.clone();
        }
        t.album_id = browse_id.to_string();
    }
    Ok(d)
}

pub fn artist(browse_id: &str) -> Result<Detail, String> {
    let resp = call("browse", "", json!({"browseId": browse_id}), false)?;
    let (title, sub, thumb) = header_of(&resp);
    let tracks = find_all(&resp, "musicShelfRenderer")
        .into_iter()
        .next()
        .map(|s| dedup(tracks_in(s)))
        .unwrap_or_default();
    let shelves = carousel_shelves(&resp);
    if tracks.is_empty() && shelves.is_empty() {
        return Err("That artist page is empty.".into());
    }
    Ok(Detail { title, sub, thumb, artist: String::new(), tracks, shelves, playlist_id: String::new() })
}

// ---------------- public API: library ----------------

pub fn library_playlists() -> Result<Vec<Card>, String> {
    authed(|| {
        let resp = call("browse", "", json!({"browseId": "FEmusic_liked_playlists"}), true)?;
        let mut out: Vec<Card> = cards_in(&resp).into_iter().filter(|c| c.kind == Kind::Playlist).collect();
        if out.is_empty() {
            need_login(&resp, "empty playlists response")?;
        }
        let mut cur = resp;
        for _ in 0..5 {
            let Some(tok) = next_token(&cur) else { break };
            let more = continuation(&tok)?;
            let new: Vec<Card> = cards_in(&more)
                .into_iter()
                .filter(|c| c.kind == Kind::Playlist && !out.iter().any(|o| o.id == c.id))
                .collect();
            if new.is_empty() {
                break;
            }
            out.extend(new);
            cur = more;
        }
        Ok(out)
    })
}

pub fn library_albums() -> Result<Vec<Card>, String> {
    authed(|| {
        let resp = call("browse", "", json!({"browseId": "FEmusic_liked_albums"}), true)?;
        let out: Vec<Card> = cards_in(&resp).into_iter().filter(|c| c.kind == Kind::Album).collect();
        if out.is_empty() {
            need_login(&resp, "empty albums response")?;
        }
        Ok(out)
    })
}

pub fn library_artists() -> Result<Vec<Card>, String> {
    authed(|| {
        let resp = call("browse", "", json!({"browseId": "FEmusic_library_corpus_artists"}), true)?;
        let out: Vec<Card> = cards_in(&resp).into_iter().filter(|c| c.kind == Kind::Artist).collect();
        if out.is_empty() {
            need_login(&resp, "empty artists response")?;
        }
        Ok(out)
    })
}

/// YouTube Music's own history, in its day buckets ("Today", "Yesterday", …).
pub fn history() -> Result<Vec<(String, Vec<Track>)>, String> {
    authed(|| {
        let resp = call("browse", "", json!({"browseId": "FEmusic_history"}), true)?;
        let mut out: Vec<(String, Vec<Track>)> = vec![];
        for s in find_all(&resp, "musicShelfRenderer") {
            let title = text_at(s, "/title");
            let tracks = tracks_in(s);
            if !tracks.is_empty() {
                out.push((if title.is_empty() { "Earlier".into() } else { title }, tracks));
            }
        }
        if out.is_empty() {
            need_login(&resp, "empty history response")?;
        }
        Ok(out)
    })
}

/// The signed-in Google account's display name and avatar URL.
pub fn account() -> Result<(String, String), String> {
    authed(|| {
        let resp = call(
            "account/account_menu",
            "",
            json!({"deviceTheme": "DEVICE_THEME_SELECTED", "userInterfaceTheme": "USER_INTERFACE_THEME_DARK"}),
            true,
        )?;
        let hs = find_all(&resp, "activeAccountHeaderRenderer");
        let Some(h) = hs.first() else {
            return Err("no account info in reply".into());
        };
        let name = text_at(h, "/accountName");
        let photo = thumb_of(h);
        if name.is_empty() && photo.is_empty() {
            return Err("empty account info".into());
        }
        Ok((name, photo))
    })
}

pub fn verify() -> Result<(), String> {
    authed(|| {
        let resp = call("browse", "", json!({"browseId": "FEmusic_liked_playlists"}), true)?;
        need_login(&resp, "verify")?;
        if logged_in(&resp).is_none() && cards_in(&resp).iter().all(|c| c.kind != Kind::Playlist) {
            return Err("YouTube rejected the saved session (no library in reply) - please sign in again".into());
        }
        Ok(())
    })
}

// ---------------- public API: playback helpers ----------------

/// One radio / automix page from `/next`: the songs YouTube Music suggests for `playlist_id`
/// anchored on `video_id` (the seed itself is usually first).
fn next_panel(video_id: &str, playlist_id: &str) -> Result<Vec<Track>, String> {
    let body = json!({
        "videoId": video_id,
        "playlistId": playlist_id,
        "isAudioOnly": true,
        "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
        "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {"hasPersistentPlaylistPanel": true, "musicVideoType": "MUSIC_VIDEO_TYPE_ATV"}}
    });
    let resp = call("next", "", body, false)?;
    let mut out: Vec<Track> = vec![];
    for p in find_all(&resp, "playlistPanelVideoRenderer") {
        if p.get("unplayableText").is_some() {
            continue;
        }
        let Some(id) = p.get("videoId").and_then(|v| v.as_str()) else { continue };
        let title = text_at(p, "/title");
        if title.is_empty() {
            continue;
        }
        let runs: Vec<&Value> = p.pointer("/longBylineText/runs").and_then(|r| r.as_array()).map(|a| a.iter().collect()).unwrap_or_default();
        let meta = meta_from_runs(&runs);
        let dur = parse_dur(&text_at(p, "/lengthText")).or(meta.dur);
        out.push(Track {
            id: id.to_string(),
            title,
            artist: meta.artist,
            dur,
            album: meta.album,
            artist_id: meta.artist_id,
            album_id: meta.album_id,
            set_id: String::new(),
            local: String::new(),
            thumb: thumb_of(p),
            suggested: false,
            autoplay: false,
        });
    }
    let out = dedup(out);
    if out.is_empty() {
        Err("No radio suggestions for that song.".into())
    } else {
        Ok(out)
    }
}

/// Radio / automix: songs YouTube Music suggests after `video_id` (the seed itself is first).
pub fn radio(video_id: &str) -> Result<Vec<Track>, String> {
    next_panel(video_id, &format!("RDAMVM{video_id}"))
}

/// Continues a radio from its seed (`RDAMPL…` playlist radio, or a mix id) anchored on a song.
pub fn next_radio(seed: &str, video_id: &str) -> Result<Vec<Track>, String> {
    next_panel(video_id, seed)
}

/// Playlist radio for dynamic shuffle queue suggestions (port of Limusic's `playlist_suggestions`):
/// `RDAMPL<id>` for a playlist/album id, a mix id (`RD…`) as it is.
pub fn queue_suggestions(source: &str, anchor_video: &str) -> Result<Vec<Track>, String> {
    let id = source.strip_prefix("VL").unwrap_or(source).trim();
    if id.is_empty() {
        return Err("no playlist id for suggestions".into());
    }
    let radio = if id.starts_with("RD") { id.to_string() } else { format!("RDAMPL{id}") };
    next_panel(anchor_video, &radio)
}

/// Plain-text lyrics from YouTube Music itself (not time-synced).
pub fn lyrics(video_id: &str) -> Result<String, String> {
    let resp = call("next", "", json!({"videoId": video_id, "isAudioOnly": true}), false)?;
    let bid = find_all(&resp, "browseId")
        .into_iter()
        .filter_map(|v| v.as_str())
        .find(|s| s.starts_with("MPLYt"))
        .ok_or_else(|| "YouTube Music has no lyrics for this song.".to_string())?
        .to_string();
    let l = call("browse", "", json!({"browseId": bid}), false)?;
    let desc = find_all(&l, "musicDescriptionShelfRenderer")
        .into_iter()
        .next()
        .map(|s| text_at(s, "/description"))
        .unwrap_or_default();
    if desc.trim().is_empty() {
        Err("YouTube Music has no lyrics for this song.".into())
    } else {
        Ok(desc)
    }
}

// ---------------- public API: writing to the account ----------------

pub fn rate(video_id: &str, like: bool) -> Result<(), String> {
    let ep = if like { "like/like" } else { "like/removelike" };
    authed(|| call(ep, "", json!({"target": {"videoId": video_id}}), true)).map(|_| ())
}

/// Saves / removes an album (its OLAK5uy… playlist) or a playlist in the library.
pub fn save_playlist(playlist_id: &str, save: bool) -> Result<(), String> {
    let ep = if save { "like/like" } else { "like/removelike" };
    authed(|| call(ep, "", json!({"target": {"playlistId": playlist_id}}), true)).map(|_| ())
}

pub fn subscribe(channel_id: &str, on: bool) -> Result<(), String> {
    let ep = if on { "subscription/subscribe" } else { "subscription/unsubscribe" };
    authed(|| call(ep, "", json!({"channelIds": [channel_id]}), true)).map(|_| ())
}

fn edit_ok(resp: &Value) -> Result<(), String> {
    match resp.get("status").and_then(|s| s.as_str()) {
        Some("STATUS_SUCCEEDED") | None => Ok(()),
        Some(other) => Err(format!("YouTube Music refused the change ({other})")),
    }
}

pub fn create_playlist(title: &str, video_ids: &[String]) -> Result<String, String> {
    let r = authed(|| {
        call(
            "playlist/create",
            "",
            json!({"title": title, "description": "", "privacyStatus": "PRIVATE", "videoIds": video_ids}),
            true,
        )
    })?;
    r.get("playlistId")
        .and_then(|p| p.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "YouTube Music did not return a playlist id.".to_string())
}

pub fn playlist_add(playlist_id: &str, video_ids: &[String]) -> Result<(), String> {
    let actions: Vec<Value> = video_ids
        .iter()
        .map(|v| json!({"action": "ACTION_ADD_VIDEO", "addedVideoId": v, "dedupeOption": "DEDUPE_OPTION_SKIP"}))
        .collect();
    let r = authed(|| call("browse/edit_playlist", "", json!({"playlistId": playlist_id, "actions": actions.clone()}), true))?;
    edit_ok(&r)
}

pub fn playlist_remove(playlist_id: &str, video_id: &str, set_id: &str) -> Result<(), String> {
    if set_id.is_empty() {
        return Err("This row has no playlist handle - reload the playlist and try again.".into());
    }
    let actions = json!([{"action": "ACTION_REMOVE_VIDEO", "removedVideoId": video_id, "setVideoId": set_id}]);
    let r = authed(|| call("browse/edit_playlist", "", json!({"playlistId": playlist_id, "actions": actions.clone()}), true))?;
    edit_ok(&r)
}

#[allow(dead_code)] // Kept for playlist-management UI actions.
pub fn playlist_rename(playlist_id: &str, name: &str) -> Result<(), String> {
    let actions = json!([{"action": "ACTION_SET_PLAYLIST_NAME", "playlistName": name}]);
    let r = authed(|| call("browse/edit_playlist", "", json!({"playlistId": playlist_id, "actions": actions.clone()}), true))?;
    edit_ok(&r)
}

#[allow(dead_code)] // Kept for playlist-management UI actions.
pub fn playlist_delete(playlist_id: &str) -> Result<(), String> {
    authed(|| call("playlist/delete", "", json!({"playlistId": playlist_id}), true)).map(|_| ())
}
// ---------------- Song fetching: port of Limusic's orchestrator ----------------
//
// Limusic (`src-tauri/src/orchestrator.rs` `resolve`) resolves one song by asking YouTube's
// `/player` as a chain of official client identities (crates/innertube/clients.json), picking
// the best audio format, and validating the stream URL with the same headers mpv will send.
// Rustym ports that chain here:
//
//   * WEB_REMIX (Limusic's main client) and TVHTML5_SIMPLY need the player.js cipher /
//     n-transform and a BotGuard PoToken. Limusic runs those in a hidden WebKit webview and a V8
//     runtime, and skips a PoToken client when no token could be minted ("no PoToken, skipping").
//     Rustym has no cipher or PoToken runtime, so it skips those two clients the same way.
//   * VISIONOS is asked first (STREAM_FALLBACK_ORDER). When it refuses (4xx or not OK), its
//     stand-in VISIONOS_1_02 is asked in the same slot (`stand_in`).
//   * The format is picked with Limusic's `find_format`: original language track only, then
//     audio quality rank, channels, opus over mp4a, bitrate. Only direct URLs can be played.
//   * The URL is validated like Limusic's `validate_stream`: a ranged GET of the last 256 bytes
//     (HEAD when the length is unknown or the host is not YouTube's CDN). A URL YouTube cuts off
//     after the first MiB fails this probe and the chain moves on.
//   * The URL goes to mpv with the answering client's User-Agent.

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stream {
    pub url: String,
    pub user_agent: String,
    pub client: String,
    /// Seconds the URL stays valid (`streamingData.expiresInSeconds`, a string in the reply).
    pub expires_in: u64,
    pub itag: i64,
}

struct PlayerClient {
    key: &'static str,
    name: &'static str,
    version: &'static str,
    client_id: &'static str,
    user_agent: &'static str,
    os_name: &'static str,
    os_version: &'static str,
    device_make: &'static str,
    device_model: &'static str,
    use_web_po_tokens: bool,
}

/// Client identities copied from Limusic's `clients.json`.
const PLAYER_CLIENTS: &[PlayerClient] = &[
    PlayerClient {
        key: "WEB_REMIX",
        name: "WEB_REMIX",
        version: "1.20260213.01.00",
        client_id: "67",
        user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0",
        os_name: "",
        os_version: "",
        device_make: "",
        device_model: "",
        use_web_po_tokens: true,
    },
    PlayerClient {
        key: "VISIONOS",
        name: "VISIONOS",
        version: "0.1",
        client_id: "101",
        user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
        os_name: "visionOS",
        os_version: "1.3.21O771",
        device_make: "Apple",
        device_model: "RealityDevice14,1",
        use_web_po_tokens: false,
    },
    PlayerClient {
        key: "VISIONOS_1_02",
        name: "VISIONOS",
        version: "1.02",
        client_id: "101",
        user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
        os_name: "visionOS",
        os_version: "26.5.23O471",
        device_make: "Apple",
        device_model: "RealityDevice17,1",
        use_web_po_tokens: false,
    },
    PlayerClient {
        key: "TVHTML5_SIMPLY",
        name: "TVHTML5_SIMPLY",
        version: "1.0",
        client_id: "75",
        user_agent: "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/25.lts.30.1034943-gold (unlike Gecko), Unknown_TV_Unknown_0/Unknown (Unknown, Unknown)",
        os_name: "",
        os_version: "",
        device_make: "",
        device_model: "",
        use_web_po_tokens: true,
    },
];

/// Limusic's stream fallback order after the main client: direct-URL client first, then the
/// PoToken client (skipped here, as in Limusic when no token can be minted).
const STREAM_FALLBACK_ORDER: [&str; 2] = ["VISIONOS", "TVHTML5_SIMPLY"];

fn player_client(key: &str) -> Option<&'static PlayerClient> {
    PLAYER_CLIENTS.iter().find(|c| c.key == key)
}

/// The client asked in `key`'s slot when `key` refused: VISIONOS 1.02 stands in for 0.1.
fn stand_in(key: &str) -> Option<&'static str> {
    (key == "VISIONOS").then_some("VISIONOS_1_02")
}

/// A `/player` call error: an HTTP status (for Limusic's `player_refused` rule) or anything else.
enum PlayerError {
    Http(u16),
    Other(String),
}

impl std::fmt::Display for PlayerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlayerError::Http(code) => write!(f, "HTTP {code}"),
            PlayerError::Other(e) => write!(f, "{e}"),
        }
    }
}

fn status_of(resp: &Value) -> &str {
    resp.pointer("/playabilityStatus/status").and_then(Value::as_str).unwrap_or("")
}

/// Did `/player` refuse outright, so that the client's stand-in should be asked (Limusic's
/// `player_refused`)? A 4xx (VISIONOS 0.1's `400 Precondition check failed`) or an answer that is
/// not OK. A network failure says nothing about the client; a 429 would only add load.
fn player_refused(answer: &Result<Value, PlayerError>) -> bool {
    match answer {
        Ok(r) => status_of(r) != "OK",
        Err(PlayerError::Http(code)) => (400..500).contains(code) && *code != 429,
        Err(PlayerError::Other(_)) => false,
    }
}

/// Percent-decodes a URL-encoded string (the visitor ID reply ends with `%3D%3D`).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Asks YouTube for an anonymous visitor ID. Since late 2026 an anonymous `/player` call
/// without one gets `LOGIN_REQUIRED: Sign in to confirm you're not a bot` from every client
/// (VISIONOS, ANDROID_VR, TVHTML5), while the same call with a visitor ID returns OK and
/// direct URLs that play to the end.
fn fetch_visitor_data() -> Option<String> {
    let body = json!({
        "context": {"client": {"clientName": "WEB", "clientVersion": "2.20260708.00.00", "hl": "en", "gl": region()}}
    });
    let resp = agent()
        .post(&format!("{WWW}/youtubei/v1/visitor_id?prettyPrint=false"))
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .set("Origin", WWW)
        .set("Referer", "https://www.youtube.com/")
        .send_json(body)
        .ok()?;
    let v: Value = resp.into_json().ok()?;
    let raw = v.pointer("/responseContext/visitorData")?.as_str()?;
    let decoded = percent_decode(raw);
    (!decoded.is_empty()).then_some(decoded)
}

fn visitor_slot() -> &'static Mutex<Option<String>> {
    static VD: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    VD.get_or_init(|| Mutex::new(None))
}

/// The visitor ID for this process, fetched once on first use.
fn visitor_data() -> Option<String> {
    let mut g = visitor_slot().lock().unwrap_or_else(|p| p.into_inner());
    if g.is_none() {
        *g = fetch_visitor_data();
    }
    g.clone()
}

/// Drops the cached visitor ID, so the next call fetches a fresh one.
fn reset_visitor_data() {
    *visitor_slot().lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// One `/player` request as `c`, with the context Limusic's `InnerTube::player` builds
/// plus the visitor ID that anonymous playback now needs.
fn player_watch(c: &PlayerClient, video_id: &str) -> Result<Value, PlayerError> {
    let visitor = visitor_data();
    let mut client = json!({
        "clientName": c.name,
        "clientVersion": c.version,
        "hl": "en",
        "gl": region(),
    });
    if let Some(obj) = client.as_object_mut() {
        for (k, v) in [
            ("osName", c.os_name),
            ("osVersion", c.os_version),
            ("deviceMake", c.device_make),
            ("deviceModel", c.device_model),
        ] {
            if !v.is_empty() {
                obj.insert(k.to_string(), json!(v));
            }
        }
        if let Some(vd) = &visitor {
            obj.insert("visitorData".into(), json!(vd));
        }
    }
    let body = json!({
        "context": {
            "client": client,
            "request": {"internalExperimentFlags": [], "useSsl": true},
            "user": {"lockedSafetyMode": false}
        },
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let url = format!("{WWW}/youtubei/v1/player?prettyPrint=false");
    let mut req = agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .set("X-Goog-Api-Format-Version", "1")
        .set("X-Youtube-Client-Name", c.client_id)
        .set("X-Youtube-Client-Version", c.version)
        .set("X-Origin", WWW)
        .set("Referer", "https://www.youtube.com/")
        .set("User-Agent", c.user_agent)
        .set("Accept-Language", "en-US,en;q=0.9");
    if let Some(vd) = &visitor {
        req = req.set("X-Goog-Visitor-Id", vd);
    }
    match req.send_json(body) {
        Ok(resp) => resp.into_json::<Value>().map_err(|e| PlayerError::Other(format!("unreadable reply: {e}"))),
        Err(ureq::Error::Status(code, _)) => Err(PlayerError::Http(code)),
        Err(e) => Err(PlayerError::Other(format!("network error: {e}"))),
    }
}

/// `/player` as `key`, then as its stand-in when `key` refused (Limusic's `Orchestrator::player`).
fn ask_player<'a>(key: &'a str, video_id: &str) -> (&'a str, Result<Value, PlayerError>) {
    let Some(c) = player_client(key) else {
        return (key, Err(PlayerError::Other("unknown client".into())));
    };
    let answered = player_watch(c, video_id);
    if player_refused(&answered) {
        if let Some(sk) = stand_in(key) {
            if let Some(sc) = player_client(sk) {
                return (sk, player_watch(sc, video_id));
            }
        }
    }
    (key, answered)
}

/// One audio format from `streamingData` (Limusic's `Format`, reduced to what is read here).
#[derive(Clone)]
struct AudioFormat {
    itag: i64,
    mime: String,
    bitrate: i64,
    audio_quality: String,
    channels: i64,
    /// The video's own language track, not a dub (Limusic's `Format::is_original`).
    original: bool,
    url: Option<String>,
    ciphered: bool,
    content_length: Option<u64>,
}

/// Some clients send numeric fields as JSON strings. Accept both (Limusic's lenient parsers).
fn i64_lenient(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn parse_format(f: &Value) -> Option<AudioFormat> {
    let itag = i64_lenient(f.get("itag"))?;
    // Audio-only formats have no width (Limusic's Format::is_audio).
    if f.get("width").is_some_and(|w| !w.is_null()) {
        return None;
    }
    let mime = f.get("mimeType").and_then(Value::as_str).unwrap_or("").to_string();
    let original = match f.get("audioTrack") {
        None | Some(Value::Null) => true,
        Some(t) => {
            t.get("isAutoDubbed").and_then(Value::as_bool) != Some(true)
                && t.get("audioIsDefault").and_then(Value::as_bool) == Some(true)
        }
    };
    let ciphered = f.get("signatureCipher").is_some_and(|v| !v.is_null())
        || f.get("cipher").is_some_and(|v| !v.is_null());
    let url = f.get("url").and_then(Value::as_str).filter(|u| u.starts_with("http")).map(str::to_string);
    let content_length = match f.get("contentLength") {
        Some(Value::String(s)) => s.parse::<u64>().ok(),
        Some(Value::Number(n)) => n.as_u64(),
        _ => None,
    }
    .filter(|n| *n > 0);
    Some(AudioFormat {
        itag,
        mime,
        bitrate: i64_lenient(f.get("bitrate")).unwrap_or(0),
        audio_quality: f.get("audioQuality").and_then(Value::as_str).unwrap_or("").to_string(),
        channels: f.get("audioChannels").and_then(Value::as_i64).unwrap_or(2),
        original,
        url,
        ciphered,
        content_length,
    })
}

fn quality_rank(f: &AudioFormat) -> u8 {
    match f.audio_quality.as_str() {
        "AUDIO_QUALITY_HIGH" => 3,
        "AUDIO_QUALITY_MEDIUM" => 2,
        "AUDIO_QUALITY_LOW" => 1,
        _ => 0,
    }
}

fn codec_score(f: &AudioFormat) -> u8 {
    if f.mime.contains("opus") {
        2
    } else if f.mime.contains("mp4a") {
        1
    } else {
        0
    }
}

/// Best audio format, a port of Limusic's `find_format` with the HIGH/auto quality preference
/// (Rustym has no low-quality setting): adaptive audio formats first, the progressive `formats`
/// only when there is no adaptive audio (RSS podcast enclosures). Dubs are dropped when the
/// original language is present. Order: quality rank, channels, codec, bitrate.
fn find_audio_format(streaming: &Value) -> Option<AudioFormat> {
    let list = |key: &str| -> Vec<Value> {
        streaming.get(key).and_then(Value::as_array).cloned().unwrap_or_default()
    };
    let mut audio: Vec<AudioFormat> = list("adaptiveFormats").iter().filter_map(parse_format).collect();
    if audio.is_empty() {
        audio = list("formats").iter().filter_map(parse_format).collect();
    }
    if audio.is_empty() {
        return None;
    }
    let original: Vec<AudioFormat> = audio.iter().filter(|f| f.original).cloned().collect();
    let pool = if original.is_empty() { audio } else { original };
    pool.into_iter().max_by_key(|f| (quality_rank(f), f.channels, codec_score(f), f.bitrate))
}

/// True for a URL served by YouTube's stream CDN (`*.googlevideo.com` or `*.c.youtube.com`),
/// the hosts where the ranged tail probe applies (Limusic's `is_youtube_stream`).
fn is_youtube_stream(url: &str) -> bool {
    let host = url
        .split("://")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .and_then(|h| h.rsplit('@').next())
        .and_then(|h| h.split(':').next())
        .unwrap_or("")
        .to_lowercase();
    host.ends_with(".googlevideo.com") || host.ends_with(".c.youtube.com")
}

/// Will googlevideo serve this URL to the end? Limusic's `validate_stream`: a ranged GET of the
/// last 256 bytes (the request shape that catches URLs cut off after the first MiB), with the
/// same User-Agent mpv will send; a plain HEAD when there is no length to aim at.
fn validate_stream(url: &str, user_agent: &str, content_length: Option<u64>) -> bool {
    let tail = content_length.filter(|n| *n > 0).filter(|_| is_youtube_stream(url));
    let req = match tail {
        Some(len) => agent()
            .get(url)
            .timeout(Duration::from_secs(10))
            .set("Range", &format!("bytes={}-{}", len.saturating_sub(256), len - 1))
            .set("Accept-Encoding", "identity")
            .set("User-Agent", user_agent),
        None => agent().head(url).timeout(Duration::from_secs(10)).set("User-Agent", user_agent),
    };
    match req.call() {
        Ok(resp) => (200..300).contains(&resp.status()),
        _ => false,
    }
}

/// Seconds the resolved URL stays valid (`streamingData.expiresInSeconds`, string or number).
fn expires_in_seconds(streaming: &Value) -> u64 {
    i64_lenient(streaming.get("expiresInSeconds")).unwrap_or(0).max(0) as u64
}

/// Resolves a song to a playable audio URL with Limusic's orchestrator chain: `VISIONOS` (its
/// stand-in `VISIONOS_1_02` when it refuses), format pick, direct URL, validation. The error
/// lists what every tried client said. If every client asks to sign in, the cached visitor ID
/// may be stale: drop it and try the chain once more with a fresh one.
pub fn resolve_stream(video_id: &str) -> Result<Stream, String> {
    match try_resolve_stream(video_id) {
        Ok(s) => Ok(s),
        Err(first) if first.contains("Sign in to confirm") || first.contains("LOGIN_REQUIRED") => {
            reset_visitor_data();
            try_resolve_stream(video_id)
        }
        Err(e) => Err(e),
    }
}

fn try_resolve_stream(video_id: &str) -> Result<Stream, String> {
    let mut errors: Vec<String> = Vec::new();
    for key in STREAM_FALLBACK_ORDER {
        let Some(client) = player_client(key) else { continue };
        // A PoToken client without a token is a guaranteed UNPLAYABLE in Limusic too.
        if client.use_web_po_tokens {
            errors.push(format!("{key}: needs a PoToken"));
            continue;
        }
        let (used_key, answered) = ask_player(key, video_id);
        let Some(used) = player_client(used_key) else { continue };
        let resp = match answered {
            Ok(r) => r,
            Err(e) => {
                errors.push(format!("{used_key}: {e}"));
                continue;
            }
        };
        let status = status_of(&resp);
        if status != "OK" {
            let why = resp.pointer("/playabilityStatus/reason").and_then(Value::as_str).unwrap_or("");
            errors.push(format!("{used_key}: {}.", format!("{status} {why}").trim()));
            continue;
        }
        // A live broadcast is an HLS playlist in Limusic; Rustym plays recordings only.
        if resp.pointer("/videoDetails/isLive").and_then(Value::as_bool) == Some(true) {
            errors.push(format!("{used_key}: live broadcast"));
            continue;
        }
        let Some(streaming) = resp.get("streamingData") else {
            errors.push(format!("{used_key}: no streaming data"));
            continue;
        };
        let Some(format) = find_audio_format(streaming) else {
            errors.push(format!("{used_key}: no audio format"));
            continue;
        };
        let Some(url) = format.url.clone().filter(|_| !format.ciphered) else {
            errors.push(format!("{used_key}: no direct URL (ciphering unavailable)"));
            continue;
        };
        if !validate_stream(&url, used.user_agent, format.content_length) {
            errors.push(format!("{used_key}: stream failed validation"));
            continue;
        }
        return Ok(Stream {
            url,
            user_agent: used.user_agent.to_string(),
            client: used_key.to_string(),
            expires_in: expires_in_seconds(streaming),
            itag: format.itag,
        });
    }
    Err(format!(
        "no client could resolve a playable stream for {video_id}; WEB_REMIX skipped (needs cipher + PoToken); {}",
        errors.join("; ")
    ))
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    /// The tests pass the `streamingData` object itself.
    fn streaming(v: Value) -> Value {
        v
    }

    #[test]
    fn picks_the_best_high_quality_audio_format() {
        let sd = streaming(json!({"adaptiveFormats": [
            {"itag": 140, "mimeType": "audio/mp4", "bitrate": 130000, "audioQuality": "AUDIO_QUALITY_MEDIUM", "url": "https://a/m4a"},
            {"itag": 251, "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000, "audioQuality": "AUDIO_QUALITY_HIGH", "url": "https://a/opus"},
            {"itag": 251, "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 150000, "audioQuality": "AUDIO_QUALITY_HIGH", "signatureCipher": "s=x"},
            {"itag": 137, "mimeType": "video/mp4", "bitrate": 2000000, "width": 1920, "url": "https://a/video"}
        ]}));
        // The H264 video format is not a candidate; the ciphered one would have no direct URL.
        let f = find_audio_format(&sd).unwrap();
        assert_eq!((f.itag, f.url.as_deref(), f.ciphered), (251, Some("https://a/opus"), false));
        let only_ciphered = streaming(json!({"adaptiveFormats": [
            {"itag": 251, "mimeType": "audio/webm", "bitrate": 160000, "audioQuality": "AUDIO_QUALITY_HIGH", "signatureCipher": "s=x"}
        ]}));
        let f = find_audio_format(&only_ciphered).unwrap();
        assert_eq!(f.url, None);
        assert!(f.ciphered);
    }

    #[test]
    fn find_format_keeps_the_original_language() {
        let sd = streaming(json!({"adaptiveFormats": [
            {"itag": 251, "url": "https://x/hi", "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 150000, "audioQuality": "AUDIO_QUALITY_MEDIUM",
             "audioTrack": {"displayName": "Hindi", "id": "hi.3"}},
            {"itag": 251, "url": "https://x/en", "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 140000, "audioQuality": "AUDIO_QUALITY_MEDIUM",
             "audioTrack": {"displayName": "English original", "id": "en.4", "audioIsDefault": true, "isAutoDubbed": false}},
            {"itag": 249, "url": "https://x/es", "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 90000, "audioQuality": "AUDIO_QUALITY_LOW",
             "audioTrack": {"displayName": "Spanish", "id": "es.3", "audioIsDefault": false, "isAutoDubbed": true}}
        ]}));
        assert_eq!(find_audio_format(&sd).unwrap().url.as_deref(), Some("https://x/en"));
    }

    #[test]
    fn find_format_falls_back_to_a_progressive_rss_enclosure() {
        let sd = streaming(json!({"expiresInSeconds": "21540", "formats": [
            {"itag": 15, "url": "https://www.podtrac.com/pts/redirect.mp3/x.mp3", "mimeType": "audio/mpeg",
             "contentLength": "0", "audioTrack": {"displayName": "Ep. 079", "audioIsDefault": true}}
        ]}));
        let f = find_audio_format(&sd).unwrap();
        assert_eq!(f.itag, 15);
        assert_eq!(f.content_length, None, "a zero length is no length");
        assert_eq!(expires_in_seconds(&json!({"expiresInSeconds": "21540"})), 21540);
    }

    #[test]
    fn youtube_stream_hosts_are_recognized() {
        assert!(is_youtube_stream("https://rr5---sn-abc.googlevideo.com/videoplayback?n=x"));
        assert!(is_youtube_stream("https://rr2---sn-2onja5-5i.c.youtube.com/videoplayback?n=x"));
        assert!(!is_youtube_stream("https://www.podtrac.com/pts/redirect.mp3/x.mp3"));
        assert!(!is_youtube_stream("https://evil.com/rr2---sn-x.c.youtube.com/videoplayback"));
        assert!(!is_youtube_stream("/home/me/song.flac"));
    }

    #[test]
    fn visitor_id_is_percent_decoded() {
        assert_eq!(percent_decode("CgtrM1RDLWFXZWtzdyjymaLZBjIKCgJJThIEGgAgKg%3D%3D"), "CgtrM1RDLWFXZWtzdyjymaLZBjIKCgJJThIEGgAgKg==");
        assert_eq!(percent_decode("plain-id"), "plain-id");
        assert_eq!(percent_decode("bad%zz%"), "bad%zz%");
    }

    #[test]
    fn client_refusals_invoke_the_stand_in_rule() {
        let not_ok = Ok(json!({"playabilityStatus": {"status": "UNPLAYABLE"}}));
        assert!(player_refused(&not_ok));
        assert!(player_refused(&Err(PlayerError::Http(400))));
        assert!(!player_refused(&Err(PlayerError::Http(429))));
        assert!(!player_refused(&Err(PlayerError::Http(500))));
        assert!(!player_refused(&Err(PlayerError::Other("timeout".into()))));
        assert!(!player_refused(&Ok(json!({"playabilityStatus": {"status": "OK"}}))));
        assert_eq!(stand_in("VISIONOS"), Some("VISIONOS_1_02"));
        assert_eq!(stand_in("TVHTML5_SIMPLY"), None);
    }

    #[test]
    #[ignore] // hits YouTube's live API
    fn live_resolve_stream_returns_a_playable_url() {
        let s = resolve_stream("dQw4w9WgXcQ").expect("stream");
        eprintln!("resolved by {} itag {} expires in {}s", s.client, s.itag, s.expires_in);
        assert!(s.url.starts_with("http"));
        assert!(!s.client.is_empty());
        assert!(s.expires_in > 0);
    }

    #[test]
    #[ignore] // hits YouTube's live API
    fn live_home_shelves_parse() {
        let shelves = home().expect("home");
        assert!(!shelves.is_empty());
        let songs: usize = shelves.iter().map(|s| s.tracks.len()).sum();
        let cards: usize = shelves.iter().map(|s| s.cards.len()).sum();
        eprintln!("home: {} shelves, {cards} cards, {songs} songs", shelves.len());
        for s in shelves.iter().take(12) {
            eprintln!("  {}: {} cards, {} songs", s.title, s.cards.len(), s.tracks.len());
        }
        assert!(cards + songs > 0);
    }

    #[test]
    #[ignore] // hits YouTube's live API
    fn live_queue_suggestions_for_a_home_playlist() {
        let shelves = home().expect("home");
        for s in &shelves {
            for c in &s.cards {
                for id in [c.id.clone(), format!("VL{}", c.id)] {
                    let Ok(d) = playlist(&id) else { continue };
                    if d.tracks.len() < 2 || d.playlist_id.is_empty() {
                        continue;
                    }
                    let anchor = d.tracks[1].id.clone();
                    let v = queue_suggestions(&d.playlist_id, &anchor).expect("suggestions");
                    eprintln!("suggestions for {} ({} tracks, anchor {}): {} songs", d.playlist_id, d.tracks.len(), anchor, v.len());
                    assert!(!v.is_empty());
                    return;
                }
            }
        }
        panic!("no playlist card on the home page");
    }

    #[test]
    #[ignore] // hits YouTube's live API
    fn live_next_radio_answers() {
        let v = next_radio("RDAMVMdQw4w9WgXcQ", "dQw4w9WgXcQ").expect("radio");
        eprintln!("radio: {} songs", v.len());
        assert!(v.len() > 1);
    }
}
