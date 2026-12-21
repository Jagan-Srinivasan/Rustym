//! Everything that is not drawing: data types, config, yt-dlp, mpv engine thread,
//! audio visualiser capture, tray icon, window lifecycle (close-to-tray), single-instance + CLI control.

use serde::{Deserialize, Serialize};
use rand::seq::SliceRandom;
use serde_json::Value;
use rsmpv::Mpv;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

#[cfg(unix)]
use std::os::unix::{
    fs::{MetadataExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};

/// Path of mpv's IPC socket. Lives in the per-user runtime dir (/run/user/UID) where available,
/// so two users on one machine do not collide and other users cannot connect to it.
#[cfg(unix)]
pub fn sock() -> String {
    if let Ok(d) = std::env::var("XDG_RUNTIME_DIR") {
        if !d.is_empty() {
            return format!("{d}/rustym-mpv.sock");
        }
    }
    let uid = std::fs::metadata(config_dir()).map(|m| m.uid()).unwrap_or(0);
    format!("/tmp/rustym-mpv-{uid}.sock")
}

#[cfg(not(unix))]
pub fn sock() -> String {
    String::new()
}
pub const BANDS: usize = 48;

static PAREC_PID: AtomicU32 = AtomicU32::new(0);

/// True once the tray icon has been registered.
pub static TRAY_UP: AtomicBool = AtomicBool::new(false);

/// Path of the single-instance / remote-control socket. Prefers the per-user runtime dir.
#[cfg(unix)]
pub fn lock_path() -> PathBuf {
    if let Ok(d) = std::env::var("XDG_RUNTIME_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d).join("rustym-instance.sock");
        }
    }
    let uid = std::fs::metadata(config_dir()).map(|m| m.uid()).unwrap_or(0);
    PathBuf::from(format!("/tmp/rustym-instance-{uid}.sock"))
}

#[cfg(not(unix))]
pub fn lock_path() -> PathBuf {
    std::env::temp_dir().join("rustym-instance.sock")
}

/// Stops the visualiser's audio capture (the window process calls this when it closes).
pub fn stop_viz() {
    let pid = PAREC_PID.swap(0, SeqCst);
    #[cfg(unix)]
    if pid != 0 {
        let _ = Command::new("kill").arg(pid.to_string()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    #[cfg(not(unix))]
    let _ = pid;
}

/// HWND of the main window on Windows, used by the media-control (SMTC) hook.
#[cfg(windows)]
static MAIN_HWND: std::sync::atomic::AtomicPtr<std::ffi::c_void> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

#[cfg(windows)]
pub fn set_hwnd(h: *mut std::ffi::c_void) {
    MAIN_HWND.store(h, SeqCst);
}

#[cfg(windows)]
pub fn hwnd() -> *mut std::ffi::c_void {
    MAIN_HWND.load(SeqCst)
}

/// Stops helper processes and removes sockets. Only the background process (the one that owns
/// the engine) calls this, because it removes mpv's and the control socket. Safe to call twice.
pub fn cleanup() {
    stop_viz();
    let _ = std::fs::remove_file(sock());
    let _ = std::fs::remove_file(lock_path());
}

pub type Repaint = Arc<dyn Fn() + Send + Sync>;

// ---------------- data ----------------

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub dur: Option<f64>,
    pub album: String,
    /// YouTube Music browse ids, for "go to artist / album".
    pub artist_id: String,
    pub album_id: String,
    /// Handle needed to remove this row from a YouTube playlist.
    pub set_id: String,
    /// Path of a local file (empty for YouTube tracks).
    pub local: String,
    /// Thumbnail URL (YouTube/Google image URL, or empty -> derived from id).
    #[serde(default)]
    pub thumb: String,
    /// Added by dynamic shuffle from the queue's playlist radio (not one of the playlist's own rows).
    #[serde(default)]
    pub suggested: bool,
    /// Added by autoplay radio behind the end of the queue.
    #[serde(default)]
    pub autoplay: bool,
}

impl Track {
    /// Best available thumbnail source: the stored URL, or the video id.
    pub fn thumb_src(&self) -> &str {
        if self.thumb.is_empty() { &self.id } else { &self.thumb }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RemotePl {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: usize,
    /// Unused since sign-in moved into the app; kept so old config files still load.
    pub browser: String,
    /// Google account name / avatar URL shown in the app (fetched after sign-in).
    pub account_name: String,
    pub account_photo: String,
    pub volume: f32,
    pub viz: usize,
    /// Show the audio visualiser on the Now Playing page.
    pub show_visualiser: bool,
    /// UI zoom percentage (80–125).
    pub ui_scale: f32,
    /// True once the user picks a scale by hand; false = follow the display DPI.
    pub ui_scale_custom: bool,
    /// Use tighter spacing throughout the interface.
    pub compact_mode: bool,
    /// Automatically show lyrics when Rustym starts; the Lyrics toggle updates this preference.
    pub auto_show_lyrics: bool,
    pub signed_in: bool,
    /// Keep running (tray) when the window is closed. Off by default: closing the window quits.
    pub background: bool,
    /// Open the player window minimised on launch.
    pub start_minimised: bool,
    /// Launch Rustym automatically when the desktop session starts.
    pub start_at_login: bool,
    pub playlists: Vec<Playlist>,
    pub recent: Vec<Track>,
    /// Page shown when Rustym starts: 0 Home, 1 Search, 2 Liked songs.
    pub start_view: u8,
    /// Last search queries, offered as one-tap chips on the Search page.
    pub recent_queries: Vec<String>,
    pub trending: Vec<Track>,
    pub remote: Vec<RemotePl>,
    pub fx: Fx,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub autoplay: bool,
    /// Lyrics clock offset in milliseconds (positive = lyrics appear earlier).
    pub lyrics_offset: i32,
    pub local_dirs: Vec<String>,
    /// Show the song name only, without YouTube video title noise.
    #[serde(default = "default_true")]
    pub clean_titles: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Config {
            theme: 2, // Emerald (green)
            browser: String::new(),
            account_name: String::new(),
            account_photo: String::new(),
            volume: 80.0,
            viz: 0,
            show_visualiser: true,
            ui_scale: 100.0,
            ui_scale_custom: false,
            compact_mode: false,
            auto_show_lyrics: false,
            signed_in: false,
            background: false,
            start_minimised: false,
            start_at_login: false,
            playlists: vec![],
            recent: vec![],
            start_view: 0,
            recent_queries: vec![],
            trending: vec![],
            remote: vec![],
            fx: Fx::default(),
            shuffle: false,
            repeat: Repeat::Off,
            autoplay: true,
            lyrics_offset: 0,
            local_dirs: vec!["~/Music".to_string()],
            clean_titles: true,
        }
    }
}

/// The user's home folder (HOME on Unix, USERPROFILE on Windows).
pub fn home_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
    }
}

/// Settings, cookies, caches and logs: `~/.config/rustym` on Unix, `%APPDATA%\rustym` on Windows.
pub fn config_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"));
    #[cfg(not(windows))]
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    let d = base.join("rustym");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Folder with the tool copies Rustym manages itself (yt-dlp / deno downloads).
/// Windows: `%APPDATA%\rustym\bin`; Unix: `~/.local/bin`.
pub fn managed_bin_dir() -> PathBuf {
    #[cfg(windows)]
    {
        config_dir().join("bin")
    }
    #[cfg(not(windows))]
    {
        home_dir().join(".local/bin")
    }
}

/// Appends `.exe` on Windows so child tools are found by their base name.
pub fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

impl Config {
    pub fn load() -> Self {
        let c: Config = std::fs::read_to_string(config_dir().join("config.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        c
    }
    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(config_dir().join("config.json"), s);
        }
    }
}

// ---------------- liked-songs cache (opens the Liked page instantly, works offline) ----------------

fn liked_cache_path() -> PathBuf {
    config_dir().join("liked_cache.json")
}

/// Liked songs saved by the last successful fetch (empty when there is no cache yet).
pub fn liked_cache_load() -> Vec<Track> {
    std::fs::read_to_string(liked_cache_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Replaces the cache. Written to a temp file first so a crash never leaves a half-written list.
pub fn liked_cache_save(t: &[Track]) {
    if let Ok(s) = serde_json::to_string(t) {
        let p = liked_cache_path();
        let tmp = config_dir().join("liked_cache.json.tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

pub fn liked_cache_clear() {
    let _ = std::fs::remove_file(liked_cache_path());
}

/// Keeps the cache in step with a like / unlike done inside Rustym.
pub fn liked_cache_toggle(t: &Track, like: bool) {
    let mut v = liked_cache_load();
    if v.is_empty() {
        return; // no cache yet: the next fetch creates it
    }
    v.retain(|x| x.id != t.id);
    if like {
        v.insert(0, t.clone());
    }
    liked_cache_save(&v);
}

// ---------------- debug log + diagnostics ----------------

/// One line in the in-app Logs page. level: 0 info, 1 warning, 2 error.
#[derive(Clone)]
pub struct LogEntry {
    pub t: String,
    pub level: u8,
    pub src: String,
    pub msg: String,
}

/// One diagnostic result. sev: 0 ok, 1 warning, 2 problem.
#[derive(Clone)]
pub struct Check {
    pub name: String,
    pub sev: u8,
    pub detail: String,
    pub fix: String,
}

static LOGS: Mutex<Vec<LogEntry>> = Mutex::new(Vec::new());
static HEALTH: Mutex<Vec<Check>> = Mutex::new(Vec::new());
static HEALTH_BUSY: AtomicBool = AtomicBool::new(false);

pub fn tz_offset() -> i64 {
    static TZ: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *TZ.get_or_init(|| {
        #[cfg(windows)]
        let s = {
            // quiet(): no black console window flashes at startup.
            let mut c = Command::new("powershell");
            quiet(&mut c);
            c.args(["-NoProfile", "-Command", "(Get-Date).ToString('zzz')"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().replace(':', "").to_string())
                .unwrap_or_default()
        };
        #[cfg(not(windows))]
        let s = Command::new("date")
            .arg("+%z")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if s.len() == 5 && s.is_ascii() {
            let sign = if s.starts_with('-') { -1 } else { 1 };
            let h: i64 = s[1..3].parse().unwrap_or(0);
            let m: i64 = s[3..5].parse().unwrap_or(0);
            sign * (h * 3600 + m * 60)
        } else {
            0
        }
    })
}

/// Default interface zoom for a display scale (1.5 = Windows 150% scaling).
/// High-DPI displays already draw the UI larger, so Rustym starts smaller there.
pub fn auto_ui_scale(native_scale: f32) -> f32 {
    if native_scale >= 1.45 {
        80.0
    } else if native_scale >= 1.2 {
        90.0
    } else {
        100.0
    }
}

/// Local hour (0-23) for the time-of-day greeting.
pub fn local_hour() -> u32 {
    #[cfg(windows)]
    let out = {
        let mut c = Command::new("powershell");
        quiet(&mut c);
        c.args(["-NoProfile", "-Command", "(Get-Date).Hour"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
    };
    #[cfg(not(windows))]
    let out = Command::new("date").arg("+%H").stdout(Stdio::piped()).stderr(Stdio::null()).output();
    out.ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u32>().ok())
        .unwrap_or(12)
}

fn stamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + tz_offset();
    let s = now.rem_euclid(86400);
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// Records an event for the Logs page and appends it to ~/.config/rustym/debug.log.
/// level: 0 info, 1 warning, 2 error.
pub fn log(level: u8, src: &str, msg: impl AsRef<str>) {
    let mut m = msg.as_ref().trim().to_string();
    if m.chars().count() > 2500 {
        m = m.chars().take(2500).collect::<String>() + " …(cut)";
    }
    let e = LogEntry { t: stamp(), level: level.min(2), src: src.to_string(), msg: m };
    let path = config_dir().join("debug.log");
    if std::fs::metadata(&path).map(|m| m.len() > 600_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(
            f,
            "{} {:5} [{}] {}",
            e.t,
            ["INFO", "WARN", "ERROR"][e.level as usize],
            e.src,
            e.msg.replace('\n', " | ")
        );
    }
    let mut v = LOGS.lock().unwrap_or_else(|p| p.into_inner());
    v.push(e);
    if v.len() > 1500 {
        let n = v.len() - 1500;
        v.drain(0..n);
    }
}

pub fn logs_snapshot() -> Vec<LogEntry> {
    LOGS.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

pub fn logs_clear() {
    LOGS.lock().unwrap_or_else(|p| p.into_inner()).clear();
    let _ = std::fs::remove_file(config_dir().join("debug.log"));
}

pub fn logs_as_text() -> String {
    let mut out = format!("Rustym {} debug report\n", env!("CARGO_PKG_VERSION"));
    for c in health_snapshot() {
        out += &format!("[check {}] {}: {}{}\n", ["ok", "warn", "PROBLEM"][c.sev.min(2) as usize], c.name, c.detail, if c.fix.is_empty() { String::new() } else { format!("  -> fix: {}", c.fix) });
    }
    out += "\n";
    for e in logs_snapshot() {
        out += &format!("{} {:5} [{}] {}\n", e.t, ["INFO", "WARN", "ERROR"][e.level as usize], e.src, e.msg);
    }
    out
}

pub fn health_snapshot() -> Vec<Check> {
    HEALTH.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

pub fn health_busy() -> bool {
    HEALTH_BUSY.load(SeqCst)
}

/// The last lines of mpv's own output from the most recent play attempt.
pub fn mpv_log_tail(n: usize) -> String {
    let t = std::fs::read_to_string(config_dir().join("mpv.log")).unwrap_or_default();
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = lines.len().saturating_sub(n);
    lines[from..].join("\n")
}

fn install_mpv() -> String {
    crate::distro::install_hint(&[crate::distro::Pkg::Mpv])
}
fn install_ytdlp() -> String {
    crate::distro::install_hint(&[crate::distro::Pkg::YtDlp])
}
fn install_deno() -> String {
    crate::distro::install_hint(&[crate::distro::Pkg::Deno])
}

// ---------------- managed yt-dlp + deno (bundle + in-app updater) ----------------
//
// Packages carry current copies of yt-dlp and deno in /usr/lib/rustym/ (see
// .github/workflows/build.yml); extend_path() in main.rs puts them, and the
// user-updated copies in ~/.local/bin, at the FRONT of PATH so every child
// process - mpv's ytdl_hook included - uses them instead of the distro's
// often years-old yt-dlp.

#[cfg(windows)]
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
#[cfg(not(windows))]
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";
#[cfg(windows)]
const DENO_URL: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
#[cfg(not(windows))]
const DENO_URL: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip";

/// Path of a program on PATH (like `command -v` on Unix, `where` on Windows).
fn which_cmd(name: &str) -> Option<String> {
    #[cfg(windows)]
    let res = run_cmd("where", &[&exe_name(name)]);
    #[cfg(not(windows))]
    let res = run_cmd("sh", &["-c", &format!("command -v {name}")]);
    res.ok()
        .filter(|(ok, _)| *ok)
        .map(|(_, t)| t.lines().next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
}

/// "mpv v0.42.0 Copyright (c) ..." -> "mpv v0.42.0"; "deno 2.9.8 (stable, ...)" -> "deno 2.9.8".
fn first_version(t: &str) -> String {
    let mut v = t.lines().next().unwrap_or("").to_string();
    if let Some(i) = v.find("Copyright") {
        v.truncate(i);
    }
    if let Some(i) = v.find('(') {
        v.truncate(i);
    }
    v.trim().to_string()
}

/// One row of the Settings > Dependencies card: (name, version line, path, missing).
pub type DepRow = (&'static str, String, String, bool);

/// Versions of the runtime dependencies, for the Settings page. Runs four
/// short processes; cheap enough to call when the Settings view is entered.
pub fn dep_report() -> Vec<DepRow> {
    let mut out = Vec::new();
    for (name, arg) in [
        ("yt-dlp", "--version"),
        ("deno", "--version"),
        ("mpv", "--version"),
        ("ffmpeg", "-version"),
    ] {
        let path = which_cmd(name).unwrap_or_default();
        let (missing, version) = match run_cmd(name, &[arg]) {
            Ok((true, t)) => (false, first_version(&t)),
            Ok((false, t)) => (true, t.lines().next().unwrap_or("").trim().to_string()),
            Err(_) => (true, String::new()),
        };
        out.push((name, version, path, missing));
    }
    out
}

/// Downloads the newest yt-dlp and deno releases into ~/.local/bin, where they
/// shadow the system copies (extend_path() gives ~/.local/bin priority).
/// Needs no root and works the same on every distro. Returns a report for the UI.
pub fn update_runtime_deps() -> String {
    let bin = managed_bin_dir();
    if let Err(e) = std::fs::create_dir_all(&bin) {
        return format!("cannot create {}: {e}", bin.display());
    }
    let mut out: Vec<String> = Vec::new();

    // ---- yt-dlp (single self-contained binary for this OS) ----
    let tmp = bin.join(".yt-dlp.dl");
    let _ = std::fs::remove_file(&tmp);
    match http_download(YTDLP_URL, &tmp) {
        Ok(()) => {
            let dst = bin.join(exe_name("yt-dlp"));
            if let Err(e) = std::fs::rename(&tmp, &dst).map_err(|e| e.to_string()).and_then(|_| set_exec(&dst)) {
                out.push(format!("yt-dlp install failed: {e}"));
            } else {
                match run_cmd(dst.to_str().unwrap_or("yt-dlp"), &["--version"]) {
                    Ok((true, t)) => out.push(format!("yt-dlp {} installed to {}", t.trim(), dst.display())),
                    Ok((false, t)) => out.push(format!("yt-dlp installed but does not run: {}", t.trim())),
                    Err(e) => out.push(format!("yt-dlp installed but cannot run it: {e}")),
                }
            }
        }
        Err(e) => out.push(format!("yt-dlp update failed: {e}")),
    }

    // ---- deno (zip archive holding one binary) ----
    let zip = bin.join(".deno.zip");
    let _ = std::fs::remove_file(&zip);
    let stage = bin.join(".deno-unpack");
    let _ = std::fs::remove_dir_all(&stage);
    match http_download(DENO_URL, &zip) {
        Ok(()) => {
            #[cfg(windows)]
            let extracted = {
                let z = zip.to_string_lossy().to_string();
                let st = stage.to_string_lossy().to_string();
                run_cmd("tar", &["-xf", &z, "-C", &st]).map(|(ok, _)| ok).unwrap_or(false)
                    || run_cmd(
                        "powershell",
                        &[
                            "-NoProfile",
                            "-Command",
                            &format!("Expand-Archive -LiteralPath '{z}' -DestinationPath '{st}' -Force"),
                        ],
                    )
                    .map(|(ok, _)| ok)
                    .unwrap_or(false)
            };
            #[cfg(not(windows))]
            let extracted = run_cmd("unzip", &["-o", zip.to_str().unwrap_or(""), "-d", stage.to_str().unwrap_or("")])
                .map(|(ok, _)| ok)
                .unwrap_or(false)
                || run_cmd(
                    "python3",
                    &["-c", &format!("import zipfile;zipfile.ZipFile({zip:?}).extractall({stage:?})")],
                )
                .map(|(ok, _)| ok)
                .unwrap_or(false);
            if extracted {
                if let Some(b) = find_file(&stage, &exe_name("deno")) {
                    let dst = bin.join(exe_name("deno"));
                    let moved = std::fs::rename(&b, &dst)
                        .or_else(|_| std::fs::copy(&b, &dst).map(|_| ()))
                        .map_err(|e| e.to_string())
                        .and_then(|_| set_exec(&dst));
                    match moved {
                        Ok(()) => match run_cmd(dst.to_str().unwrap_or("deno"), &["--version"]) {
                            Ok((true, t)) => {
                                let v = t.trim().strip_prefix("deno ").unwrap_or(t.trim());
                                out.push(format!("deno {v} installed to {}", dst.display()))
                            }
                            Ok((false, t)) => out.push(format!("deno installed but does not run: {}", t.trim())),
                            Err(e) => out.push(format!("deno installed but cannot run it: {e}")),
                        },
                        Err(e) => out.push(format!("deno install failed: {e}")),
                    }
                } else {
                    out.push("deno zip did not contain the deno binary".into());
                }
            } else {
                out.push("could not extract deno.zip - install unzip or python3".into());
            }
        }
        Err(e) => out.push(format!("deno update failed: {e}")),
    }
    let _ = std::fs::remove_dir_all(&stage);
    let _ = std::fs::remove_file(&zip);
    let _ = std::fs::remove_file(&tmp);

    out.push("Restart Rustym so the running mpv picks the new copies up.".into());
    out.join("\n")
}

/// Streams a URL into a file (GitHub releases redirect; ureq follows).
fn http_download(url: &str, dest: &PathBuf) -> Result<(), String> {
    let resp = ureq::get(url).call().map_err(|e| e.to_string())?;
    let mut f = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut reader = resp.into_reader().take(1024 * 1024 * 1024);
    std::io::copy(&mut reader, &mut f).map_err(|e| e.to_string())?;
    f.sync_all().ok();
    Ok(())
}

#[cfg(unix)]
fn set_exec(p: &PathBuf) -> Result<(), String> {
    let mut perms = std::fs::metadata(p).map_err(|e| e.to_string())?.permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(p, perms).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn set_exec(_p: &PathBuf) -> Result<(), String> {
    Ok(())
}

/// Finds a file called `name` up to two directory levels deep.
fn find_file(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file() && p.file_name().map(|f| f == name).unwrap_or(false) {
            return Some(p);
        }
    }
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        if e.path().is_dir() {
            if let Some(found) = find_file(&e.path(), name) {
                return Some(found);
            }
        }
    }
    None
}

/// Windows: do not open a console window for a child tool (the app is a GUI app).
#[cfg(windows)]
pub fn quiet(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}

#[cfg(not(windows))]
pub fn quiet(cmd: &mut Command) -> &mut Command {
    cmd
}

fn run_cmd(prog: &str, args: &[&str]) -> Result<(bool, String), String> {
    let mut c = Command::new(prog);
    quiet(&mut c);
    let o = c
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let mut t = String::from_utf8_lossy(&o.stdout).to_string();
    t.push_str(&String::from_utf8_lossy(&o.stderr));
    Ok((o.status.success(), t))
}

fn first_line(t: &str) -> String {
    t.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string()
}

fn push_check(name: &str, sev: u8, detail: impl Into<String>, fix: &str) {
    let d: String = detail.into();
    log(sev.min(2), "check", format!("{name}: {d}{}", if fix.is_empty() { String::new() } else { format!("  [fix: {fix}]") }));
    HEALTH
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(Check { name: name.to_string(), sev: sev.min(2), detail: d, fix: fix.to_string() });
}

/// Runs every check that can stop rustym from working and records the results (and the details in
/// the log). `play` also does a real 3-second playback test through mpv + yt-dlp.
pub fn run_health_checks(play: bool) {
    if HEALTH_BUSY.swap(true, SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        HEALTH.lock().unwrap_or_else(|p| p.into_inner()).clear();
        log(0, "check", if play { "=== diagnostics + playback test ===" } else { "=== diagnostics ===" });
        log(
            0,
            "system",
            format!(
                "distro={} family={:?} desktop={} session={} wayland={} display={} config_dir={}",
                crate::distro::pretty_name(),
                crate::distro::family(),
                crate::distro::desktop(),
                std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "?".into()),
                std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "-".into()),
                std::env::var("DISPLAY").unwrap_or_else(|_| "-".into()),
                config_dir().display()
            ),
        );
        #[cfg(not(windows))]
        if let Ok((_, t)) = run_cmd("sh", &["-c", crate::distro::query_installed_cmd()]) {
            for l in t.lines() {
                log(0, "system", l);
            }
        }

        // mpv itself
        let mut mpv_ok = false;
        match run_cmd("mpv", &["--version"]) {
            Ok((true, t)) => {
                mpv_ok = true;
                push_check("mpv", 0, first_line(&t), "");
            }
            Ok((false, t)) => {
                let fix = if t.contains("shared libraries") {
                    format!("mpv is out of sync with its libraries: {}", crate::distro::upgrade_hint())
                } else {
                    install_mpv()
                };
                push_check("mpv", 2, first_line(&t), &fix);
            }
            Err(e) => push_check("mpv", 2, format!("cannot run mpv ({e})"), &install_mpv()),
        }
        #[cfg(not(windows))]
        if let Ok((_, t)) = run_cmd("sh", &["-c", r#"command -v mpv >/dev/null && ldd "$(command -v mpv)" 2>&1 | grep 'not found'"#]) {
            let miss: Vec<String> = t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            if miss.is_empty() {
                if mpv_ok {
                    push_check("mpv libraries", 0, "all shared libraries found", "");
                }
            } else {
                push_check(
                    "mpv libraries",
                    2,
                    miss.join("; "),
                    &crate::distro::missing_lib_hint(),
                );
            }
        }

        // yt-dlp, python, deno
        match run_cmd("yt-dlp", &["--version"]) {
            Ok((true, t)) => push_check("yt-dlp", 0, format!("version {}", first_line(&t)), ""),
            Ok((false, t)) => push_check("yt-dlp", 2, first_line(&t), &install_ytdlp()),
            Err(e) => push_check("yt-dlp", 2, format!("cannot run yt-dlp ({e})"), &install_ytdlp()),
        }
        push_check("YouTube Music client", 0, "built in (pure Rust, no Python needed)", "");
        match run_cmd("deno", &["--version"]) {
            Ok((true, t)) => push_check("deno (JS runtime)", 0, first_line(&t), ""),
            _ => push_check("deno (JS runtime)", 1, "not found - yt-dlp may fail to unlock streams", &install_deno()),
        }

        // login / session
        let cf = cookie_file();
        if cf.exists() {
            let age = std::fs::metadata(&cf)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|d| d.as_secs() / 60)
                .unwrap_or(0);
            if has_login_cookies(&cf) {
                push_check("saved login", 0, format!("cookies.txt has Google login cookies (updated {age} min ago)"), "");
                match crate::ytm::verify() {
                    Ok(_) => {
                        push_check("YouTube Music session", 0, "YouTube Music accepts the saved login", "");
                        match api_tracks("liked", "") {
                            Ok(t) => push_check("liked songs", 0, format!("{} songs fetched", t.len()), ""),
                            Err(e) => push_check("liked songs", 2, e, "Sign out and sign in again"),
                        }
                    }
                    Err(e) => push_check("YouTube Music session", 2, e, "Settings -> Sign out, then Sign in with Google again"),
                }
            } else {
                push_check("saved login", 2, "cookies.txt has no Google login cookies", "Sign in with Google in Settings");
            }
        } else {
            push_check("saved login", 1, "not signed in (no cookies.txt)", "Sign in with Google in Settings");
        }

        // real playback test
        if play {
            if !mpv_ok {
                push_check("playback test", 2, "skipped - mpv does not start", "Fix the mpv problem above first");
            } else {
                let t0 = Instant::now();
                match crate::ytm::resolve_stream("dQw4w9WgXcQ") {
                    Err(e) => push_check("playback test", 2, format!("could not fetch the test stream: {e}"), "See the stream lines in the log below"),
                    Ok(s) => {
                        log(0, "playtest", format!("stream resolved by {} (itag {})", s.client, s.itag));
                        let ua = format!("--user-agent={}", s.user_agent);
                        let mpv_args = [
                            "--no-video",
                            "--force-window=no",
                            "--ao=null",
                            "--length=3",
                            "--msg-level=all=info",
                            &ua,
                            &s.url,
                        ];
                        #[cfg(windows)]
                        let out = run_cmd(&exe_name("mpv"), &mpv_args);
                        #[cfg(not(windows))]
                        let out = {
                            let mut a = vec!["50", "mpv"];
                            a.extend_from_slice(&mpv_args);
                            run_cmd("timeout", &a)
                        };
                        let secs = t0.elapsed().as_secs_f32();
                        match out {
                            Ok((ok, t)) => {
                                for l in t.lines().filter(|l| !l.trim().is_empty()).take(60) {
                                    log(if ok { 0 } else { 1 }, "playtest", l);
                                }
                                if ok {
                                    push_check("playback test", 0, format!("fetched and played 3 s of a real track in {secs:.1} s"), "");
                                } else {
                                    push_check("playback test", 2, play_error_hint_from(&t), "See the playtest lines in the log below");
                                }
                            }
                            Err(e) => push_check("playback test", 2, format!("could not run test ({e})"), &crate::distro::install_hint(&[crate::distro::Pkg::Coreutils, crate::distro::Pkg::Mpv])),
                        }
                    }
                }
            }
        }
        log(0, "check", "=== diagnostics finished ===");
        HEALTH_BUSY.store(false, SeqCst);
    });
}

// ---------------- Spotify playlist import ----------------

/// Unescapes the JSON string escapes we can meet in Spotify's embed data.
fn json_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => {},
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Ok(cp) = u32::from_str_radix(&hex, 16) {
                        if let Some(ch) = char::from_u32(cp) {
                            out.push(ch);
                        }
                    }
                }
                Some(e) => out.push(e),
                None => {},
            },
            _ => out.push(c),
        }
    }
    out
}

/// Reads one JSON-escaped string starting at the opening `"` at `at`.
/// Returns the string and the index just after its closing quote.
fn json_str_from(s: &str, at: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    if at >= b.len() || b[at] != b'"' {
        return None;
    }
    let mut i = at + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => {
                let raw = &s[at + 1..i];
                return Some((json_unescape(raw), i + 1));
            }
            _ => i += 1,
        }
    }
    None
}

/// Imports a public Spotify playlist through its embed page (no Spotify login
/// needed): the embed HTML contains the track list, which is matched to
/// YouTube Music songs one by one. Returns (playlist name, matched tracks).
pub fn spotify_import(url: &str) -> Result<(String, Vec<Track>), String> {
    let url = url.trim();
    let id = if let Some(p) = url.find("playlist/") {
        let rest = &url[p + 9..];
        rest.split(['?', '&', '"']).next().unwrap_or("").to_string()
    } else if let Some(p) = url.find("spotify:playlist:") {
        url[p + 17..].split([' ', '\"']).next().unwrap_or("").to_string()
    } else {
        String::new()
    };
    if id.len() < 16 {
        return Err("Paste a Spotify playlist link (open.spotify.com/playlist/… or spotify:playlist:…)".into());
    }
    let html = crate::ytm::fetch_text(&format!("https://open.spotify.com/embed/playlist/{id}"))?;

    // Playlist name: the first "name":" before the track list.
    let tracklist_at = html.find("\"trackList\"").ok_or("That Spotify playlist looks empty or private")?;
    let name = html[..tracklist_at]
        .rfind("\"name\":\"")
        .and_then(|p| json_str_from(&html, p + 7))
        .map(|(s, _)| s)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Spotify import".to_string());

    // Tracks: "title":"…" followed by "subtitle":"…" (artists).
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut i = tracklist_at;
    while let Some(rel) = html[i..].find("\"title\":\"") {
        let at = i + rel + 8;
        let Some((title, after)) = json_str_from(&html, at) else { break };
        let window = &html[after..(after + 400).min(html.len())];
        let artist = window
            .find("\"subtitle\":\"")
            .and_then(|p| json_str_from(window, p + 12))
            .map(|(s, _)| s)
            .unwrap_or_default();
        if !title.trim().is_empty() {
            pairs.push((title, artist));
        }
        i = after;
        if pairs.len() >= 50 {
            break;
        }
    }
    if pairs.is_empty() {
        return Err("No tracks found in that Spotify playlist".into());
    }

    let mut tracks = Vec::new();
    let mut missed = 0usize;
    for (title, artist) in pairs.iter() {
        let q = if artist.is_empty() { title.clone() } else { format!("{title} {artist}") };
        match crate::ytm::search(&q, 1) {
            Ok(o) if !o.songs.is_empty() => tracks.push(o.songs[0].clone()),
            _ => missed += 1,
        }
    }
    if tracks.is_empty() {
        return Err("None of the Spotify tracks could be matched on YouTube Music".into());
    }
    let _ = missed;
    Ok((name, tracks))
}

// ---------------- yt-dlp / login ----------------

pub fn run_ytdlp(args: Vec<String>) -> Result<Vec<Track>, String> {
    let mut yt = Command::new("yt-dlp");
    quiet(&mut yt);
    let out = yt
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| {
            log(2, "yt-dlp", format!("could not run yt-dlp: {e}"));
            format!("Could not run yt-dlp ({e}). Is it installed?")
        })?;
    let text = String::from_utf8_lossy(&out.stdout);
    let tracks: Vec<Track> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| {
            let id = v["id"].as_str()?.to_string();
            let title = v["title"].as_str()?.to_string();
            let artist = v["channel"]
                .as_str()
                .or(v["uploader"].as_str())
                .unwrap_or("")
                .trim_end_matches(" - Topic")
                .to_string();
            let dur = v["duration"].as_f64();
            if dur.map_or(false, |d| d > 1200.0) {
                return None;
            }
            Some(Track { id, title, artist, dur, ..Default::default() })
        })
        .collect();
    if tracks.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("No results.");
        let target = args.last().cloned().unwrap_or_default();
        let tail: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).rev().take(6).collect();
        log(2, "yt-dlp", format!("no results for {target}: {}", tail.into_iter().rev().collect::<Vec<_>>().join(" | ")));
        return Err(last.to_string());
    }
    Ok(tracks)
}

/// Liked songs (`mode` = "liked") or a library playlist (`mode` = "playlist", `arg` = id),
/// fetched straight from the YouTube Music API by the native client in `ytm.rs`.
pub fn api_tracks(mode: &str, arg: &str) -> Result<Vec<Track>, String> {
    let t0 = Instant::now();
    let r = match mode {
        "liked" => crate::ytm::liked(),
        _ => crate::ytm::playlist(arg).map(|d| d.tracks),
    };
    match &r {
        Ok(t) => log(0, "api", format!("{mode} ok: {} songs ({:.1}s)", t.len(), t0.elapsed().as_secs_f32())),
        Err(e) => log(2, "api", format!("{mode} failed ({:.1}s): {e}", t0.elapsed().as_secs_f32())),
    }
    match r {
        Ok(t) if t.is_empty() => Err("No songs found there.".into()),
        r => r,
    }
}

/// The playlists saved in the user's YouTube Music library.
pub fn api_playlists() -> Result<Vec<RemotePl>, String> {
    let cards = crate::ytm::library_playlists()?;
    let p: Vec<RemotePl> = cards.into_iter().map(|c| RemotePl { id: c.id, title: c.title }).collect();
    if p.is_empty() {
        Err("No playlists found in your YouTube Music library.".into())
    } else {
        Ok(p)
    }
}

/// Tries each argument set in turn and returns the first that gives tracks.
pub fn run_chain(chains: Vec<Vec<String>>) -> Result<Vec<Track>, String> {
    let mut err = String::from("No results.");
    for a in chains {
        match run_ytdlp(a) {
            Ok(t) => return Ok(t),
            Err(e) => err = e,
        }
    }
    Err(err)
}

/// Lists the signed-in user's saved YouTube playlists (flat listing of library pages).
pub fn run_playlists(chains: Vec<Vec<String>>) -> Result<Vec<RemotePl>, String> {
    let mut err = String::from("No playlists found.");
    for args in chains {
        let mut yt = Command::new("yt-dlp");
        quiet(&mut yt);
        let out = match yt.args(&args).stdout(Stdio::piped()).stderr(Stdio::piped()).output() {
            Ok(o) => o,
            Err(e) => return Err(format!("Could not run yt-dlp ({e}). Is it installed?")),
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let mut v: Vec<RemotePl> = vec![];
        for l in text.lines() {
            let Ok(j) = serde_json::from_str::<Value>(l) else { continue };
            let url = j["url"].as_str().or(j["webpage_url"].as_str()).unwrap_or("");
            let Some(title) = j["title"].as_str() else { continue };
            let id = if let Some(i) = url.split("list=").nth(1) {
                i.split('&').next().unwrap_or("").to_string()
            } else if j["ie_key"].as_str() == Some("YoutubeTab") {
                j["id"].as_str().unwrap_or("").to_string()
            } else {
                String::new()
            };
            if id.is_empty() || v.iter().any(|x| x.id == id) {
                continue;
            }
            v.push(RemotePl { id, title: title.to_string() });
        }
        if !v.is_empty() {
            return Ok(v);
        }
        err = last_line(&out.stderr);
    }
    Err(err)
}

/// The sign-in window (a small helper program installed next to Rustym).
static HELPER: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// Signs out completely: the saved cookies.
pub fn forget_login() {
    let _ = std::fs::remove_file(cookie_file());
    let _ = std::fs::remove_file(config_dir().join("cookies.tmp"));
    close_login_window();
}

fn close_login_window() {
    if let Ok(mut g) = HELPER.lock() {
        if let Some(mut c) = g.take() {
            let pid = c.id();
            let _ = c.kill();
            let _ = c.wait();
            // the window's throw-away data folder (see rustym-login)
            let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("rustym-login-{pid}")));
        }
    }
}

/// Path of the first executable called `name` on PATH.
fn which_bin(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

fn login_helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let h = exe.parent()?.join(exe_name("rustym-login"));
    if h.is_file() {
        return Some(h);
    }
    which_bin(&exe_name("rustym-login"))
}

/// Opens Rustym's own Google sign-in window. The helper saves the cookies itself and exits.
pub fn open_login() -> Result<(), String> {
    if cfg!(windows) {
        let m = "The in-app sign-in window is not available on Windows. Export cookies.txt from your browser and use \"Use cookies.txt\".";
        log(2, "login", m);
        return Err(m.to_string());
    }
    let Some(h) = login_helper() else {
        let m = format!(
            "The sign-in window (rustym-login) is not installed. Re-run ./install.sh (it needs WebKitGTK 4.1: {}).",
            crate::distro::install_hint(&[crate::distro::Pkg::Webkit])
        );
        log(2, "login", &m);
        return Err(m);
    };
    close_login_window();
    let tmp = config_dir().join("cookies.tmp");
    let _ = std::fs::remove_file(&tmp);
    match Command::new(h).arg(&tmp).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(child) => {
            if let Ok(mut g) = HELPER.lock() {
                *g = Some(child);
            }
            log(0, "login", "opened the Rustym sign-in window");
            Ok(())
        }
        Err(e) => {
            let m = format!("Could not open the sign-in window: {e}");
            log(2, "login", &m);
            Err(m)
        }
    }
}

/// Picks up the cookies the sign-in window saved.
fn check_login() -> Result<(), String> {
    let tmp = config_dir().join("cookies.tmp");
    if has_login_cookies(&tmp) {
        install_cookies(&tmp);
        Ok(())
    } else {
        Err("not signed in to Google yet".into())
    }
}

/// True while the sign-in window is still open.
fn login_window_open() -> bool {
    match HELPER.lock() {
        Ok(mut g) => match g.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        },
        Err(_) => false,
    }
}

/// Where the signed-in cookies are kept (Netscape cookies.txt, readable by yt-dlp).
pub fn cookie_file() -> PathBuf {
    config_dir().join("cookies.txt")
}

/// yt-dlp arguments that make a request use the signed-in account.
/// Prefers the saved cookie file (fast, no keyring / locked-database problems).
pub fn auth_args(c: &Config) -> Vec<String> {
    if cookie_file().exists() {
        vec!["--cookies".into(), cookie_file().to_string_lossy().to_string()]
    } else {
        let _ = c;
        vec![]
    }
}

fn last_line(b: &[u8]) -> String {
    let t = String::from_utf8_lossy(b);
    t.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no details")
        .trim()
        .to_string()
}

fn private_file(p: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
    }
    let _ = p;
}

/// True if a cookies.txt contains Google's login cookies.
fn has_login_cookies(p: &std::path::Path) -> bool {
    std::fs::read_to_string(p)
        .map(|t| t.contains("\tSAPISID\t") || t.contains("\t__Secure-3PAPISID\t") || t.contains("\t__Secure-1PAPISID\t"))
        .unwrap_or(false)
}

fn install_cookies(tmp: &std::path::Path) {
    private_file(tmp);
    let _ = std::fs::rename(tmp, cookie_file());
}

/// Asks YouTube Music itself whether the saved cookies are accepted (a signed-in library comes
/// back). Without this, "login detected" only meant "cookies exist", which is why sign-in used to
/// look fine while liked songs and playlists stayed empty.
pub fn verify_session() -> Result<(), String> {
    match crate::ytm::verify() {
        Ok(()) => Ok(()),
        // offline: can't tell, don't block the login
        Err(e) if e.starts_with("network error") => Ok(()),
        Err(e) => Err(e),
    }
}

/// Checks a hand-exported cookies.txt placed at `cookie_file()`.
pub fn check_cookie_file() -> Result<(), String> {
    if !cookie_file().exists() {
        return Err(format!("No cookies file found at {}", cookie_file().display()));
    }
    let mut yt = Command::new("yt-dlp");
    quiet(&mut yt);
    let out = yt
        .arg("--cookies")
        .arg(cookie_file())
        .args([
            "--flat-playlist",
            "--dump-json",
            "--playlist-end",
            "1",
            "--no-warnings",
            "https://music.youtube.com/playlist?list=LM",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Could not run yt-dlp ({e}). Is it installed?"))?;
    if out.stdout.is_empty() {
        Err(last_line(&out.stderr))
    } else {
        Ok(())
    }
}

/// Polls every ~2s (up to ~6 minutes) until the sign-in window has saved a working login.
pub fn wait_for_login(cancel: &AtomicBool, progress: &dyn Fn(String)) -> Result<(), String> {
    let mut last = String::from("no login found yet");
    for _ in 0..180 {
        if cancel.load(SeqCst) {
            close_login_window();
            return Err("Cancelled.".into());
        }
        match check_login().and_then(|_| verify_session()) {
            Ok(()) => {
                log(0, "login", "signed in");
                close_login_window();
                return Ok(());
            }
            Err(e) => {
                if !login_window_open() && !config_dir().join("cookies.tmp").exists() {
                    return Err("The sign-in window was closed before signing in.".into());
                }
                progress("Waiting for you to finish signing in…".into());
                last = e;
            }
        }
        for _ in 0..20 {
            if cancel.load(SeqCst) {
                close_login_window();
                return Err("Cancelled.".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    close_login_window();
    Err(last)
}

// ---------------- mpv ----------------

/// ---------------- playback engine (own thread, keeps running when window is hidden) ----------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

pub const EQ_FREQS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
pub const REVERBS: [&str; 4] = ["Off", "Small room", "Large hall", "Cathedral"];

/// Tempo, pitch, equaliser, reverb and loudness normalisation (all done by mpv / ffmpeg filters).
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Fx {
    pub speed: f32,
    /// semitones, -12 ..= +12
    pub pitch: f32,
    pub eq_on: bool,
    pub eq: [f32; 10],
    pub reverb: u8,
    pub normalize: bool,
    /// 8D audio: the sound slowly circles around your head (left <-> right auto-pan).
    pub eight_d: bool,
    /// How fast the 8D sound circles, in cycles per second (0.05 ..= 0.5).
    pub eight_d_hz: f32,
}

impl Default for Fx {
    fn default() -> Self {
        Fx { speed: 1.0, pitch: 0.0, eq_on: false, eq: [0.0; 10], reverb: 0, normalize: false, eight_d: false, eight_d_hz: 0.125 }
    }
}

/// Equaliser curve used by the player-bar "Bass" button.
pub const BASS_EQ: [f32; 10] = [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];

impl Fx {
    fn af(&self) -> String {
        let mut f: Vec<String> = vec![];
        if self.eq_on {
            for (i, g) in self.eq.iter().enumerate() {
                if g.abs() > 0.05 {
                    f.push(format!("equalizer=f={}:t=o:w=1:g={:.1}", EQ_FREQS[i], g));
                }
            }
        }
        if self.pitch.abs() > 0.01 {
            f.push(format!("rubberband=pitch={:.5}", 2f32.powf(self.pitch / 12.0)));
        }
        match self.reverb {
            1 => f.push("aecho=0.8:0.88:40|60:0.3|0.2".to_string()),
            2 => f.push("aecho=0.8:0.9:60|120|180:0.4|0.3|0.2".to_string()),
            3 => f.push("aecho=0.8:0.88:250|500|750:0.35|0.25|0.15".to_string()),
            _ => {}
        }
        if self.eight_d {
            // a little room echo makes the circling feel like it is outside the headphones
            if self.reverb == 0 {
                f.push("aecho=0.8:0.85:70|130:0.25|0.15".to_string());
            }
            f.push(format!("apulsator=mode=sine:hz={:.3}:amount=1:offset_l=0:offset_r=0.5", self.eight_d_hz.clamp(0.02, 1.0)));
        }
        if self.normalize {
            f.push("loudnorm=I=-14:TP=-1.5:LRA=11".to_string());
        }
        if f.is_empty() {
            String::new()
        } else {
            format!("lavfi=[{}]", f.join(","))
        }
    }
}

#[derive(Serialize, Deserialize)]
pub enum Cmd {
    /// Replace the queue and start playing item `usize`.
    Play(Vec<Track>, usize),
    /// Replace the queue with a YouTube playlist/album (`String` = its id) and play item `usize`.
    /// The id feeds the playlist radio: dynamic shuffle suggestions and autoplay continuation.
    PlayPlaylist(Vec<Track>, usize, String),
    /// Replace the queue with a radio result (`String` = the seed video id) and play item `usize`.
    PlayRadio(Vec<Track>, usize, String),
    Toggle,
    Next,
    Prev,
    Seek(f64),
    SeekBy(f64),
    Volume(f32),
    /// Play queue item N now.
    Jump(usize),
    Enqueue(Vec<Track>),
    PlayNext(Vec<Track>),
    RemoveAt(usize),
    MoveItem(usize, usize),
    ClearUpcoming,
    Shuffle(bool),
    SetRepeat(Repeat),
    Autoplay(bool),
    /// Radio fetch finished: (queue generation, tracks; None = fetch failed).
    RadioResult(u64, Option<Vec<Track>>),
    /// Dynamic shuffle fetch finished: (queue generation, anchor video id, tracks; None = failed).
    SuggestResult(u64, String, Option<Vec<Track>>),
    /// Background stream resolve finished: (request id, video id, result).
    StreamResult(u64, String, Result<crate::ytm::Stream, String>),
    SetFx(Fx),
    /// Pause after N minutes (None cancels).
    Sleep(Option<u64>),
    SleepEndOfTrack(bool),
    Quit,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Shared {
    pub current: Option<Track>,
    pub pos: f64,
    pub dur: f64,
    pub paused: bool,
    pub playing: bool,
    /// True while mpv is still resolving / buffering the current song.
    pub loading: bool,
    pub error: String,
    /// Cheap to clone every frame; replaced only when the queue changes. Not part of the periodic
    /// state message: the window process fetches it separately when `queue_ver` changes.
    #[serde(skip)]
    pub queue: Arc<Vec<Track>>,
    pub idx: usize,
    pub queue_ver: u64,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub autoplay: bool,
    pub sleep_left: Option<u64>,
    pub sleep_eot: bool,
}

/// A resolved stream URL kept for a short while (Limusic's stream URL cache). The URL has to
/// outlive the track it plays: seeking past mpv's cache is a new request and an expired URL 403s.
#[derive(Clone)]
struct CachedStream {
    url: String,
    user_agent: String,
    client: String,
    expires_at: Instant,
}

/// Latency cache of resolved stream URLs (Limusic keeps the same in its database).
#[derive(Default)]
struct StreamCache {
    urls: HashMap<String, CachedStream>,
}

/// Safety margin on top of a track's length: Limusic's `cache_horizon` = now + 60 s + duration.
const CACHE_MARGIN: u64 = 60;

impl StreamCache {
    /// A cached URL that still covers the whole track, if one is stored.
    fn get(&self, id: &str, dur: f64) -> Option<CachedStream> {
        let need = Duration::from_secs(CACHE_MARGIN + dur.max(0.0).ceil() as u64);
        let s = self.urls.get(id)?;
        if Instant::now() + need < s.expires_at {
            Some(s.clone())
        } else {
            None
        }
    }

    fn put(&mut self, id: &str, s: &crate::ytm::Stream) {
        if s.expires_in == 0 {
            return; // an unknown lifetime is not worth keeping
        }
        let now = Instant::now();
        if self.urls.len() >= 128 {
            self.urls.retain(|_, v| v.expires_at > now);
        }
        self.urls.insert(
            id.to_string(),
            CachedStream {
                url: s.url.clone(),
                user_agent: s.user_agent.clone(),
                client: s.client.clone(),
                expires_at: now + Duration::from_secs(s.expires_in),
            },
        );
    }

    fn forget(&mut self, id: &str) {
        self.urls.remove(id);
    }
}

/// What a background stream resolve is for.
#[derive(Clone, Copy)]
enum ResolveFor {
    Play(usize),
    Append(usize),
}

/// Dynamic shuffle spacing (ported from Limusic's state.rs): this many playlist tracks, then a
/// suggestion from the playlist's radio.
const DYNAMIC_EVERY: usize = 2;
/// Dynamic shuffle asks for more suggestions once this few are left ahead.
const DYNAMIC_AHEAD: usize = 3;
/// How many tracks one autoplay radio hop may add.
const AUTOPLAY_BATCH: usize = 20;

/// The radio seed for a queue source: a playlist/album id becomes `RDAMPL<id>`, a mix id stays
/// as it is. Local playlists have no YouTube radio.
fn radio_seed_for(source: &str) -> Option<String> {
    let id = source.strip_prefix("VL").unwrap_or(source).trim();
    if id.is_empty() {
        return None;
    }
    Some(if id.starts_with("RD") { id.to_string() } else { format!("RDAMPL{id}") })
}

/// A row a suggestion may follow: one of the playlist's own tracks, not a suggestion or autoplay.
fn takes_suggestion(t: &Track) -> bool {
    !t.suggested && !t.autoplay
}

/// Where suggestions go (indices into `items` before any goes in): one after every
/// [`DYNAMIC_EVERY`] playlist tracks, past `pivot` (the playing track or the primed gapless next).
fn suggestion_slots(items: &[Track], pivot: usize) -> Vec<usize> {
    let start = (pivot + 1).min(items.len());
    let mut at = items[start..].iter().rposition(|i| i.suggested).map_or(start, |p| start + p + 1);
    let mut run = items[..at]
        .iter()
        .rev()
        .take_while(|i| !i.suggested)
        .filter(|i| takes_suggestion(i))
        .count();
    let mut slots = Vec::new();
    loop {
        if run >= DYNAMIC_EVERY && at > 0 && takes_suggestion(&items[at - 1]) {
            slots.push(at);
            run = 0;
        }
        if at >= items.len() || items[at].autoplay {
            return slots;
        }
        run += usize::from(takes_suggestion(&items[at]));
        at += 1;
    }
}

/// Line `fresh` up in [`suggestion_slots`], marked as suggested. What does not fit is dropped.
fn interleave_suggestions(items: &mut Vec<Track>, pivot: usize, fresh: Vec<Track>) -> usize {
    let slots = suggestion_slots(items, pivot);
    let placed: Vec<(usize, Track)> = slots.into_iter().zip(fresh).collect();
    let n = placed.len();
    for (at, mut t) in placed.into_iter().rev() {
        t.suggested = true;
        t.autoplay = false;
        items.insert(at, t);
    }
    n
}

/// Radio order (Limusic's `freshen`): songs heard in the last 30 days go last, least recently
/// heard first; unheard songs keep YouTube's order and go first.
fn freshen_radio(items: &mut [Track]) {
    let now = crate::store::now();
    let recent: HashMap<String, u64> = crate::store::history(2000)
        .into_iter()
        .filter(|h| now.saturating_sub(h.ts) < 30 * 86_400)
        .map(|h| (h.track.id, h.ts))
        .collect();
    items.sort_by_key(|t| recent.get(&t.id).copied());
}

struct Engine {
    queue: Vec<Track>,
    /// Original order while shuffle is on.
    orig: Option<Vec<Track>>,
    idx: usize,
    /// Embedded libmpv instance (replaces the spawned mpv process + IPC).
    mpv: Option<Mpv>,
    started: Instant,
    got_pos: bool,
    /// Queue index already handed to mpv for gapless playback.
    appended: Option<usize>,
    volume: f32,
    fx: Fx,
    repeat: Repeat,
    shuffle: bool,
    autoplay: bool,
    waiting_radio: bool,
    fetching: bool,
    sleep_at: Option<Instant>,
    sleep_eot: bool,
    fail_streak: u32,
    listen: f64,
    counted: bool,
    last_tick: Instant,
    shared: Arc<Mutex<Shared>>,
    tx: Sender<Cmd>,
    streams: Arc<Mutex<StreamCache>>,
    /// The current song started from a cached URL (so a failure can resolve it again).
    warm: bool,
    /// Request counter for the background resolves (current song and gapless lookahead).
    resolve_seq: u64,
    /// Resolve in flight for the current song: (request id, queue index).
    play_resolve: Option<(u64, usize)>,
    /// Resolve in flight for the gapless lookahead: (request id, queue index).
    lookahead_resolve: Option<(u64, usize)>,
    /// Radio seed for this queue (`RDAMPL…` for a playlist/album, a mix id, or `RDAMVM…` for a
    /// song radio). None for a queue that is not playlist- or radio-based.
    radio_seed: Option<String>,
    /// True when the queue came from a YouTube playlist/album (dynamic shuffle is allowed).
    source_playlist: bool,
    /// True when the queue is itself a radio (all suggestions already).
    radio_queue: bool,
    /// Queue generation: bumped by every new queue, so late fetches for an old queue are dropped.
    gen: u64,
    /// Generation of a suggestion fetch in flight (one at a time).
    suggest_inflight: Option<u64>,
    /// (generation, anchor) whose radio page had nothing new; not asked for twice.
    suggest_dry: Option<(u64, String)>,
}

impl Engine {
    /// Dynamic shuffle: shuffle on, and the queue came from a YouTube playlist/album (not a radio
    /// or a single song), so suggestions can come from the playlist's radio.
    fn dynamic(&self) -> bool {
        self.shuffle && self.source_playlist && !self.radio_queue && self.radio_seed.is_some()
    }

    /// A cached stream URL that still covers the whole song (Limusic's stream cache hit), if any.
    fn cached_stream(&self, t: &Track) -> Option<CachedStream> {
        if !t.local.is_empty() {
            return None;
        }
        let c = self.streams.lock().unwrap_or_else(|p| p.into_inner());
        c.get(&t.id, t.dur.unwrap_or(0.0))
    }

    /// Starts a background resolve with Limusic's chain (`ytm::resolve_stream`). The answer comes
    /// back as `Cmd::StreamResult`, so the engine loop stays free for skips and pauses.
    fn spawn_resolve(&mut self, video_id: &str, target: ResolveFor) {
        self.resolve_seq += 1;
        let seq = self.resolve_seq;
        match target {
            ResolveFor::Play(i) => self.play_resolve = Some((seq, i)),
            ResolveFor::Append(i) => self.lookahead_resolve = Some((seq, i)),
        }
        let id = video_id.to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = crate::ytm::resolve_stream(&id);
            if let Err(e) = &r {
                log(1, "stream", format!("{id}: {e}"));
            }
            let _ = tx.send(Cmd::StreamResult(seq, id, r));
        });
    }

    /// Sets mpv's User-Agent for the next file (`""` restores mpv's default).
    fn apply_user_agent(&mut self, ua: &str) {
        if let Some(mpv) = self.mpv.as_ref() {
            let _ = mpv.set_property("user-agent", ua);
        }
    }

    /// Saved queue edits that add or remove rows can invalidate these.
    fn suggestion_pivot(&self) -> usize {
        let primed = self.appended.filter(|&i| i > self.idx).unwrap_or(self.idx);
        primed.max(self.idx + 1)
    }

    /// The track the next suggestion page is anchored on, or None when enough are lined up or
    /// there is nowhere left to put one.
    fn suggestion_anchor(&self) -> Option<String> {
        if !self.dynamic() {
            return None;
        }
        let current = self.queue.get(self.idx)?;
        if !current.local.is_empty() {
            return None;
        }
        let ahead = &self.queue[self.idx + 1..];
        let ahead = &ahead[..ahead.iter().position(|i| i.autoplay).unwrap_or(ahead.len())];
        if ahead.iter().filter(|i| i.suggested).count() > DYNAMIC_AHEAD {
            return None;
        }
        if suggestion_slots(&self.queue, self.suggestion_pivot()).is_empty() {
            return None;
        }
        Some(current.id.clone())
    }

    /// Dynamic shuffle: line up more suggestions from the playlist's radio when they run low.
    fn top_up_suggestions(&mut self) {
        let Some(anchor) = self.suggestion_anchor() else { return };
        let gen = self.gen;
        if self.suggest_dry.as_ref().is_some_and(|(g, a)| *g == gen && *a == anchor) {
            return;
        }
        if self.suggest_inflight == Some(gen) {
            return;
        }
        let Some(seed) = self.radio_seed.clone() else { return };
        self.suggest_inflight = Some(gen);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = crate::ytm::queue_suggestions(&seed, &anchor).ok();
            let _ = tx.send(Cmd::SuggestResult(gen, anchor, r));
        });
    }

    fn kill(&mut self) {
        self.mpv = None;
    }

    fn set_error(&self, msg: String) {
        let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        s.error = msg;
    }

    /// Starts the embedded libmpv instance once; every song is just a `loadfile` on it.
    fn ensure_mpv(&mut self) -> bool {
        if self.mpv.is_some() {
            return true;
        }
        let log_path = config_dir().join("mpv.log");
        if std::fs::metadata(&log_path).map(|m| m.len() > 300_000).unwrap_or(false) {
            let _ = std::fs::remove_file(&log_path);
        }
        match Mpv::builder() {
            Ok(b) => {
                let b = b
                    .set_property("vo", "null")
                    .and_then(|b| b.set_property("audio-display", "no"))
                    .and_then(|b| b.set_property("idle", "yes"))
                    .and_then(|b| b.set_property("gapless-audio", "yes"))
                    .and_then(|b| b.set_property("prefetch-playlist", "yes"))
                    .and_then(|b| b.set_property("keep-open", "no"))
                    .and_then(|b| b.set_property("audio-client-name", "Rustym"))
                    .and_then(|b| b.set_property("msg-level", "all=error"))
                    .and_then(|b| b.set_property("volume", self.volume as f64));
                match b.and_then(|b| b.build()) {
                    Ok(m) => {
                        self.mpv = Some(m);
                        if let Some(mpv) = self.mpv.as_ref() {
                            let _ = mpv.set_property("speed", self.fx.speed.clamp(0.25, 3.0) as f64);
                        }
                        self.apply_fx();
                        self.apply_repeat();
                        log(0, "mpv", "embedded libmpv started");
                        true
                    }
                    Err(e) => {
                        log(2, "mpv", format!("could not start libmpv: {e}"));
                        self.set_error(format!("Could not start mpv ({e}). Is libmpv installed?"));
                        false
                    }
                }
            }
            Err(e) => {
                log(2, "mpv", format!("could not create libmpv builder: {e}"));
                self.set_error(format!("Could not start mpv ({e}). Is libmpv installed?"));
                false
            }
        }
    }

    fn apply_fx(&mut self) {
        let af = self.fx.af();
        let speed = self.fx.speed.clamp(0.25, 3.0) as f64;
        let mut failed = false;
        if let Some(mpv) = self.mpv.as_ref() {
            let _ = mpv.set_property("speed", speed);
            if mpv.set_property("af", af.clone()).is_err() && !af.is_empty() {
                log(2, "fx", format!("mpv rejected the audio filter chain: {af}"));
                let _ = mpv.set_property("af", "");
                failed = true;
            }
        }
        if failed {
            self.set_error("Audio effects failed (pitch shifting needs ffmpeg built with rubberband).".into());
        }
    }

    fn apply_repeat(&mut self) {
        let one = self.repeat == Repeat::One;
        if let Some(mpv) = self.mpv.as_ref() {
            let _ = mpv.set_property("loop-file", if one { "inf" } else { "no" });
        }
    }

    fn load(&mut self, url: &str, mode: &str) -> bool {
        match self.mpv.as_ref() {
            Some(mpv) => mpv.command(&["loadfile", url, mode]).is_ok(),
            None => false,
        }
    }

    fn flush_listen(&mut self) {
        let cur = self.shared.lock().unwrap_or_else(|p| p.into_inner()).current.clone();
        if let Some(t) = cur {
            if self.listen >= 1.0 {
                crate::store::add_secs(&t, self.listen);
            }
        }
        self.listen = 0.0;
    }

    fn publish_queue(&mut self) {
        let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        s.queue = Arc::new(self.queue.clone());
        s.idx = self.idx;
        s.queue_ver += 1;
        s.shuffle = self.shuffle;
        s.repeat = self.repeat;
        s.autoplay = self.autoplay;
        s.sleep_eot = self.sleep_eot;
    }

    fn invalidate_prefetch(&mut self) {
        // A queued gapless entry or an in-flight lookahead is for the queue as it was.
        self.lookahead_resolve = None;
        if self.appended.take().is_some() {
            if let Some(mpv) = self.mpv.as_ref() {
                let _ = mpv.command(&["playlist-clear"]);
            }
        }
    }

    /// Starts queue item `i`. A local file or a cached URL plays at once; anything else is
    /// resolved on demand with Limusic's chain (`ytm::resolve_stream`) in a worker thread, the
    /// same way Limusic resolves the current track before mpv gets it. No yt-dlp, no prefetch.
    fn play(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        self.flush_listen();
        let t = self.queue[i].clone();
        // Anything still being resolved or queued for gapless is for the track we are leaving.
        self.play_resolve = None;
        self.invalidate_prefetch();
        self.idx = i;
        self.warm = false;
        if !t.local.is_empty() {
            self.start_playback(i, t.local.clone(), String::new(), "local", false);
            return;
        }
        // Latency cache first (Limusic's stream cache): a URL good for the whole track length.
        if let Some(s) = self.cached_stream(&t) {
            self.start_playback(i, s.url, s.user_agent, &s.client, true);
            return;
        }
        {
            let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
            s.dur = t.dur.unwrap_or(0.0);
            s.current = Some(t.clone());
            s.pos = 0.0;
            s.paused = false;
            s.playing = true;
            s.loading = true;
            s.error.clear();
            s.idx = i;
        }
        log(0, "stream", format!("resolving {} - {} (id {})", t.artist, t.title, t.id));
        self.spawn_resolve(&t.id, ResolveFor::Play(i));
    }

    /// Hands a resolved (or local) URL to mpv and starts its bookkeeping.
    fn start_playback(&mut self, i: usize, url: String, ua: String, client: &str, cached: bool) {
        let Some(t) = self.queue.get(i).cloned() else { return };
        let mut ok = self.ensure_mpv();
        if ok {
            self.apply_user_agent(&ua);
            ok = self.load(&url, "replace");
        }
        if !ok {
            // mpv may have died in the meantime: restart it once
            self.kill();
            ok = self.ensure_mpv();
            if ok {
                self.apply_user_agent(&ua);
                ok = self.load(&url, "replace");
            }
        }
        if !ok {
            let hint = play_error_hint();
            self.fail_current(i, &t, &hint);
            return;
        }
        if let Some(mpv) = self.mpv.as_ref() {
            let _ = mpv.set_property("pause", false);
        }
        log(0, "mpv", format!("play: {} - {} (id {}, via {})", t.artist, t.title, t.id, client));
        self.warm = cached;
        self.idx = i;
        self.started = Instant::now();
        self.got_pos = false;
        self.appended = None;
        self.listen = 0.0;
        self.counted = false;
        self.last_tick = Instant::now();
        {
            let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
            s.dur = t.dur.unwrap_or(0.0);
            s.current = Some(t);
            s.pos = 0.0;
            s.paused = false;
            s.playing = true;
            s.loading = true;
            s.error.clear();
            s.idx = i;
        }
        // Dynamic shuffle: line up more playlist-radio suggestions when they run low.
        self.top_up_suggestions();
    }

    /// A track could not be resolved or started: count the failure, tell the user, and move on
    /// (a queue where every item fails stops instead of looping forever). A resolve error that
    /// hits every client (bot check, sign-in required) is not about this one track: stop here
    /// and show the message instead of skipping through the whole queue.
    fn fail_current(&mut self, i: usize, t: &Track, hint: &str) {
        self.idx = i;
        self.fail_streak = self.fail_streak.saturating_add(1);
        let hint = if hint.is_empty() { "Could not start this track.".to_string() } else { hint.to_string() };
        let all_clients_refused = hint.contains("no client could resolve a playable stream")
            || hint.contains("Sign in to confirm")
            || hint.contains("LOGIN_REQUIRED");
        if all_clients_refused {
            log(2, "mpv", format!("could not start '{}': {hint}; stopping the queue", t.title));
            self.set_error("YouTube refused to play this track. Try again in a minute, or sign in again.".to_string());
            self.stop();
            return;
        }
        log(2, "mpv", format!("could not start '{}': {hint}; skipping to the next queue item", t.title));
        self.set_error(hint);
        if self.fail_streak < self.queue.len().max(1) as u32 && self.next_index(false).is_some() {
            self.advance(false);
        } else {
            self.stop();
        }
    }

    fn stop(&mut self) {
        self.flush_listen();
        self.appended = None;
        self.waiting_radio = false;
        if let Some(mpv) = self.mpv.as_ref() {
            let _ = mpv.command(&["stop"]);
        }
        let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        s.playing = false;
        s.paused = false;
        s.loading = false;
        s.pos = 0.0;
    }

    fn next_index(&self, auto: bool) -> Option<usize> {
        let n = self.queue.len();
        if n == 0 {
            return None;
        }
        if self.repeat == Repeat::One && auto {
            return Some(self.idx);
        }
        if self.idx + 1 < n {
            Some(self.idx + 1)
        } else if self.repeat == Repeat::All {
            Some(0)
        } else {
            None
        }
    }

    fn advance(&mut self, auto: bool) {
        if auto && self.sleep_eot {
            self.sleep_eot = false;
            log(0, "sleep", "sleep timer: stopping at the end of the song");
            self.stop();
            self.publish_queue();
            return;
        }
        match self.next_index(auto) {
            Some(n) => self.play(n),
            None => {
                let can_radio = self.autoplay && self.queue.get(self.idx).map_or(false, |t| t.local.is_empty());
                if can_radio {
                    self.waiting_radio = true;
                    self.fetch_radio();
                } else {
                    self.stop();
                }
            }
        }
    }

    fn fetch_radio(&mut self) {
        if self.fetching {
            return;
        }
        let Some(last) = self.queue.last().cloned() else { return };
        if !last.local.is_empty() {
            return;
        }
        // Continuation matches where the queue came from: the playlist's radio when it has one,
        // otherwise the song radio of the last track (Limusic's extend_queue_radio).
        let seed = self.radio_seed.clone().unwrap_or_else(|| format!("RDAMVM{}", last.id));
        self.fetching = true;
        let gen = self.gen;
        let anchor = last.id.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = match crate::ytm::next_radio(&seed, &anchor) {
                Ok(v) => Some(v),
                Err(e) => {
                    log(1, "radio", format!("no radio for {anchor} ({seed}): {e}"));
                    None
                }
            };
            let _ = tx.send(Cmd::RadioResult(gen, r));
        });
    }

    fn prev(&mut self) {
        let pos = self.shared.lock().unwrap_or_else(|p| p.into_inner()).pos;
        if pos > 4.0 || self.idx == 0 {
            let i = self.idx;
            self.play(i);
        } else {
            let i = self.idx - 1;
            self.play(i);
        }
    }

    fn toggle(&mut self) {
        let (playing, paused) = {
            let s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
            (s.playing, s.paused)
        };
        if playing && self.mpv.is_some() {
            if let Some(mpv) = self.mpv.as_ref() {
                let _ = mpv.set_property("pause", !paused);
            }
            self.shared.lock().unwrap_or_else(|p| p.into_inner()).paused = !paused;
        } else if !self.queue.is_empty() {
            let i = self.idx.min(self.queue.len() - 1);
            self.play(i);
        }
    }

    /// Replaces the queue. `source` is the YouTube playlist/album id (dynamic shuffle + playlist
    /// radio); `radio_seed` is set when the queue itself is a radio result.
    fn set_queue(&mut self, q: Vec<Track>, i: usize, source: Option<String>, radio_seed: Option<String>) {
        if q.is_empty() {
            return;
        }
        let i = i.min(q.len() - 1);
        self.gen += 1;
        self.orig = None;
        self.waiting_radio = false;
        self.fetching = false;
        self.suggest_inflight = None;
        self.suggest_dry = None;
        self.radio_queue = radio_seed.is_some();
        self.radio_seed = match (&source, radio_seed) {
            (Some(s), _) => radio_seed_for(s),
            (None, Some(rd)) => Some(rd),
            _ => None,
        };
        self.source_playlist = source.is_some() && self.radio_seed.is_some();
        if self.shuffle {
            let chosen = q[i].clone();
            let mut rest: Vec<Track> = q.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, t)| t.clone()).collect();
            rest.shuffle(&mut rand::thread_rng());
            self.orig = Some(q);
            let mut nq = vec![chosen];
            nq.extend(rest);
            self.queue = nq;
            self.idx = 0;
        } else {
            self.queue = q;
            self.idx = i;
        }
        let start = self.idx;
        self.play(start);
        self.publish_queue();
    }

    fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        self.invalidate_prefetch();
        if on {
            self.orig = Some(self.queue.clone());
            let start = (self.idx + 1).min(self.queue.len());
            self.queue[start..].shuffle(&mut rand::thread_rng());
        } else if let Some(orig) = self.orig.take() {
            let playing = self.queue.get(self.idx).cloned();
            // The snapshot never holds a suggestion. What is playing stays playing: a suggestion
            // goes in behind the last playlist track that played, so the playlist carries on.
            let mut q: Vec<Track> = orig.into_iter().filter(|t| !t.suggested).collect();
            if let Some(p) = &playing {
                if !q.iter().any(|x| x.id == p.id) {
                    let at = self.queue[..self.idx]
                        .iter()
                        .rev()
                        .find(|t| !t.suggested && !t.autoplay)
                        .and_then(|prev| q.iter().position(|o| o.id == prev.id))
                        .map_or(0, |p| p + 1);
                    let mut p2 = p.clone();
                    p2.suggested = false;
                    q.insert(at, p2);
                }
            }
            for t in self.queue.iter() {
                if !t.suggested && !q.iter().any(|x| x.id == t.id) {
                    q.push(t.clone());
                }
            }
            self.idx = playing.and_then(|p| q.iter().position(|t| t.id == p.id)).unwrap_or(0);
            self.queue = q;
        }
        self.suggest_inflight = None;
        self.suggest_dry = None;
        self.publish_queue();
        if self.shuffle {
            self.top_up_suggestions();
        }
    }

    fn enqueue(&mut self, tracks: Vec<Track>) {
        if tracks.is_empty() {
            return;
        }
        if self.queue.is_empty() {
            self.set_queue(tracks, 0, None, None);
            return;
        }
        self.invalidate_prefetch();
        if let Some(o) = self.orig.as_mut() {
            o.extend(tracks.clone());
        }
        self.queue.extend(tracks);
        self.publish_queue();
    }

    fn play_next(&mut self, tracks: Vec<Track>) {
        if tracks.is_empty() {
            return;
        }
        if self.queue.is_empty() {
            self.set_queue(tracks, 0, None, None);
            return;
        }
        self.invalidate_prefetch();
        let at = (self.idx + 1).min(self.queue.len());
        if let Some(o) = self.orig.as_mut() {
            o.extend(tracks.clone());
        }
        for (k, t) in tracks.into_iter().enumerate() {
            self.queue.insert(at + k, t);
        }
        self.publish_queue();
    }

    fn remove_at(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        self.invalidate_prefetch();
        let gone = self.queue.remove(i);
        if let Some(o) = self.orig.as_mut() {
            if let Some(p) = o.iter().position(|t| t.id == gone.id) {
                o.remove(p);
            }
        }
        let playing = self.shared.lock().unwrap_or_else(|p| p.into_inner()).playing;
        if i < self.idx {
            self.idx -= 1;
        } else if i == self.idx && playing {
            // the next song slides into this slot
            if self.idx < self.queue.len() {
                let k = self.idx;
                self.play(k);
            } else {
                self.idx = self.queue.len().saturating_sub(1);
                self.stop();
            }
        }
        self.publish_queue();
    }

    fn move_item(&mut self, from: usize, to: usize) {
        let n = self.queue.len();
        if from >= n || to >= n || from == to {
            return;
        }
        self.invalidate_prefetch();
        let t = self.queue.remove(from);
        self.queue.insert(to, t);
        if from == self.idx {
            self.idx = to;
        } else if from < self.idx && to >= self.idx {
            self.idx -= 1;
        } else if from > self.idx && to <= self.idx {
            self.idx += 1;
        }
        self.publish_queue();
    }

    fn clear_upcoming(&mut self) {
        self.invalidate_prefetch();
        self.queue.truncate((self.idx + 1).min(self.queue.len()));
        if let Some(o) = self.orig.as_mut() {
            let keep: Vec<String> = self.queue.iter().map(|t| t.id.clone()).collect();
            o.retain(|t| keep.contains(&t.id));
        }
        self.publish_queue();
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().min(1.0);
        self.last_tick = now;

        // sleep timer
        if let Some(at) = self.sleep_at {
            if now >= at {
                self.sleep_at = None;
                if let Some(mpv) = self.mpv.as_ref() {
                    let _ = mpv.set_property("pause", true);
                }
                log(0, "sleep", "sleep timer: paused");
                let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
                s.paused = true;
                s.sleep_left = None;
            } else {
                let left = at.saturating_duration_since(now).as_secs();
                self.shared.lock().unwrap_or_else(|p| p.into_inner()).sleep_left = Some(left);
            }
        }

        // libmpv is embedded: it does not die as a separate process. If it is missing, bail.
        if self.mpv.is_none() {
            return;
        }
        let playing = self.shared.lock().unwrap_or_else(|p| p.into_inner()).playing;
        if !playing {
            return;
        }
        let (pos, dur, paused, idle, plpos) = match self.mpv.as_ref() {
            Some(mpv) => (
                mpv.get_property::<f64>("time-pos").ok(),
                mpv.get_property::<f64>("duration").ok(),
                mpv.get_property::<bool>("pause").ok(),
                mpv.get_property::<bool>("idle-active").unwrap_or(false),
                mpv.get_property::<i64>("playlist-pos").ok(),
            ),
            None => return,
        };

        // gapless hand-over: mpv moved on to the entry we appended
        if let (Some(n), Some(1)) = (self.appended, plpos) {
            self.flush_listen();
            self.appended = None;
            if let Some(mpv) = self.mpv.as_ref() {
                let _ = mpv.command(&["playlist-remove", "0"]);
            }
            if let Some(t) = self.queue.get(n).cloned() {
                self.idx = n;
                self.counted = false;
                self.got_pos = true;
                self.warm = false;
                self.started = Instant::now();
                self.fail_streak = 0;
                {
                    let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
                    s.dur = dur.or(t.dur).unwrap_or(0.0);
                    s.current = Some(t);
                    s.idx = n;
                    s.pos = pos.unwrap_or(0.0);
                    s.loading = false;
                }
                // Dynamic shuffle: line up more playlist-radio suggestions when they run low.
                self.top_up_suggestions();
            }
            return;
        }

        if pos.is_some() {
            if !self.got_pos {
                // Reaching a real playback position confirms this queue item is playable.
                self.fail_streak = 0;
            }
            self.got_pos = true;
        }
        {
            let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(p) = pos {
                s.pos = p;
            }
            if let Some(d) = dur {
                s.dur = d;
            }
            if let Some(b) = paused {
                s.paused = b;
            }
            s.loading = !self.got_pos;
        }

        // listening time + "counted as a play" after 30 s (or half of a short song)
        if self.got_pos && paused == Some(false) {
            self.listen += dt;
        }
        if !self.counted && self.listen >= 5.0 {
            let d = dur.unwrap_or(0.0);
            let need = if d > 0.0 { (d * 0.5).min(30.0).max(5.0) } else { 30.0 };
            if self.listen >= need {
                self.counted = true;
                let cur = self.shared.lock().unwrap_or_else(|p| p.into_inner()).current.clone();
                if let Some(t) = cur {
                    crate::store::count_play(&t);
                }
            }
        }

        // song finished (or failed to load)
        if idle
            && !self.waiting_radio
            && self.play_resolve.is_none()
            && self.started.elapsed() > Duration::from_millis(1500)
        {
            if self.got_pos {
                self.fail_streak = 0;
                self.advance(true);
            } else if self.warm {
                // The cached URL did not work (expired, or YouTube refused it): forget it and
                // resolve the song again, exactly as if nothing had been cached.
                self.warm = false;
                let title = self.queue.get(self.idx).map(|t| t.title.clone()).unwrap_or_default();
                log(1, "mpv", format!("cached stream for '{title}' failed; resolving it again"));
                if let Some(t) = self.queue.get(self.idx) {
                    let id = t.id.clone();
                    self.streams.lock().unwrap_or_else(|p| p.into_inner()).forget(&id);
                }
                let i = self.idx;
                self.play(i);
            } else {
                self.fail_streak += 1;
                let hint = play_error_hint();
                let title = self.queue.get(self.idx).map(|t| t.title.clone()).unwrap_or_default();
                log(2, "mpv", format!("could not play '{title}': {hint}\n--- mpv output ---\n{}", mpv_log_tail(25)));
                self.set_error(hint);
                let can_skip = self.next_index(false).is_some();
                // Keep trying subsequent queue items until one plays or every item has
                // failed once. This also prevents an all-broken Repeat All queue looping.
                if self.fail_streak < self.queue.len().max(1) as u32 && can_skip {
                    self.advance(false);
                } else {
                    self.stop();
                }
            }
            return;
        }

        // keep the queue going with YouTube Music radio (tail near: the last two tracks)
        let left = self.queue.len().saturating_sub(self.idx + 1);
        if self.autoplay
            && !self.fetching
            && !self.waiting_radio
            && self.got_pos
            && self.repeat == Repeat::Off
            && left <= 2
            && self.queue.last().map_or(false, |t| t.local.is_empty())
        {
            self.fetch_radio();
        }

        // gapless: shortly before this song ends, resolve the next one and hand it to mpv
        // (Limusic's prime_lookahead: one track ahead, resolved on demand, never a batch).
        if self.appended.is_none()
            && self.lookahead_resolve.is_none()
            && self.play_resolve.is_none()
            && self.got_pos
            && !self.sleep_eot
            && self.repeat != Repeat::One
            && !self.waiting_radio
        {
            if let (Some(p), Some(d)) = (pos, dur) {
                if d > 0.0 && d - p < 20.0 {
                    if let Some(n) = self.next_index(false) {
                        if let Some(t) = self.queue.get(n).cloned() {
                            if !t.local.is_empty() {
                                self.apply_user_agent("");
                                if self.load(&t.local, "append") {
                                    self.appended = Some(n);
                                }
                            } else if let Some(s) = self.cached_stream(&t) {
                                self.apply_user_agent(&s.user_agent);
                                if self.load(&s.url, "append") {
                                    self.appended = Some(n);
                                }
                            } else {
                                self.spawn_resolve(&t.id, ResolveFor::Append(n));
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Turns the tail of mpv.log into a message that says what actually went wrong.
fn play_error_hint() -> String {
    let txt = mpv_log_tail(40);
    play_error_hint_from(&txt)
}

fn play_error_hint_from(txt: &str) -> String {
    let low = txt.to_lowercase();
    let last = txt
        .lines()
        .rev()
        .find(|l| l.contains("ERROR") || l.contains("error"))
        .unwrap_or("")
        .trim()
        .to_string();
    let hint_owned: String;
    let hint: &str = if low.contains("error while loading shared libraries") {
        hint_owned = format!("mpv is out of sync with its libraries: run {} (then reinstall mpv if needed)", crate::distro::upgrade_hint());
        &hint_owned
    } else if low.contains("403") || low.contains("forbidden") {
        "YouTube refused this stream. Playing the track again usually gets a fresh URL"
    } else if low.contains("unable to download") || low.contains("name or service not known") || low.contains("failed to resolve") {
        "Network problem reaching YouTube"
    } else {
        "Couldn’t play that track. Check your connection, then try again"
    };
    if last.is_empty() {
        hint.to_string()
    } else {
        let short: String = last.chars().take(110).collect();
        format!("{hint}  [{short}]")
    }
}

pub fn spawn_engine(volume: f32, repaint: Repaint) -> (Sender<Cmd>, Arc<Mutex<Shared>>) {
    let (tx, rx) = channel::<Cmd>();
    let shared = Arc::new(Mutex::new(Shared { autoplay: true, ..Default::default() }));
    let sh = shared.clone();
    let tx2 = tx.clone();
    std::thread::spawn(move || {
        let mut e = Engine {
            queue: vec![],
            orig: None,
            idx: 0,
            mpv: None,
            started: Instant::now(),
            got_pos: false,
            appended: None,
            volume,
            fx: Fx::default(),
            repeat: Repeat::Off,
            shuffle: false,
            autoplay: true,
            waiting_radio: false,
            fetching: false,
            sleep_at: None,
            sleep_eot: false,
            fail_streak: 0,
            listen: 0.0,
            counted: false,
            last_tick: Instant::now(),
            shared: sh,
            tx: tx2,
            streams: Arc::new(Mutex::new(StreamCache::default())),
            warm: false,
            resolve_seq: 0,
            play_resolve: None,
            lookahead_resolve: None,
            radio_seed: None,
            source_playlist: false,
            radio_queue: false,
            gen: 0,
            suggest_inflight: None,
            suggest_dry: None,
        };
        loop {
            let wait = if e.shared.lock().map(|s| s.playing).unwrap_or(false) { 250 } else { 600 };
            let mut got_cmd = false;
            match rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(c) => {
                    got_cmd = true;
                    match c {
                        Cmd::Play(q, i) => e.set_queue(q, i, None, None),
                        Cmd::PlayPlaylist(q, i, source) => e.set_queue(q, i, Some(source), None),
                        Cmd::PlayRadio(q, i, seed) => e.set_queue(q, i, None, Some(format!("RDAMVM{seed}"))),
                        Cmd::Toggle => e.toggle(),
                        Cmd::Next => e.advance(false),
                        Cmd::Prev => e.prev(),
                        Cmd::Seek(t) => {
                            if let Some(mpv) = e.mpv.as_ref() {
                                let _ = mpv.command(&["seek", &t.to_string(), "absolute"]);
                            }
                            e.shared.lock().unwrap_or_else(|p| p.into_inner()).pos = t;
                        }
                        Cmd::SeekBy(d) => {
                            if let Some(mpv) = e.mpv.as_ref() {
                                let _ = mpv.command(&["seek", &d.to_string(), "relative"]);
                            }
                        }
                        Cmd::Volume(v) => {
                            e.volume = v;
                            if let Some(mpv) = e.mpv.as_ref() {
                                let _ = mpv.set_property("volume", v as f64);
                            }
                        }
                        Cmd::Jump(i) => {
                            e.waiting_radio = false;
                            e.play(i);
                        }
                        Cmd::Enqueue(t) => e.enqueue(t),
                        Cmd::PlayNext(t) => e.play_next(t),
                        Cmd::RemoveAt(i) => e.remove_at(i),
                        Cmd::MoveItem(a, b) => e.move_item(a, b),
                        Cmd::ClearUpcoming => e.clear_upcoming(),
                        Cmd::Shuffle(on) => e.set_shuffle(on),
                        Cmd::SetRepeat(r) => {
                            e.repeat = r;
                            e.invalidate_prefetch();
                            e.apply_repeat();
                            e.publish_queue();
                        }
                        Cmd::Autoplay(on) => {
                            e.autoplay = on;
                            e.publish_queue();
                        }
                        Cmd::RadioResult(gen, r) => {
                            if gen == e.gen {
                                e.fetching = false;
                                let mut fresh = r.unwrap_or_default();
                                // Unheard songs first (Limusic's freshen_radio), then dedupe against
                                // the whole queue and cap one hop at AUTOPLAY_BATCH.
                                freshen_radio(&mut fresh);
                                let mut have: std::collections::HashSet<String> = e.queue.iter().map(|t| t.id.clone()).collect();
                                let fresh: Vec<Track> = fresh
                                    .into_iter()
                                    .filter(|t| have.insert(t.id.clone()))
                                    .take(AUTOPLAY_BATCH)
                                    .map(|mut t| {
                                        t.autoplay = true;
                                        t.suggested = false;
                                        t
                                    })
                                    .collect();
                                if fresh.is_empty() {
                                    if e.waiting_radio {
                                        e.waiting_radio = false;
                                        e.stop();
                                    }
                                } else {
                                    let added = fresh.len();
                                    log(0, "radio", format!("autoplay added {added} songs"));
                                    e.queue.extend(fresh);
                                    e.publish_queue();
                                    if e.waiting_radio {
                                        e.waiting_radio = false;
                                        let n = e.idx + 1;
                                        if n < e.queue.len() {
                                            e.play(n);
                                        }
                                    }
                                }
                            }
                        }
                        Cmd::SuggestResult(gen, anchor, r) => {
                            if e.suggest_inflight == Some(gen) {
                                e.suggest_inflight = None;
                            }
                            if gen == e.gen && e.dynamic() {
                                let failed = r.is_none();
                                let mut fresh = r.unwrap_or_default();
                                freshen_radio(&mut fresh);
                                // The playlist's radio is mostly the playlist: drop what the queue
                                // already holds (including the unshuffled snapshot).
                                let mut have: std::collections::HashSet<String> = e
                                    .queue
                                    .iter()
                                    .chain(e.orig.iter().flatten())
                                    .map(|t| t.id.clone())
                                    .collect();
                                fresh.retain(|t| have.insert(t.id.clone()));
                                if fresh.is_empty() && !failed {
                                    e.suggest_dry = Some((gen, anchor));
                                }
                                let pivot = e.suggestion_pivot();
                                let added = interleave_suggestions(&mut e.queue, pivot, fresh);
                                if added > 0 {
                                    log(0, "suggest", format!("dynamic shuffle lined up {added} suggestions"));
                                    e.publish_queue();
                                }
                            }
                        }
                        Cmd::StreamResult(seq, id, r) => {
                            if let Ok(s) = &r {
                                e.streams.lock().unwrap_or_else(|p| p.into_inner()).put(&id, s);
                            }
                            if let Some((_, i)) = e.play_resolve.filter(|(q, _)| *q == seq) {
                                e.play_resolve = None;
                                if e.queue.get(i).map_or(false, |t| t.id == id) {
                                    match r {
                                        Ok(s) => {
                                            log(0, "stream", format!("{id}: resolved by {} (itag {})", s.client, s.itag));
                                            e.start_playback(i, s.url, s.user_agent, &s.client, false);
                                        }
                                        Err(err) => {
                                            let t = e.queue[i].clone();
                                            e.fail_current(i, &t, &err);
                                        }
                                    }
                                }
                            } else if let Some((_, i)) = e.lookahead_resolve.filter(|(q, _)| *q == seq) {
                                e.lookahead_resolve = None;
                                let still_next = e.appended.is_none()
                                    && e.got_pos
                                    && !e.sleep_eot
                                    && e.repeat != Repeat::One
                                    && !e.waiting_radio
                                    && e.play_resolve.is_none()
                                    && e.queue.get(i).map_or(false, |t| t.id == id);
                                match r {
                                    Ok(s) if still_next => {
                                        e.apply_user_agent(&s.user_agent);
                                        if e.load(&s.url, "append") {
                                            e.appended = Some(i);
                                        }
                                    }
                                    Ok(_) => {}
                                    Err(err) => log(1, "stream", format!("{id}: lookahead resolve failed: {err}")),
                                }
                            }
                        }
                        Cmd::SetFx(fx) => {
                            e.fx = fx;
                            e.apply_fx();
                        }
                        Cmd::Sleep(m) => {
                            e.sleep_at = m.map(|m| Instant::now() + Duration::from_secs(m * 60));
                            e.sleep_eot = false;
                            if m.is_none() {
                                e.shared.lock().unwrap_or_else(|p| p.into_inner()).sleep_left = None;
                            }
                            e.publish_queue();
                        }
                        Cmd::SleepEndOfTrack(on) => {
                            e.sleep_eot = on;
                            if on {
                                e.sleep_at = None;
                                e.shared.lock().unwrap_or_else(|p| p.into_inner()).sleep_left = None;
                                e.invalidate_prefetch();
                            }
                            e.publish_queue();
                        }
                        Cmd::Quit => {
                            e.flush_listen();
                            e.kill();
                            cleanup();
                            std::process::exit(0);
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    e.flush_listen();
                    e.kill();
                    break;
                }
            }
            e.tick();
            let active = e.shared.lock().map(|s| s.playing && !s.paused).unwrap_or(false);
            if got_cmd || active {
                repaint();
            }
        }
    });
    (tx, shared)
}

// ---------------- visualiser (captures system audio via parec, Goertzel bands) ----------------

pub struct VizData {
    pub levels: Vec<f32>,
    pub updated: Instant,
    pub live: bool,
}

fn goertzel(samples: &[f32], freq: f32, fs: f32) -> f32 {
    let w = 2.0 * std::f32::consts::PI * freq / fs;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in samples {
        let s = x + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt() / samples.len() as f32
}

pub fn spawn_viz() -> Arc<Mutex<VizData>> {
    let data = Arc::new(Mutex::new(VizData {
        levels: vec![0.0; BANDS],
        updated: Instant::now(),
        live: false,
    }));
    let d = data.clone();
    #[cfg(not(unix))]
    let _ = d;
    #[cfg(unix)]
    std::thread::spawn(move || {
        let child = Command::new("parec")
            .args([
                "-d",
                "@DEFAULT_MONITOR@",
                "--format=s16le",
                "--rate=22050",
                "--channels=1",
                "--latency-msec=40",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else { return };
        PAREC_PID.store(child.id(), SeqCst);
        let Some(mut out) = child.stdout.take() else { return };
        const N: usize = 1024;
        const FS: f32 = 22050.0;
        let mut buf = [0u8; N * 2];
        // Reused every chunk - the visualiser runs ~60 times per second, so
        // allocating fresh Vecs for each frame would churn the allocator.
        let mut samples = [0f32; N];
        let mut raw = [0f32; BANDS];
        let win: Vec<f32> = (0..N)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (N as f32 - 1.0)).cos())
            .collect();
        let freqs: Vec<f32> = (0..BANDS)
            .map(|i| 50.0 * (8000.0f32 / 50.0).powf(i as f32 / (BANDS as f32 - 1.0)))
            .collect();
        let mut peak = 0.45f32;
        loop {
            if out.read_exact(&mut buf).is_err() {
                break;
            }
            for (i, s) in samples.iter_mut().enumerate() {
                *s = i16::from_le_bytes([buf[2 * i], buf[2 * i + 1]]) as f32 / 32768.0 * win[i];
            }
            let mut mx = 0.0f32;
            for (i, &f) in freqs.iter().enumerate() {
                let a = goertzel(&samples, f, FS);
                let db = 20.0 * (a + 1e-7).log10();
                let v = ((db + 72.0) / 52.0).clamp(0.0, 1.0) * (0.85 + 0.3 * i as f32 / BANDS as f32);
                raw[i] = v;
                mx = mx.max(v);
            }
            peak = (peak * 0.992).max(mx).max(0.45);
            for v in raw.iter_mut() {
                *v = (*v / peak).clamp(0.0, 1.0);
            }
            let mut g = d.lock().unwrap();
            g.levels = raw.to_vec();
            g.updated = Instant::now();
            g.live = true;
        }
        let _ = child.kill();
        d.lock().unwrap().live = false;
    });
    data
}

// ---------------- window lifecycle (close-to-tray), tray, single-instance + CLI control ----------------
//
// Two processes, so closing the window really closes it on X11 and on every Wayland compositor:
//   * the background process (plain `rustym`, or `rustym --background`): owns the engine, the tray icon,
//     media keys and the control socket. It never opens a window itself, so it can never show
//     "not responding".
//   * the window process (`rustym --gui`, started by the background process): the egui UI. It talks to the
//     background process over the control socket. Closing the window simply ends this process.
// No "hide window" support is needed (winit's set_visible is unsupported on Wayland) and no windows are
// re-created inside one process.

pub struct WinCtl {
    /// A window process is currently running.
    pub gui_open: AtomicBool,
    pub want_show: AtomicBool,
    /// Close the window process (the app keeps running).
    pub want_hide: AtomicBool,
}

impl WinCtl {
    pub fn new() -> Self {
        WinCtl { gui_open: AtomicBool::new(false), want_show: AtomicBool::new(false), want_hide: AtomicBool::new(false) }
    }
}

pub fn show_now(win: &WinCtl) {
    if !win.gui_open.load(SeqCst) {
        win.want_show.store(true, SeqCst);
    }
}

pub fn hide_now(win: &WinCtl) {
    if win.gui_open.load(SeqCst) {
        win.want_hide.store(true, SeqCst);
    }
}

pub fn toggle_window(win: &WinCtl) {
    if win.gui_open.load(SeqCst) {
        hide_now(win);
    } else {
        show_now(win);
    }
}

/// Path of this executable, tolerant of the binary having been replaced while running.
pub fn self_exe() -> PathBuf {
    let p = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rustym"));
    let s = p.to_string_lossy().to_string();
    match s.strip_suffix(" (deleted)") {
        Some(t) => PathBuf::from(t),
        None => p,
    }
}

/// Starts the window process.
pub fn spawn_gui() -> std::io::Result<Child> {
    Command::new(self_exe()).arg("--gui").stdin(Stdio::null()).spawn()
}

// ----- tray detection -----

/// Asks the session bus whether `name` has an owner. None = no D-Bus tool could answer.
fn name_has_owner(name: &str) -> Option<bool> {
    let sn = format!("string:{name}");
    let owned = |v: &[&str]| -> Vec<String> { v.iter().map(|x| x.to_string()).collect() };
    let attempts: [(&str, Vec<String>, &str); 3] = [
        (
            "busctl",
            owned(&["--user", "call", "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", "s", name]),
            "true",
        ),
        (
            "gdbus",
            owned(&["call", "--session", "--dest", "org.freedesktop.DBus", "--object-path", "/org/freedesktop/DBus", "--method", "org.freedesktop.DBus.NameHasOwner", name]),
            "true",
        ),
        (
            "dbus-send",
            owned(&["--session", "--print-reply", "--dest=org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus.NameHasOwner", sn.as_str()]),
            "boolean true",
        ),
    ];
    for (bin, args, yes) in attempts {
        if let Ok(o) = Command::new(bin).args(&args).stdin(Stdio::null()).stderr(Stdio::null()).output() {
            if o.status.success() {
                return Some(String::from_utf8_lossy(&o.stdout).contains(yes));
            }
        }
    }
    None
}

/// Some(true) when a StatusNotifier host (KDE, waybar, GNOME AppIndicator extension, ...) is running,
/// Some(false) when none is, None when it could not be determined.
#[cfg(all(unix, feature = "tray"))]
fn watcher_present() -> Option<bool> {
    let mut answered = false;
    for name in ["org.kde.StatusNotifierWatcher", "org.freedesktop.StatusNotifierWatcher"] {
        match name_has_owner(name) {
            Some(true) => return Some(true),
            Some(false) => answered = true,
            None => {}
        }
    }
    if answered {
        Some(false)
    } else {
        None
    }
}

#[cfg(all(unix, feature = "tray"))]
/// Background process: true when our tray icon is registered and a tray host is still running.
pub fn tray_available() -> bool {
    TRAY_UP.load(SeqCst) && watcher_present() != Some(false)
}

#[cfg(not(unix))]
pub fn tray_available() -> bool {
    false
}

#[cfg(unix)]
/// Any process: is a tray host (StatusNotifierWatcher) running on this desktop?
pub fn tray_host_running() -> bool {
    watcher_present() != Some(false)
}

#[cfg(not(unix))]
pub fn tray_host_running() -> bool {
    false
}

#[cfg(unix)]
/// After close-to-tray without a tray icon: say once, via notification, how to reopen the window.
pub fn warn_no_tray() {
    std::thread::spawn(|| {
        if tray_available() {
            return;
        }
        let _ = Command::new("notify-send")
            .args([
                "--app-name=Rustym",
                "--icon=rustym",
                "--",
                "Rustym is still running",
                "No system tray found. Launch Rustym again (or run: rustym --show) to reopen the window. rustym --quit stops it.",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

// ----- tray icon -----

#[cfg(all(unix, feature = "tray"))]
struct RustymTray {
    tx: Sender<Cmd>,
    win: Arc<WinCtl>,
}

/// The tray icon as an in-binary ARGB32 pixmap. Some StatusNotifier hosts (certain panels,
/// appindicator setups and some Wayland bars) never resolve the theme `IconName`, or cannot load
/// the installed SVG, and would show an empty slot. Shipping the pixels alongside the name makes
/// the icon show up everywhere, installed or not.
#[cfg(all(unix, feature = "tray"))]
static TRAY_PIXMAP: std::sync::LazyLock<ksni::Icon> = std::sync::LazyLock::new(|| {
    let img = image::load_from_memory_with_format(
        include_bytes!("../assets/icons/rustym-192.png"),
        image::ImageFormat::Png,
    )
    .expect("valid tray icon PNG");
    use image::GenericImageView;
    // Crop the transparent padding so the logo fills the tray slot instead of
    // looking tiny.
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut minx = w;
    let mut miny = h;
    let mut maxx = 0u32;
    let mut maxy = 0u32;
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            if rgba.get_pixel(x, y)[3] > 10 {
                found = true;
                if x < minx { minx = x; }
                if y < miny { miny = y; }
                if x > maxx { maxx = x; }
                if y > maxy { maxy = y; }
            }
        }
    }
    let img = if found {
        img.crop_imm(minx, miny, maxx - minx + 1, maxy - miny + 1)
    } else {
        img
    };
    let (width, height) = img.dimensions();
    let mut data = img.into_rgba8().into_vec();
    for pixel in data.chunks_exact_mut(4) {
        pixel.rotate_right(1); // RGBA -> ARGB
    }
    ksni::Icon {
        width: width as i32,
        height: height as i32,
        data,
    }
});

#[cfg(all(unix, feature = "tray"))]
impl ksni::Tray for RustymTray {
    fn id(&self) -> String {
        "rustym".into()
    }
    fn title(&self) -> String {
        "Rustym".into()
    }
    fn icon_name(&self) -> String {
        "rustym".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![TRAY_PIXMAP.clone()]
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        toggle_window(&self.win);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "Show / Hide".into(),
                activate: Box::new(|t: &mut RustymTray| toggle_window(&t.win)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Play / Pause".into(),
                activate: Box::new(|t: &mut RustymTray| {
                    let _ = t.tx.send(Cmd::Toggle);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Next".into(),
                activate: Box::new(|t: &mut RustymTray| {
                    let _ = t.tx.send(Cmd::Next);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Previous".into(),
                activate: Box::new(|t: &mut RustymTray| {
                    let _ = t.tx.send(Cmd::Prev);
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut RustymTray| {
                    let _ = t.tx.send(Cmd::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Registers the tray icon as soon as a tray host exists. Many sessions start the panel *after*
/// autostarted apps, so this waits instead of registering into the void and giving up.
#[cfg(all(unix, feature = "tray"))]
pub fn spawn_tray(tx: Sender<Cmd>, win: Arc<WinCtl>) {
    std::thread::spawn(move || {
        loop {
            match watcher_present() {
                Some(false) => std::thread::sleep(Duration::from_secs(2)),
                _ => break, // present, or unknown: register anyway
            }
        }
        ksni::TrayService::new(RustymTray { tx, win }).spawn();
        TRAY_UP.store(true, SeqCst);
        log(0, "tray", "tray icon registered");
    });
}

#[cfg(not(unix))]
pub fn warn_no_tray() {}

#[cfg(not(unix))]
pub fn spawn_tray(_tx: Sender<Cmd>, _win: Arc<WinCtl>) {}

// ----- single instance + remote control -----

/// Sends one command line to the running instance. Returns false when none is running.
#[cfg(unix)]
pub fn send_instance(cmd: &str) -> bool {
    if let Ok(mut s) = UnixStream::connect(lock_path()) {
        let _ = s.write_all(format!("{cmd}\n").as_bytes());
        return true;
    }
    false
}

/// Sends one command line to the running instance. Returns false when none is running.
#[cfg(not(unix))]
pub fn send_instance(_cmd: &str) -> bool {
    false
}

/// Background process: serves the control socket. Short one-word commands come from the CLI / second
/// launches; the window process keeps a connection open, sends `cmd <json>`, polls `state` and fetches
/// `queue` whenever the queue version changed.
#[cfg(unix)]
pub fn listen_instance(win: Arc<WinCtl>, tx: Sender<Cmd>, shared: Arc<Mutex<Shared>>) {
    let path = lock_path();
    let _ = std::fs::remove_file(&path);
    let Ok(l) = UnixListener::bind(&path) else { return };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(s) = s else { continue };
            let (win, tx, shared) = (win.clone(), tx.clone(), shared.clone());
            std::thread::spawn(move || {
                let Ok(mut w) = s.try_clone() else { return };
                for line in BufReader::new(s).lines() {
                    let Ok(line) = line else { break };
                    let line = line.trim();
                    if let Some(js) = line.strip_prefix("cmd ") {
                        if let Ok(c) = serde_json::from_str::<Cmd>(js) {
                            let _ = tx.send(c);
                        }
                        continue;
                    }
                    match line {
                        "state" => {
                            let j = serde_json::to_string(&*shared.lock().unwrap_or_else(|p| p.into_inner())).unwrap_or_default();
                            if writeln!(w, "{j}").is_err() {
                                break;
                            }
                        }
                        "queue" => {
                            let q = shared.lock().unwrap_or_else(|p| p.into_inner()).queue.clone();
                            let j = serde_json::to_string(&*q).unwrap_or_else(|_| "[]".into());
                            if writeln!(w, "{j}").is_err() {
                                break;
                            }
                        }
                        "toggle" => toggle_window(&win),
                        "hide" => hide_now(&win),
                        "playpause" => {
                            let _ = tx.send(Cmd::Toggle);
                        }
                        "next" => {
                            let _ = tx.send(Cmd::Next);
                        }
                        "prev" => {
                            let _ = tx.send(Cmd::Prev);
                        }
                        "quit" => {
                            let _ = tx.send(Cmd::Quit);
                        }
                        "ping" => {}
                        _ => show_now(&win), // "show", an empty line, or an older client
                    }
                }
            });
        }
    });
}

#[cfg(not(unix))]
pub fn listen_instance(_win: Arc<WinCtl>, _tx: Sender<Cmd>, _shared: Arc<Mutex<Shared>>) {}

/// Window process: connects to the background process. Returns a command sender and a state snapshot
/// that is refreshed ~10x per second (`repaint` is called when something visible changed). If the
/// background process goes away, this process exits too.
#[cfg(unix)]
pub fn connect_backend(repaint: Repaint) -> (Sender<Cmd>, Arc<Mutex<Shared>>) {
    let (tx, rx) = channel::<Cmd>();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let sh = shared.clone();
    std::thread::spawn(move || {
        let mut stream = None;
        for _ in 0..50 {
            if let Ok(s) = UnixStream::connect(lock_path()) {
                stream = Some(s);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let Some(stream) = stream else { std::process::exit(1) };
        let Ok(mut w) = stream.try_clone() else { std::process::exit(1) };
        let mut r = BufReader::new(stream);
        let mut queue: Arc<Vec<Track>> = Arc::new(vec![]);
        let mut queue_ver = u64::MAX;
        let mut last_sig: (Option<String>, bool, bool, bool, u64, usize) = (None, false, false, false, 0, 0);
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(c) => {
                    if let Ok(j) = serde_json::to_string(&c) {
                        if writeln!(w, "cmd {j}").is_err() {
                            std::process::exit(0);
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if writeln!(w, "state").is_err() {
                std::process::exit(0);
            }
            let mut line = String::new();
            match r.read_line(&mut line) {
                Ok(0) | Err(_) => std::process::exit(0),
                Ok(_) => {}
            }
            let Ok(mut st) = serde_json::from_str::<Shared>(line.trim()) else { continue };
            if st.queue_ver != queue_ver {
                if writeln!(w, "queue").is_err() {
                    std::process::exit(0);
                }
                let mut ql = String::new();
                match r.read_line(&mut ql) {
                    Ok(0) | Err(_) => std::process::exit(0),
                    Ok(_) => {}
                }
                if let Ok(v) = serde_json::from_str::<Vec<Track>>(ql.trim()) {
                    queue = Arc::new(v);
                    queue_ver = st.queue_ver;
                }
            }
            st.queue = queue.clone();
            let sig = (st.current.as_ref().map(|t| t.id.clone()), st.playing, st.paused, st.loading, st.queue_ver, st.error.len());
            if sig != last_sig {
                last_sig = sig;
                repaint();
            }
            *sh.lock().unwrap_or_else(|p| p.into_inner()) = st;
        }
    });
    (tx, shared)
}

#[cfg(not(unix))]
pub fn connect_backend(_repaint: Repaint) -> (Sender<Cmd>, Arc<Mutex<Shared>>) {
    let cfg = Config::load();
    let (cmd, shared) = spawn_engine(cfg.volume, Arc::new(|| {}));
    let _ = cmd.send(Cmd::Shuffle(cfg.shuffle));
    let _ = cmd.send(Cmd::SetRepeat(cfg.repeat));
    let _ = cmd.send(Cmd::Autoplay(cfg.autoplay));
    let _ = cmd.send(Cmd::SetFx(cfg.fx.clone()));
    let win = Arc::new(WinCtl::new());
    #[cfg(feature = "mpris")]
    crate::mpris::spawn(cmd.clone(), shared.clone(), win);
    (cmd, shared)
}

#[cfg(test)]
mod queue_suggestion_tests {
    use super::*;

    fn tr(id: &str) -> Track {
        Track { id: id.into(), title: id.into(), ..Default::default() }
    }

    #[test]
    fn radio_seed_maps_playlists_and_mixes() {
        assert_eq!(radio_seed_for("VLPL123").as_deref(), Some("RDAMPLPL123"));
        assert_eq!(radio_seed_for("OLAK5uy_abc").as_deref(), Some("RDAMPLOLAK5uy_abc"));
        assert_eq!(radio_seed_for("RDCLAK5uy_x").as_deref(), Some("RDCLAK5uy_x"));
        assert_eq!(radio_seed_for("VL"), None);
    }

    #[test]
    fn suggestions_go_after_every_two_playlist_tracks() {
        let mut q: Vec<Track> = (0..7).map(|i| tr(&format!("p{i}"))).collect();
        let pivot = 0; // the playing track
        assert_eq!(suggestion_slots(&q, pivot), vec![2, 4, 6]);
        let fresh: Vec<Track> = (0..2).map(|i| tr(&format!("s{i}"))).collect();
        assert_eq!(interleave_suggestions(&mut q, pivot, fresh), 2);
        let ids: Vec<&str> = q.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["p0", "p1", "s0", "p2", "p3", "s1", "p4", "p5", "p6"]);
        assert!(q[2].suggested && q[5].suggested);
        // A later top-up carries on after the last suggestion already in place.
        assert_eq!(suggestion_slots(&q, pivot), vec![8]);
    }

    #[test]
    fn autoplay_rows_are_not_suggestion_slots() {
        let mut q: Vec<Track> = (0..5).map(|i| tr(&format!("p{i}"))).collect();
        let mut a = tr("a0");
        a.autoplay = true;
        q.push(a);
        assert_eq!(suggestion_slots(&q, 0), vec![2, 4]);
    }
}
