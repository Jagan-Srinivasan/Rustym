//! Lyrics: time-synced from LRCLIB, with YouTube Music and lyrics.ovh as plain-text fallbacks.

use crate::engine::{config_dir, log, Track};
use crate::ytm;
use serde_json::Value;
use std::time::Duration;

fn lyrics_cache_path() -> std::path::PathBuf {
    config_dir().join("lyrics_cache.json")
}

fn cache_key(t: &Track) -> String {
    format!("{}:{}", t.id, t.dur.map(|d| d.round() as i64).unwrap_or(0))
}

pub fn cache_load(t: &Track) -> Option<Lyrics> {
    let text = std::fs::read_to_string(lyrics_cache_path()).ok()?;
    let map: std::collections::BTreeMap<String, Lyrics> = serde_json::from_str(&text).ok()?;
    map.get(&cache_key(t)).cloned()
}

pub fn cache_save(t: &Track, l: &Lyrics) {
    let path = lyrics_cache_path();
    let mut map: std::collections::BTreeMap<String, Lyrics> =
        std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    map.insert(cache_key(t), l.clone());
    if let Ok(s) = serde_json::to_string(&map) {
        let _ = std::fs::write(&path, s);
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Word {
    pub t: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Line {
    pub t: f64,
    pub text: String,
    /// Word-level timings (start seconds + text), when the source provides them.
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Lyrics {
    /// Time-synced lines (empty when only plain text is available).
    pub synced: Vec<Line>,
    pub plain: String,
    pub source: String,
}

/// Strips "(Official Video)", "[Lyrics]", "- Remastered 2011" and similar noise.
pub fn clean_title(t: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for ch in t.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.split(" | ").next().unwrap_or("").trim();
    let out = out.split(" - ").next().unwrap_or("").trim();
    let out = out.strip_suffix("- Topic").unwrap_or(out).trim().to_string();
    if out.is_empty() {
        t.trim().to_string()
    } else {
        out
    }
}

fn parse_ttml_time(s: &str) -> Option<f64> {
    let s = s.trim();
    // supports HH:MM:SS.mmm or MM:SS.mmm or seconds
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        1 => parts[0].parse::<f64>().ok(),
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let sec: f64 = parts[1].parse().ok()?;
            Some(m * 60.0 + sec)
        }
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let sec: f64 = parts[2].parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + sec)
        }
        _ => None,
    }
}

/// Parses a TTML document (Boidu/Better Lyrics) into synced lines with word timings.
pub fn parse_ttml(s: &str) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    // find <p ...>...</p>
    let mut i = 0;
    while let Some(p_start) = s[i..].find("<p") {
        let abs = i + p_start;
        let p_end = match s[abs..].find("</p>") {
            Some(x) => abs + x,
            None => break,
        };
        let tag_end = s[abs..].find('>').map(|x| abs + x).unwrap_or(abs);
        let tag = &s[abs..=tag_end];
        let begin = attr(tag, "begin").as_deref().and_then(parse_ttml_time).unwrap_or(0.0);
        let end = attr(tag, "end").as_deref().and_then(parse_ttml_time).unwrap_or(begin + 3.0);
        let body = &s[tag_end + 1..p_end];
        // parse spans
        let mut words: Vec<Word> = vec![];
        let mut text = String::new();
        let mut j = 0;
        while let Some(sp) = body[j..].find("<span") {
            let a = j + sp;
            let sp_end = match body[a..].find('>') {
                Some(x) => a + x,
                None => break,
            };
            let span_tag = &body[a..=sp_end];
            let wbegin = attr(span_tag, "begin").as_deref().and_then(parse_ttml_time).unwrap_or(begin);
            let wend = attr(span_tag, "end").as_deref().and_then(parse_ttml_time).unwrap_or(wbegin + 0.3);
            let close = body[sp_end + 1..].find("</span>").map(|x| sp_end + 1 + x).unwrap_or(body.len());
            let wtext = &body[sp_end + 1..close];
            let wtext = wtext.replace("<br/>", "\n").replace("<br />", "\n");
            // strip any nested tags
            let wtext = strip_tags(&wtext);
            text.push_str(&wtext);
            words.push(Word { t: wbegin, end: wend, text: wtext });
            j = close + 7;
        }
        if words.is_empty() {
            let t = strip_tags(body);
            text = t.clone();
            if !t.trim().is_empty() {
                out.push(Line { t: begin, text: t, words: vec![] });
            }
        } else {
            if !text.trim().is_empty() {
                out.push(Line { t: begin, text: text.trim().to_string(), words });
            }
        }
        let _ = end;
        i = p_end + 4;
    }
    out.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    // find name="..." or name='...'
    let needle = format!("{}=", name);
    let idx = tag.find(&needle)?;
    let rest = &tag[idx + needle.len()..];
    let rest = rest.trim_start();
    let q = rest.chars().next()?;
    if q != '"' && q != '\'' { return None; }
    let end = rest[1..].find(q)?;
    Some(rest[1..=end].to_string())
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth = (depth - 1).max(0),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    // decode basic entities
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
}

fn first_artist(a: &str) -> String {
    a.split(',').next().unwrap_or(a).split(" & ").next().unwrap_or(a).trim().to_string()
}

fn stamp_to_sec(tag: &str) -> Option<f64> {
    let (m, sec) = tag.split_once(':')?;
    let m: f64 = m.trim().parse().ok()?;
    let sec: f64 = sec.trim().parse().ok()?;
    Some(m * 60.0 + sec)
}

/// Parses `[mm:ss.xx] text` lines, including enhanced LRC word timestamps `<mm:ss.xx>`.
pub fn parse_lrc(s: &str) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    for raw in s.lines() {
        let mut rest = raw.trim();
        let mut stamps: Vec<f64> = vec![];
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            if let Some(t) = stamp_to_sec(tag) {
                stamps.push(t);
            }
            rest = rest[end + 1..].trim_start();
        }
        // parse inline word timestamps <mm:ss.xx>
        let mut words: Vec<Word> = vec![];
        let mut text = String::new();
        let mut i = 0;
        let chars: Vec<char> = rest.chars().collect();
        while i < chars.len() {
            if chars[i] == '<' {
                if let Some(rel) = rest[i..].find('>') {
                    let tag = &rest[i + 1..i + rel];
                    if let Some(t) = stamp_to_sec(tag) {
                        // collect following text until next < or end
                        let after = i + rel + 1;
                        let next = rest[after..].find('<').map(|x| after + x).unwrap_or(rest.len());
                        let wtext = rest[after..next].to_string();
                        words.push(Word { t, end: 0.0, text: wtext.clone() });
                        text.push_str(&wtext);
                        i = next;
                        continue;
                    }
                }
            }
            text.push(chars[i]);
            i += 1;
        }
        // fill word end times
        for k in 0..words.len() {
            words[k].end = words.get(k + 1).map(|w| w.t).unwrap_or(stamps.first().copied().unwrap_or(0.0) + 5.0);
        }
        let line_text = if text.trim().is_empty() { rest.to_string() } else { text };
        for t in stamps {
            out.push(Line { t, text: line_text.clone(), words: words.clone() });
        }
    }
    out.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Index of the line being sung at `pos` seconds (with `offset_ms` added to the clock).
pub fn current(lines: &[Line], pos: f64, offset_ms: i32) -> Option<usize> {
    let p = pos + offset_ms as f64 / 1000.0;
    let n = lines.partition_point(|l| l.t <= p);
    if n == 0 {
        None
    } else {
        Some(n - 1)
    }
}

fn get_json(url: &str, query: &[(&str, String)]) -> Result<Value, String> {
    let mut req = ureq::get(url)
        .timeout(Duration::from_secs(12))
        .set("User-Agent", concat!("Rustym/", env!("CARGO_PKG_VERSION"), " (https://github.com/rustym)"));
    for (k, v) in query {
        req = req.query(k, v);
    }
    match req.call() {
        Ok(r) => r.into_json::<Value>().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(c, _)) => Err(format!("HTTP {c}")),
        Err(e) => Err(format!("network error: {e}")),
    }
}

fn from_lrclib(v: &Value) -> Option<Lyrics> {
    let synced = v["syncedLyrics"].as_str().map(parse_lrc).unwrap_or_default();
    let plain = v["plainLyrics"].as_str().unwrap_or("").to_string();
    if synced.is_empty() && plain.trim().is_empty() {
        return None;
    }
    Some(Lyrics { synced, plain, source: "LRCLIB".into() })
}

fn lrclib(title: &str, artist: &str, album: &str, dur: Option<f64>) -> Option<Lyrics> {
    let mut q = vec![("track_name", title.to_string()), ("artist_name", artist.to_string())];
    if !album.is_empty() {
        q.push(("album_name", album.to_string()));
    }
    if let Some(d) = dur {
        q.push(("duration", format!("{}", d.round() as i64)));
    }
    if let Ok(v) = get_json("https://lrclib.net/api/get", &q) {
        if let Some(l) = from_lrclib(&v) {
            return Some(l);
        }
    }
    // looser search; prefer a synced hit whose length is close to ours
    let q = vec![("track_name", title.to_string()), ("artist_name", artist.to_string())];
    let v = get_json("https://lrclib.net/api/search", &q).ok()?;
    let arr = v.as_array()?;
    let mut best: Option<(&Value, f64)> = None;
    for item in arr {
        let has_sync = item["syncedLyrics"].as_str().map(|s| !s.is_empty()).unwrap_or(false);
        let d = item["duration"].as_f64().unwrap_or(0.0);
        let diff = dur.map(|x| (x - d).abs()).unwrap_or(0.0);
        let score = diff + if has_sync { 0.0 } else { 1000.0 };
        if best.map_or(true, |(_, s)| score < s) {
            best = Some((item, score));
        }
    }
    best.and_then(|(v, _)| from_lrclib(v))
}

fn limusic_lyrics(video_id: &str) -> Option<Lyrics> {
    if video_id.is_empty() || video_id.len() != 11 { return None; }
    let url = format!("https://lyrics.limusic.app/v1/lyrics/{}", video_id);
    let v: Value = ureq::get(&url)
        .timeout(Duration::from_secs(12))
        .set("User-Agent", concat!("Rustym/", env!("CARGO_PKG_VERSION")))
        .call().ok()?
        .into_json().ok()?;
    if v.get("error").is_some() { return None; }
    let lines = v["lines"].as_array()?;
    if lines.is_empty() { return None; }
    let mut synced: Vec<Line> = vec![];
    for l in lines {
        let t = l["time_ms"].as_f64().unwrap_or(0.0) / 1000.0;
        let text = l["text"].as_str().unwrap_or("").to_string();
        let mut words: Vec<Word> = vec![];
        if let Some(ws) = l["words"].as_array() {
            for w in ws {
                words.push(Word {
                    t: w["start_ms"].as_f64().unwrap_or(0.0) / 1000.0,
                    end: w["end_ms"].as_f64().unwrap_or(0.0) / 1000.0,
                    text: w["text"].as_str().unwrap_or("").to_string(),
                });
            }
        }
        synced.push(Line { t, text, words });
    }
    synced.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    Some(Lyrics { synced, plain: String::new(), source: "Limusic Lyrics".into() })
}

fn boidu(title: &str, artist: &str, album: &str, dur: Option<f64>, video_id: &str) -> Option<Lyrics> {
    let mut url = format!("https://api.betterlyrics.org/getLyrics?s={}&a={}", ytm::enc(title), ytm::enc(artist));
    if !album.is_empty() { url.push_str(&format!("&al={}", ytm::enc(album))); }
    if let Some(d) = dur { url.push_str(&format!("&d={}", d.round() as i64)); }
    if !video_id.is_empty() { url.push_str(&format!("&videoId={}", video_id)); }
    let v: Value = ureq::get(&url)
        .timeout(Duration::from_secs(12))
        .set("User-Agent", concat!("Rustym/", env!("CARGO_PKG_VERSION")))
        .call().ok()?
        .into_json().ok()?;
    let ttml = v["ttml"].as_str()?;
    if ttml.trim().is_empty() { return None; }
    let synced = parse_ttml(ttml);
    if synced.is_empty() { return None; }
    Some(Lyrics { synced, plain: String::new(), source: "Boidu".into() })
}

pub fn fetch(t: &Track) -> Result<Lyrics, String> {
    // cache first
    if let Some(c) = cache_load(t) {
        log(0, "lyrics", format!("cache hit: {} lines for {} - {}", c.synced.len(), t.artist, t.title));
        return Ok(c);
    }
    let title = clean_title(&t.title);
    let artist = first_artist(&t.artist);
    let video_id = if t.local.is_empty() { t.id.clone() } else { String::new() };

    // collect candidates; prefer synced over plain, word-timed over line-only
    let mut candidates: Vec<Lyrics> = vec![];

    if t.local.is_empty() {
        if let Some(l) = limusic_lyrics(&video_id) { candidates.push(l); }
    }
    if let Some(l) = boidu(&title, &artist, &t.album, t.dur, &video_id) { candidates.push(l); }
    if let Some(l) = lrclib(&title, &artist, &t.album, t.dur) { candidates.push(l); }
    if t.local.is_empty() {
        if let Ok(p) = ytm::lyrics(&t.id) {
            candidates.push(Lyrics { synced: vec![], plain: p, source: "YouTube Music".into() });
        }
    }
    let url = format!("https://api.lyrics.ovh/v1/{}/{}", ytm::enc(&artist), ytm::enc(&title));
    if let Ok(v) = get_json(&url, &[]) {
        if let Some(s) = v["lyrics"].as_str() {
            if !s.trim().is_empty() {
                candidates.push(Lyrics { synced: vec![], plain: s.to_string(), source: "lyrics.ovh".into() });
            }
        }
    }

    // pick best: synced preferred; among synced prefer word-timed; then first by order
    let mut synced_best: Option<Lyrics> = None;
    let mut plain_best: Option<Lyrics> = None;
    for l in candidates {
        if !l.synced.is_empty() {
            let has_words = l.synced.iter().any(|ln| !ln.words.is_empty());
            match &synced_best {
                None => synced_best = Some(l),
                Some(prev) => {
                    let prev_words = prev.synced.iter().any(|ln| !ln.words.is_empty());
                    if has_words && !prev_words { synced_best = Some(l); }
                }
            }
        } else if !l.plain.trim().is_empty() && plain_best.is_none() {
            plain_best = Some(l);
        }
    }

    let result = synced_best.or(plain_best).ok_or_else(|| "No lyrics found for this song.".to_string())?;
    cache_save(t, &result);
    log(0, "lyrics", format!("{}: {} synced lines for {} - {}", result.source, result.synced.len(), artist, title));
    Ok(result)
}
