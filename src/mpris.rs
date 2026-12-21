//! Media keys and "now playing" on the desktop (MPRIS over D-Bus), via souvlaki.

use crate::engine::{Cmd, Shared, WinCtl};
use std::sync::{mpsc::Sender, Arc, Mutex};

#[cfg(feature = "mpris")]
pub fn spawn(tx: Sender<Cmd>, shared: Arc<Mutex<Shared>>, win: Arc<WinCtl>) {
    use crate::engine::{log, show_now};
    use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPosition, PlatformConfig};
    use std::time::Duration;

    std::thread::spawn(move || {
        #[cfg(windows)]
        let hwnd = {
            // Windows media controls need the HWND of the main window; it is set
            // when the egui window is created, shortly after this thread starts.
            let mut h = crate::engine::hwnd();
            for _ in 0..100 {
                if !h.is_null() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
                h = crate::engine::hwnd();
            }
            if h.is_null() {
                log(1, "mpris", "media keys unavailable: no window handle");
                return;
            }
            Some(h)
        };
        #[cfg(not(windows))]
        let hwnd = None;
        let cfg = PlatformConfig { dbus_name: "rustym", display_name: "Rustym", hwnd };
        let mut mc = match MediaControls::new(cfg) {
            Ok(m) => m,
            Err(e) => {
                log(1, "mpris", format!("media keys unavailable: {e:?}"));
                return;
            }
        };
        let tx2 = tx.clone();
        let sh2 = shared.clone();
        let attached = mc.attach(move |ev: MediaControlEvent| match ev {
            MediaControlEvent::Toggle => {
                let _ = tx2.send(Cmd::Toggle);
            }
            MediaControlEvent::Play => {
                let paused = sh2.lock().map(|s| s.paused || !s.playing).unwrap_or(true);
                if paused {
                    let _ = tx2.send(Cmd::Toggle);
                }
            }
            MediaControlEvent::Pause => {
                let playing = sh2.lock().map(|s| s.playing && !s.paused).unwrap_or(false);
                if playing {
                    let _ = tx2.send(Cmd::Toggle);
                }
            }
            MediaControlEvent::Next => {
                let _ = tx2.send(Cmd::Next);
            }
            MediaControlEvent::Previous => {
                let _ = tx2.send(Cmd::Prev);
            }
            MediaControlEvent::SetPosition(MediaPosition(d)) => {
                let _ = tx2.send(Cmd::Seek(d.as_secs_f64()));
            }
            MediaControlEvent::Seek(souvlaki::SeekDirection::Forward) => {
                let _ = tx2.send(Cmd::SeekBy(10.0));
            }
            MediaControlEvent::Seek(souvlaki::SeekDirection::Backward) => {
                let _ = tx2.send(Cmd::SeekBy(-10.0));
            }
            MediaControlEvent::SeekBy(dir, dur) => {
                let delta = if matches!(dir, souvlaki::SeekDirection::Forward) {
                    dur.as_secs_f64()
                } else {
                    -dur.as_secs_f64()
                };
                let _ = tx2.send(Cmd::SeekBy(delta));
            }
            MediaControlEvent::SetVolume(v) => {
                let _ = tx2.send(Cmd::Volume((v * 100.0).clamp(0.0, 100.0) as f32));
            }
            MediaControlEvent::Raise => {
                show_now(&win);
            }
            _ => {}
        });
        if let Err(e) = attached {
            log(1, "mpris", format!("could not attach media-key handler: {e:?}"));
            return;
        }
        let mut last_id = String::new();
        let mut last_state = (false, false);
        loop {
            std::thread::sleep(Duration::from_millis(700));
            let s = match shared.lock() {
                Ok(s) => s.clone(),
                Err(_) => continue,
            };
            let id = s.current.as_ref().map(|t| t.id.clone()).unwrap_or_default();
            if id != last_id {
                last_id = id.clone();
                if let Some(t) = s.current.as_ref() {
                    let cover = if t.local.is_empty() {
                        let base = if t.thumb.is_empty() {
                            format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", t.id)
                        } else {
                            t.thumb.clone()
                        };
                        Some(cover_url_mpris(&base))
                    } else {
                        Some(format!("file://{}", t.local.replace(' ', "%20")))
                    };
                    let _ = mc.set_metadata(MediaMetadata {
                        title: Some(t.title.as_str()),
                        artist: Some(t.artist.as_str()),
                        album: if t.album.is_empty() { None } else { Some(t.album.as_str()) },
                        cover_url: cover.as_deref(),
                        duration: t.dur.map(Duration::from_secs_f64),
                    });
                }
                last_state = (s.playing, s.paused);
            }
            // Keep the playback position fresh for shells that poll MPRIS.
            if last_state != (s.playing, s.paused) || s.playing {
                last_state = (s.playing, s.paused);
                let _ = mc.set_playback(playback(&s));
            }
        }
    });
}

#[cfg(feature = "mpris")]
fn playback(s: &Shared) -> souvlaki::MediaPlayback {
    use souvlaki::{MediaPlayback, MediaPosition};
    use std::time::Duration;
    if !s.playing {
        return MediaPlayback::Stopped;
    }
    let progress = Some(MediaPosition(Duration::from_secs_f64(s.pos.max(0.0))));
    if s.paused {
        MediaPlayback::Paused { progress }
    } else {
        MediaPlayback::Playing { progress }
    }
}

#[cfg(not(feature = "mpris"))]
pub fn spawn(_tx: Sender<Cmd>, _shared: Arc<Mutex<Shared>>, _win: Arc<WinCtl>) {}


#[cfg(feature = "mpris")]
fn cover_url_mpris(url: &str) -> String {
    // Rewrite googleusercontent-style URLs to a 512 px square, like Limusic's cover_url.
    let b = url.as_bytes();
    let mut replaced = false;
    let mut buf = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' && i + 1 < b.len() && b[i+1] == b'w' && i + 2 < b.len() && b[i+2].is_ascii_digit() {
            let mut j = i + 2;
            while j < b.len() && b[j].is_ascii_digit() { j += 1; }
            if j < b.len() && b[j] == b'-' && j + 2 < b.len() && b[j+1] == b'h' && b[j+2].is_ascii_digit() {
                let mut k = j + 2;
                while k < b.len() && b[k].is_ascii_digit() { k += 1; }
                buf.push_str("=w512-h512");
                i = k;
                replaced = true;
                continue;
            }
        }
        if b[i] == b'=' && i + 1 < b.len() && b[i+1] == b's' && i + 2 < b.len() && b[i+2].is_ascii_digit() {
            let mut j = i + 2;
            while j < b.len() && b[j].is_ascii_digit() { j += 1; }
            buf.push_str("=s512");
            i = j;
            replaced = true;
            continue;
        }
        buf.push(b[i] as char);
        i += 1;
    }
    if replaced { buf } else { url.to_owned() }
}
