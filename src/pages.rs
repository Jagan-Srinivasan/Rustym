//! v0.4 UI: native search with suggestions, album / artist / playlist pages, queue panel,
//! synced lyrics, sound effects + sleep timer, history, stats, local files, shortcuts.
//! (Child module of main.rs, so it can use the app's private types and widgets.)

use super::*;

fn fmt_hms(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m) = (s / 3600, (s % 3600) / 60);
    if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

/// Artwork with a soft, breathing accent halo behind it while playing.
fn glow_art(ui: &mut egui::Ui, th: Theme, src: &str, art: Rect, playing: bool) {
    let _ = (th, playing);
    thumb(ui, src, art, 24.0);
}

/// Filled accent pill for Play all (the hero action button), with a play icon.
pub(crate) fn play_pill(th: Theme, label: &str) -> egui::Button<'static> {
    egui::Button::new(icon_text(ic::PLAY, label, 14.0, on_accent(th)))
        .fill(th.accent)
        .rounding(19.0)
        .min_size(Vec2::new(0.0, 38.0))
}

/// Material 3 tonal icon button (heart / lyrics / vinyl / visualiser / add / queue).
/// `glyph` is a Material Icons code point.
fn ring_btn(ui: &mut egui::Ui, th: Theme, glyph: &str, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let ak = anim_bool(ui, resp.id.with("a"), active);
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let p = ui.painter().clone();
    let c = rect.center();
    let fill = lerp_col(lerp_col(th.card2, lerp_col(th.card2, th.text, 0.08), k), th.accent, ak);
    p.circle_filled(c, 18.0, fill);
    if ak < 0.99 {
        p.circle_stroke(c, 18.0, Stroke::new(1.0_f32, lerp_col(outline(th), th.accent, ak)));
    }
    if press > 0.01 {
        p.circle_filled(c, 18.0, th.text.gamma_multiply(0.06 * press * (1.0 - ak)));
    }
    let col = lerp_col(lerp_col(th.dim2, th.text, k), on_accent(th), ak);
    p.text(c, Align2::CENTER_CENTER, glyph, icon_font(18.0), col);
    ripple(ui, &resp, rect, 18.0, th.accent);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// A Material vinyl record with rounded grooves, a rotating sheen, an accent label
/// and an animated mini equaliser underneath.
fn vinyl(ui: &mut egui::Ui, th: Theme, size: f32, playing: bool, levels: &[f32]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(size, size + 64.0), Sense::hover());
    let p = ui.painter_at(rect);
    let c = Pos2::new(rect.center().x, rect.top() + size / 2.0);
    let r = size / 2.0;
    let t = ui.ctx().input(|i| i.time) as f32;
    p.circle_filled(c, r, Color32::from_rgb(20, 18, 22));
    for i in 1..7 {
        let rr = r * (0.30 + 0.64 * i as f32 / 7.0);
        p.circle_stroke(c, rr, Stroke::new(1.0_f32, Color32::from_white_alpha(10)));
    }
    p.circle_stroke(c, r - 1.0, Stroke::new(1.5_f32, th.accent.gamma_multiply(0.22)));
    // Sheen wedge rotates while playing.
    let a0 = if playing { t * 0.9 } else { 0.6 };
    for k in 0..10 {
        let a = a0 + k as f32 * 0.05;
        let (s, co) = a.sin_cos();
        let r1 = r * 0.36;
        let r2 = r * (0.88 + 0.03 * (k % 3) as f32);
        let fade = (1.0 - k as f32 / 10.0) * 0.11;
        p.line_segment(
            [Pos2::new(c.x + co * r1, c.y + s * r1), Pos2::new(c.x + co * r2, c.y + s * r2)],
            Stroke::new(2.0_f32, Color32::from_white_alpha((fade * 255.0) as u8)),
        );
    }
    // Accent label with a music note, plus the spindle.
    p.circle_filled(c, r * 0.30, th.accent);
    p.text(Pos2::new(c.x, c.y - 1.0), Align2::CENTER_CENTER, ic::NOTE, icon_font((r * 0.30).clamp(12.0, 28.0)), on_accent(th));


    // Mini equaliser underneath: accent bars while playing, a calm dim wave when paused.
    let n = 32;
    let gap = 3.0;
    let bw = ((rect.width() - gap * (n as f32 - 1.0)) / n as f32).max(1.0);
    let base = rect.bottom() - 30.0;
    let silent = levels.is_empty() || (levels.iter().sum::<f32>() / levels.len() as f32) < 0.04;
    for i in 0..n {
        let (h, col) = if silent {
            let ph = t * 1.6 + i as f32 * 0.34;
            (5.0 + 8.0 * (0.5 + 0.5 * ph.sin()), th.text.gamma_multiply(0.13))
        } else {
            let v = levels.get(i * BANDS / n).copied().unwrap_or(0.05);
            ((v * 34.0).max(4.0), th.accent.gamma_multiply(0.45 + 0.55 * v))
        };
        let x = rect.left() + i as f32 * (bw + gap);
        let rr = Rect::from_min_max(Pos2::new(x, base - h), Pos2::new(x + bw, base));
        p.rect_filled(rr, bw / 2.0, col);
    }
    if silent {
        ui.ctx().request_repaint_after(Duration::from_millis(90));
    }
}

/// Album / artist / playlist / song tile: Material card with rounded cover and FAB.
pub fn media_card(ui: &mut egui::Ui, th: Theme, c: &ytm::Card, w: f32) -> egui::Response {
    let pad = 10.0;
    let h = w + 54.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let p = ui.painter().clone();
    if k > 0.01 {
        soft_shadow(&p, rect.shrink(4.0), 20.0, (80.0 * k) as u8, 4.0 + 4.0 * k, 18.0);
    }
    p.rect_filled(rect, 20.0, lerp_col(th.card, th.card2, k));
    let img = Rect::from_min_size(rect.min + Vec2::splat(pad), Vec2::splat(w - pad * 2.0));
    let rad = if c.kind == ytm::Kind::Artist { (w - pad * 2.0) / 2.0 } else { 16.0 };
    if c.thumb.is_empty() {
        p.rect_filled(img, rad, th.card2);
        p.text(img.center(), Align2::CENTER_CENTER, ic::ALBUM, icon_font(40.0), th.dim);
    } else {
        cover_image(ui, &c.thumb, img, rad);
    }
    let p = ui.painter().clone();
    if c.kind != ytm::Kind::Artist {
        if k > 0.01 {
            p.rect_filled(img, 16.0, Color32::from_black_alpha((50.0 * k) as u8));
        }
        play_bubble(&p, th, img.right_bottom() + Vec2::new(-28.0, -28.0 + 8.0 * (1.0 - k)), k);
    }
    if press > 0.01 {
        p.rect_filled(rect, 20.0, Color32::from_black_alpha((18.0 * press) as u8));
    }
    let tw = w - 22.0;
    ellipsis_text(&p, Pos2::new(rect.left() + 11.0, img.bottom() + 20.0), &c.title, medium_id(14.0), th.text, tw);
    ellipsis_text(&p, Pos2::new(rect.left() + 11.0, img.bottom() + 38.0), &c.sub, FontId::proportional(12.5), th.dim, tw);
    ripple(ui, &resp, rect, 20.0, th.text);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

impl Rustym {
    // ---------------- small helpers ----------------

    /// Runs `f` on a worker thread and posts its message back to the UI.
    pub(crate) fn bg(&self, ctx: &egui::Context, f: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.msg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let m = f();
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    /// Same, without a context (the UI repaints a few times a second anyway).
    fn bgn(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.msg_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
    }

    pub(crate) fn pill(&self, ui: &mut egui::Ui, text: &str, active: bool) -> egui::Response {
        chip(ui, self.theme, "", text, active)
    }

    pub(crate) fn yt_removable(&self) -> bool {
        matches!(self.view, View::Remote(_)) && self.cfg.signed_in
    }

    // ---------------- background fetches ----------------

    pub(crate) fn fetch_home(&mut self, ctx: &egui::Context) {
        if self.home_loading {
            return;
        }
        self.home_loading = true;
        self.bg(ctx, || match ytm::home() {
            Ok(v) => Msg::Home(v),
            Err(e) => Msg::HomeErr(e),
        });
    }

    /// Loads the Google account's name and picture for the sidebar, home page and settings.
    pub(crate) fn fetch_account(&mut self, ctx: &egui::Context) {
        if !self.cfg.signed_in {
            return;
        }
        self.bg(ctx, || match ytm::account() {
            Ok((n, ph)) => Msg::Account(n, ph),
            Err(e) => {
                log(1, "account", &e);
                Msg::Account(String::new(), String::new())
            }
        });
    }

    pub(crate) fn fetch_liked_ids(&mut self, ctx: &egui::Context) {
        if !self.cfg.signed_in {
            return;
        }
        self.bg(ctx, || match ytm::liked() {
            Ok(v) => Msg::LikedIds(v.into_iter().map(|t| t.id).collect()),
            Err(e) => {
                log(1, "likes", &e);
                // offline / failed: fall back to the saved copy instead of forgetting every like
                Msg::LikedIds(liked_cache_load().into_iter().map(|t| t.id).collect())
            }
        });
    }

    pub(crate) fn fetch_cards(&mut self, ctx: &egui::Context, k: u8) {
        if !self.cfg.signed_in {
            return;
        }
        self.lib_loading = true;
        self.lib_err.clear();
        self.bg(ctx, move || {
            let r = if k == 0 { ytm::library_albums() } else { ytm::library_artists() };
            match r {
                Ok(v) => Msg::Cards(k, v),
                Err(e) => Msg::CardsErr(k, e),
            }
        });
    }

    pub(crate) fn fetch_history(&mut self, ctx: &egui::Context) {
        if !self.cfg.signed_in {
            self.hist_local = true;
            return;
        }
        self.hist_loading = true;
        self.hist_err.clear();
        self.bg(ctx, || match ytm::history() {
            Ok(v) => Msg::History(v),
            Err(e) => Msg::HistoryErr(e),
        });
    }

    pub(crate) fn scan_local(&mut self, ctx: &egui::Context) {
        self.loading = true;
        let dirs = self.cfg.local_dirs.clone();
        self.bg(ctx, move || Msg::Local(local::scan(&dirs)));
    }

    pub(crate) fn fetch_lyrics(&mut self, ctx: &egui::Context) {
        let Some(t) = self.snap.current.clone() else { return };
        self.lyrics_for = t.id.clone();
        self.lyrics = None;
        self.lyrics_err.clear();
        self.lyrics_loading = true;
        self.lyric_cur = None;
        self.bg(ctx, move || match lyrics::fetch(&t) {
            Ok(l) => Msg::Lyrics(t.id.clone(), l),
            Err(e) => Msg::LyricsErr(t.id.clone(), e),
        });
    }

    /// Songs for a search phrase (native first, yt-dlp as a fallback). Used by the mixes.
    pub(crate) fn start_query(&mut self, ctx: &egui::Context, label: String, query: String) {
        self.loading = true;
        self.status.clear();
        self.label = label;
        self.req += 1;
        let id = self.req;
        self.bg(ctx, move || {
            let r = ytm::search(&query, 1).map(|o| o.songs).or_else(|e1| {
                let args = vec![
                    "--flat-playlist".to_string(),
                    "--dump-json".to_string(),
                    "--no-warnings".to_string(),
                    format!("ytsearch30:{query}"),
                ];
                run_ytdlp(args).map_err(|e2| format!("{e1} | yt-dlp: {e2}"))
            });
            match r {
                Ok(t) => Msg::Results(id, t),
                Err(e) => Msg::Error(id, e),
            }
        });
    }

    pub(crate) fn run_search(&mut self, ctx: &egui::Context) {
        let q = self.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.show_sug = false;
        self.suggestions.clear();
        self.sug_dirty = false;
        match ytm::parse_link(&q) {
            Some(ytm::Link::Playlist(id)) => return self.open_detail(ctx, ytm::Kind::Playlist, id),
            Some(ytm::Link::Artist(id)) => return self.open_detail(ctx, ytm::Kind::Artist, id),
            Some(ytm::Link::Video(id)) => {
                self.start_radio(&id);
                return;
            }
            None => {}
        }
        self.loading = true;
        self.status.clear();
        self.label = format!("Results for “{q}”");
        // Remember the query for the recent-searches chips.
        if !self.cfg.recent_queries.iter().any(|s| s == &q) {
            self.cfg.recent_queries.insert(0, q.clone());
            self.cfg.recent_queries.truncate(8);
            self.cfg.save();
        }
        self.req += 1;
        let id = self.req;
        let filter = self.sfilter;
        self.sres = ytm::SearchOut::default();
        self.tracks.clear();
        self.bg(ctx, move || {
            let r = ytm::search(&q, filter).or_else(|e1| {
                let args = vec![
                    "--flat-playlist".to_string(),
                    "--dump-json".to_string(),
                    "--no-warnings".to_string(),
                    format!("ytsearch30:{q}"),
                ];
                run_ytdlp(args)
                    .map(|t| ytm::SearchOut { songs: t, ..Default::default() })
                    .map_err(|e2| format!("{e1} | yt-dlp: {e2}"))
            });
            match r {
                Ok(o) => Msg::SearchRes(id, o),
                Err(e) => Msg::Error(id, e),
            }
        });
    }

    pub(crate) fn open_detail(&mut self, ctx: &egui::Context, kind: ytm::Kind, id: String) {
        if self.view != View::Detail {
            self.back.push(self.view);
        }
        self.view = View::Detail;
        self.detail = None;
        self.detail_kind = kind;
        self.detail_id = id.clone();
        self.tracks.clear();
        self.status.clear();
        self.loading = true;
        self.label = "Loading…".into();
        self.req += 1;
        let rid = self.req;
        self.bg(ctx, move || {
            let r = match kind {
                ytm::Kind::Artist => ytm::artist(&id),
                ytm::Kind::Album => ytm::album(&id),
                _ => ytm::playlist(&id),
            };
            match r {
                Ok(d) => Msg::Detail(rid, d),
                Err(e) => Msg::DetailErr(rid, e),
            }
        });
    }

    pub(crate) fn open_card(&mut self, ctx: &egui::Context, c: ytm::Card) {
        match c.kind {
            ytm::Kind::Song => {
                if let Some(t) = c.to_track() {
                    self.record_recent(t.clone());
                    let _ = self.cmd.send(Cmd::Play(vec![t], 0));
                }
            }
            k => self.open_detail(ctx, k, c.id),
        }
    }

    pub(crate) fn start_radio(&mut self, id: &str) {
        let id = id.to_string();
        self.toast = Some(("Starting radio…".into(), Instant::now()));
        self.bgn(move || match ytm::radio(&id) {
            Ok(v) => Msg::PlayNow(v),
            Err(e) => Msg::Toast(format!("Radio failed: {e}")),
        });
    }

    pub(crate) fn toggle_like(&mut self, t: &Track) {
        if !self.cfg.signed_in {
            self.toast = Some(("Sign in to like songs".into(), Instant::now()));
            return;
        }
        let like = !self.liked_ids.contains(&t.id);
        if like {
            self.liked_ids.insert(t.id.clone());
        } else {
            self.liked_ids.remove(&t.id);
        }
        let id = t.id.clone();
        let tr = t.clone();
        self.bgn(move || match ytm::rate(&id, like) {
            Ok(()) => {
                liked_cache_toggle(&tr, like);
                Msg::Toast(if like { "Added to Liked songs".into() } else { "Removed from Liked songs".into() })
            }
            Err(e) => Msg::Toast(format!("Couldn’t update like: {e}")),
        });
    }

    pub(crate) fn remove_from_yt(&mut self, i: usize) {
        let View::Remote(r) = self.view else { return };
        let Some(pl) = self.remote.get(r).cloned() else { return };
        let Some(t) = self.tracks.get(i).cloned() else { return };
        self.tracks.remove(i);
        self.remote_cache.insert(pl.id.clone(), self.tracks.clone());
        self.bgn(move || match ytm::playlist_remove(&pl.id, &t.id, &t.set_id) {
            Ok(()) => Msg::Toast("Removed from playlist".into()),
            Err(e) => Msg::Toast(e),
        });
    }

    pub(crate) fn add_to_yt(&mut self, pl: usize, t: Track) {
        let Some(p) = self.remote.get(pl).cloned() else { return };
        self.remote_cache.remove(&p.id);
        self.bgn(move || match ytm::playlist_add(&p.id, &[t.id.clone()]) {
            Ok(()) => Msg::Toast(format!("Added to {}", p.title)),
            Err(e) => Msg::Toast(format!("Couldn’t add: {e}")),
        });
    }

    pub(crate) fn create_yt_playlist(&mut self, name: String, ids: Vec<String>) {
        let tx = self.msg_tx.clone();
        std::thread::spawn(move || match ytm::create_playlist(&name, &ids) {
            Ok(_) => {
                let _ = tx.send(Msg::Toast(format!("Created “{name}” on YouTube Music")));
                let _ = tx.send(Msg::LibraryChanged);
            }
            Err(e) => {
                let _ = tx.send(Msg::Toast(format!("Couldn’t create playlist: {e}")));
            }
        });
    }

    pub(crate) fn export_playlists(&mut self) {
        let path = config_dir().join("playlists-export.json");
        let ok = serde_json::to_string_pretty(&self.cfg.playlists)
            .ok()
            .map_or(false, |s| std::fs::write(&path, s).is_ok());
        let msg = if ok { format!("Exported to {}", path.display()) } else { "Export failed".to_string() };
        self.toast = Some((msg, Instant::now()));
    }

    pub(crate) fn import_playlists(&mut self) {
        let path = config_dir().join("playlists-export.json");
        let msg = match std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Vec<Playlist>>(&s).ok()) {
            Some(list) => {
                let n = list.len();
                for p in list {
                    if let Some(ex) = self.cfg.playlists.iter_mut().find(|x| x.name == p.name) {
                        for t in p.tracks {
                            if !ex.tracks.iter().any(|x| x.id == t.id) {
                                ex.tracks.push(t);
                            }
                        }
                    } else {
                        self.cfg.playlists.push(p);
                    }
                }
                self.cfg.save();
                format!("Imported {n} playlists")
            }
            None => format!("Nothing to import at {}", path.display()),
        };
        self.toast = Some((msg, Instant::now()));
    }

    // ---------------- per-frame housekeeping ----------------

    pub(crate) fn housekeeping(&mut self, ctx: &egui::Context) {
        if let Some((k, id)) = self.open_detail_later.take() {
            self.open_detail(ctx, k, id);
        }
        let cur = self.snap.current.as_ref().map(|t| t.id.clone()).unwrap_or_default();
        // Once enabled, lyrics stay enabled as the queue advances to each new song.
        if self.view == View::Now && self.lyrics_enabled && !cur.is_empty() && cur != self.lyrics_for {
            self.fetch_lyrics(ctx);
        }
        // The background process counts plays, so history / stats are re-read while they are open.
        if matches!(self.view, View::History | View::Stats) && self.store_t.elapsed() > Duration::from_secs(3) {
            store::reload();
            self.store_t = Instant::now();
        }
    }

    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Key;
        let typing = ctx.wants_keyboard_input();
        // Interface zoom: Ctrl + (+/=) larger, Ctrl + - smaller, Ctrl + 0 reset.
        // Works even while a text field has focus, like a browser.
        let zoom = ctx.input(|i| {
            let c = i.modifiers.command && !i.modifiers.alt;
            (
                c && (i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals)),
                c && i.key_pressed(Key::Minus),
                c && i.key_pressed(Key::Num0),
            )
        });
        if zoom.0 || zoom.1 || zoom.2 {
            self.cfg.ui_scale_custom = true;
            let before = self.cfg.ui_scale;
            let new = if zoom.2 {
                100.0
            } else if zoom.0 {
                (before + 5.0).min(125.0)
            } else {
                (before - 5.0).max(80.0)
            };
            if (new - before).abs() > 0.01 {
                self.cfg.ui_scale = new;
                self.cfg.save();
            }
            self.toast = Some((format!("Interface scale: {:.0}%", self.cfg.ui_scale), Instant::now()));
            ctx.request_repaint();
        }
        let k = ctx.input(|i| {
            let plain = !i.modifiers.command && !i.modifiers.alt;
            [
                i.modifiers.command && i.key_pressed(Key::K),
                (i.modifiers.command && i.key_pressed(Key::H)) || i.key_pressed(Key::F1),
                plain && i.key_pressed(Key::Space),
                plain && i.key_pressed(Key::ArrowLeft),
                plain && i.key_pressed(Key::ArrowRight),
                i.modifiers.command && i.key_pressed(Key::ArrowLeft),
                i.modifiers.command && i.key_pressed(Key::ArrowRight),
                plain && i.key_pressed(Key::ArrowUp),
                plain && i.key_pressed(Key::ArrowDown),
                plain && i.key_pressed(Key::Q),
                plain && i.key_pressed(Key::L),
                plain && i.key_pressed(Key::S),
                plain && i.key_pressed(Key::R),
                plain && i.key_pressed(Key::Y),
                plain && i.key_pressed(Key::F),
            ]
        });
        if k[0] {
            self.back.clear();
            self.go(ctx, View::Search);
        }
        if k[1] {
            self.help_open = !self.help_open;
        }
        if typing {
            return;
        }
        if k[2] {
            let _ = self.cmd.send(Cmd::Toggle);
        }
        if k[5] {
            let _ = self.cmd.send(Cmd::Prev);
        } else if k[3] {
            let _ = self.cmd.send(Cmd::SeekBy(-5.0));
        }
        if k[6] {
            let _ = self.cmd.send(Cmd::Next);
        } else if k[4] {
            let _ = self.cmd.send(Cmd::SeekBy(5.0));
        }
        if k[7] || k[8] {
            let d = if k[7] { 5.0 } else { -5.0 };
            self.cfg.volume = (self.cfg.volume + d).clamp(0.0, 100.0);
            let _ = self.cmd.send(Cmd::Volume(self.cfg.volume));
            self.cfg.save();
        }
        if k[9] {
            self.show_queue = !self.show_queue;
        }
        if k[10] {
            if let Some(t) = self.snap.current.clone() {
                if t.local.is_empty() {
                    self.toggle_like(&t);
                }
            }
        }
        if k[11] {
            self.cfg.shuffle = !self.snap.shuffle;
            let _ = self.cmd.send(Cmd::Shuffle(self.cfg.shuffle));
            self.cfg.save();
        }
        if k[12] {
            let r = match self.snap.repeat {
                Repeat::Off => Repeat::All,
                Repeat::All => Repeat::One,
                Repeat::One => Repeat::Off,
            };
            self.cfg.repeat = r;
            let _ = self.cmd.send(Cmd::SetRepeat(r));
            self.cfg.save();
        }
        if k[13] {
            let v = if self.view == View::Now { View::Home } else { View::Now };
            self.go(ctx, v);
        }
        if k[14] {
            self.fx_open = !self.fx_open;
        }
    }

    // ---------------- overlays ----------------

    pub(crate) fn toast_draw(&mut self, ctx: &egui::Context) {
        let expired = self.toast.as_ref().map_or(false, |(_, t)| t.elapsed() > Duration::from_millis(3500));
        if expired {
            self.toast = None;
        }
        if let Some((msg, t0)) = &self.toast {
            // Material snackbar: slides up and fades in, then fades out.
            let age = t0.elapsed().as_secs_f32();
            let appear = ease_out((age / 0.22).clamp(0.0, 1.0));
            let leave = ease_out(((3.5 - age) / 0.25).clamp(0.0, 1.0));
            let a = appear.min(leave);
            let dy = (1.0 - appear) * 18.0 + (1.0 - leave) * 10.0;
            egui::Area::new(egui::Id::new("toast"))
                .anchor(Align2::CENTER_BOTTOM, [0.0, -126.0 + dy])
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(46, 44, 52, (242.0 * a) as u8))
                        .rounding(14.0)
                        .inner_margin(Margin::symmetric(16.0, 11.0))
                        .show(ui, |ui| {
                            ui.label(icon_text(ic::INFO, msg, 13.5, Color32::from_white_alpha((255.0 * a) as u8)));
                        });
                });
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    pub(crate) fn help_window(&mut self, ctx: &egui::Context) {
        let th = self.theme;
        let mut open = self.help_open;
        egui::Window::new("Keyboard shortcuts").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.set_min_width(430.0);
            ui.label(RichText::new("Keyboard shortcuts").font(bold_id(20.0)).color(th.text));
            ui.add_space(8.0);
            for (k, d) in [
                ("Space", "Play / pause"),
                ("← / →", "Seek 5 seconds"),
                ("Ctrl + ← / →", "Previous / next song"),
                ("↑ / ↓", "Volume"),
                ("Ctrl + K", "Search"),
                ("Q", "Queue panel"),
                ("Y", "Lyrics (Now playing)"),
                ("F", "Sound: tempo, pitch, equaliser, sleep timer"),
                ("L", "Like / unlike the current song"),
                ("S", "Shuffle"),
                ("R", "Repeat: off / all / one"),
                ("Ctrl + + / − / 0", "Zoom the interface in / out / reset"),
                ("Ctrl + H  or  F1", "This help"),
                ("Right-click a song", "Play next, queue, like, radio, artist, album"),
            ] {
                ui.horizontal(|ui| {
                    egui::Frame::none()
                        .fill(th.card)
                        .rounding(10.0)
                        .inner_margin(Margin::symmetric(10.0, 5.0))
                        .show(ui, |ui| {
                            ui.add_sized([150.0, 18.0], egui::Label::new(RichText::new(k).font(bold_id(12.5)).color(th.accent)));
                        });
                    ui.label(RichText::new(d).size(13.5).color(th.text));
                });
                ui.add_space(2.0);
            }
        });
        self.help_open = open;
    }

    pub(crate) fn fx_window(&mut self, ctx: &egui::Context) {
        if !self.fx_open {
            return;
        }
        let th = self.theme;
        let mut open = true;
        let mut fx = self.cfg.fx.clone();
        let mut sleep: Option<Option<u64>> = None;
        let mut sleep_eot: Option<bool> = None;
        egui::Window::new("Sound").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.set_min_width(440.0);
            ui.label(icon_text(ic::TUNE, "Sound", 20.0, th.text));
            ui.add_space(6.0);
            egui::Frame::none().fill(th.card).rounding(20.0).inner_margin(Margin::same(16.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Tempo").color(th.dim2));
                    ui.add(egui::Slider::new(&mut fx.speed, 0.5..=2.0).step_by(0.05).suffix("×"));
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Pitch").color(th.dim2));
                    ui.add(egui::Slider::new(&mut fx.pitch, -12.0..=12.0).step_by(0.5).suffix(" st"));
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Reverb").color(th.dim2));
                    for (i, n) in REVERBS.iter().enumerate() {
                        if chip(ui, th, "", n, fx.reverb == i as u8).clicked() {
                            fx.reverb = i as u8;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("8D audio (sound circles around your head - use headphones)").size(13.0).color(th.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if m3_switch(ui, th, &mut fx.eight_d).changed() {}
                    });
                });
                if fx.eight_d {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("8D speed").color(th.dim2));
                        ui.add(egui::Slider::new(&mut fx.eight_d_hz, 0.05..=0.5).step_by(0.01).suffix(" Hz"));
                    });
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Loudness normalisation (same volume for every song)").size(13.0).color(th.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if m3_switch(ui, th, &mut fx.normalize).changed() {}
                    });
                });
            });
            ui.add_space(10.0);
            egui::Frame::none().fill(th.card).rounding(20.0).inner_margin(Margin::same(16.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(icon_text(ic::EQ, "Equaliser", 14.0, th.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if m3_switch(ui, th, &mut fx.eq_on).changed() {}
                    });
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (name, v) in [
                        ("Flat", [0.0f32; 10]),
                        ("Bass boost", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
                        ("Vocal", [-2.0, -2.0, -1.0, 1.0, 3.0, 4.0, 3.0, 1.0, 0.0, -1.0]),
                        ("Treble", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0]),
                        ("Rock", [5.0, 4.0, 2.0, -1.0, -2.0, -1.0, 2.0, 4.0, 5.0, 5.0]),
                    ] {
                        if chip(ui, th, "", name, fx.eq_on && fx.eq == v).clicked() {
                            fx.eq = v;
                            fx.eq_on = name != "Flat";
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let labels = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
                    for i in 0..10 {
                        ui.vertical(|ui| {
                            ui.add(egui::Slider::new(&mut fx.eq[i], -12.0..=12.0).vertical().show_value(false));
                            ui.label(RichText::new(labels[i]).size(11.0).color(th.dim));
                        });
                    }
                });
                ui.horizontal(|ui| {
                    if chip(ui, th, ic::SPEED, "Slowed + reverb", false).clicked() {
                        fx.speed = 0.85;
                        fx.reverb = 2;
                    }
                    if chip(ui, th, ic::REFRESH, "Reset all", false).clicked() {
                        fx = Fx::default();
                    }
                });
            });
            ui.add_space(10.0);
            egui::Frame::none().fill(th.card).rounding(20.0).inner_margin(Margin::same(16.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(icon_text(ic::BEDTIME, "Sleep timer", 14.0, th.text));
                if let Some(left) = self.snap.sleep_left {
                    ui.label(RichText::new(format!("Pausing in {} min {:02} s", left / 60, left % 60)).size(12.5).color(th.accent));
                } else if self.snap.sleep_eot {
                    ui.label(RichText::new("Stopping at the end of this song").size(12.5).color(th.accent));
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for m in [15u64, 30, 45, 60, 90] {
                        if chip(ui, th, "", &format!("{m} min"), self.snap.sleep_left.is_some_and(|l| l <= m * 60)).clicked() {
                            sleep = Some(Some(m));
                        }
                    }
                    if chip(ui, th, ic::QUEUE, "End of song", self.snap.sleep_eot).clicked() {
                        sleep_eot = Some(true);
                    }
                    if chip(ui, th, ic::CLOSE, "Off", false).clicked() {
                        sleep = Some(None);
                        sleep_eot = Some(false);
                    }
                });
            });
        });
        if fx != self.cfg.fx {
            self.cfg.fx = fx.clone();
            let _ = self.cmd.send(Cmd::SetFx(fx));
            self.cfg.save();
        }
        if let Some(s) = sleep {
            let _ = self.cmd.send(Cmd::Sleep(s));
        }
        if let Some(b) = sleep_eot {
            let _ = self.cmd.send(Cmd::SleepEndOfTrack(b));
        }
        self.fx_open = open;
    }

    pub(crate) fn queue_panel(&mut self, ctx: &egui::Context) {
        if !self.show_queue {
            return;
        }
        let th = self.theme;
        let mut jump: Option<usize> = None;
        let mut remove: Option<usize> = None;
        let mut mv: Option<(usize, usize)> = None;
        let mut clear = false;
        let mut save = false;
        let mut close = false;
        let q = self.snap.queue.clone();
        let idx = self.snap.idx;
        egui::SidePanel::right("queue")
            .exact_width(344.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(th.panel).inner_margin(Margin::same(16.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(icon_text(ic::QUEUE, "Queue", 21.0, th.text));
                    ui.label(RichText::new(format!("{} songs", q.len())).size(12.0).color(th.dim));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glyph_btn(ui, th, ic::CLOSE, 36.0, false).clicked() {
                            close = true;
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if chip(ui, th, ic::DELETE, "Clear upcoming", false).clicked() {
                        clear = true;
                    }
                    if chip(ui, th, ic::SAVE, "Save as playlist", false).clicked() {
                        save = true;
                    }
                });
                ui.add_space(10.0);
                if q.is_empty() {
                    ui.label(RichText::new("Nothing queued. Right-click a song → Add to queue.").color(th.dim));
                    return;
                }
                egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 60.0, q.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for i in range {
                        let t = &q[i];
                        let now = i == idx;
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::click());
                        let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
                        let p = ui.painter().clone();
                        let shape = rect.shrink2(Vec2::new(0.0, 1.0));
                        if now {
                            p.rect_filled(shape, 16.0, th.accent.gamma_multiply(0.14));
                        } else if k > 0.01 {
                            p.rect_filled(shape, 16.0, th.card.gamma_multiply(k));
                        }
                        let img = Rect::from_min_size(shape.min + Vec2::new(8.0, 8.0), Vec2::splat(42.0));
                        thumb(ui, t.thumb_src(), img, 12.0);
                        let p = ui.painter().clone();
                        let clip = Rect::from_min_max(Pos2::new(img.right() + 10.0, rect.top()), Pos2::new(rect.right() - 108.0, rect.bottom()));
                        let pc = p.with_clip_rect(clip);
                        let title = shown_title(&self.cfg, t);
                        pc.text(
                            Pos2::new(img.right() + 10.0, rect.center().y - 9.0),
                            Align2::LEFT_CENTER,
                            &title,
                            FontId::proportional(13.5),
                            if now { th.accent } else { th.text },
                        );
                        pc.text(Pos2::new(img.right() + 10.0, rect.center().y + 10.0), Align2::LEFT_CENTER, &t.artist, FontId::proportional(12.0), th.dim);
                        let mut hit = false;
                        for (k2, (glyph, dx)) in [(ic::UP, 74.0f32), (ic::DOWN, 44.0), (ic::CLOSE, 14.0)].iter().enumerate() {
                            let c = Pos2::new(rect.right() - dx, rect.center().y);
                            let br = Rect::from_center_size(c, Vec2::splat(28.0));
                            let r = ui.interact(br, ui.make_persistent_id(("qb", i, k2)), Sense::click());
                            let hk = anim_bool(ui, r.id.with("h"), r.hovered());
                            let pp = ui.painter().clone();
                            if hk > 0.01 {
                                pp.circle_filled(c, 14.0, th.text.gamma_multiply(0.08 * hk));
                            }
                            pp.text(c, Align2::CENTER_CENTER, *glyph, icon_font(18.0), lerp_col(th.dim, th.text, hk));
                            if r.clicked() {
                                hit = true;
                                match k2 {
                                    0 if i > 0 => mv = Some((i, i - 1)),
                                    1 if i + 1 < q.len() => mv = Some((i, i + 1)),
                                    2 => remove = Some(i),
                                    _ => {}
                                }
                            }
                        }
                        if resp.clicked() && !hit {
                            jump = Some(i);
                        }
                        ripple(ui, &resp, shape, 16.0, th.accent);
                    }
                });
            });
        if close {
            self.show_queue = false;
        }
        if let Some(i) = jump {
            let _ = self.cmd.send(Cmd::Jump(i));
        }
        if let Some(i) = remove {
            let _ = self.cmd.send(Cmd::RemoveAt(i));
        }
        if let Some((a, b)) = mv {
            let _ = self.cmd.send(Cmd::MoveItem(a, b));
        }
        if clear {
            let _ = self.cmd.send(Cmd::ClearUpcoming);
        }
        if save && !q.is_empty() {
            let n = self.cfg.playlists.len() + 1;
            self.cfg.playlists.push(Playlist { name: format!("Queue {n}"), tracks: q.to_vec() });
            self.cfg.save();
            self.toast = Some((format!("Saved as playlist “Queue {n}”"), Instant::now()));
        }
    }

    // ---------------- pages ----------------

    pub(crate) fn page_search(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        let mut go = false;
        let mut pick: Option<String> = None;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 156.0).min(900.0);
            // Material 3 search bar: pill, surface container, leading search icon.
            let resp = egui::Frame::none()
                .fill(th.card)
                .rounding(28.0)
                .stroke(Stroke::new(1.0_f32, outline(th)))
                .inner_margin(Margin::symmetric(18.0, 7.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::hover());
                        ui.painter().text(ir.center(), Align2::CENTER_CENTER, ic::SEARCH, icon_font(22.0), th.dim);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.query)
                                .hint_text("Search songs, albums, artists — or paste a YouTube link…")
                                .font(FontId::proportional(16.5))
                                .frame(false)
                                .desired_width(w - 40.0)
                                .min_size(Vec2::new(w - 40.0, 38.0)),
                        )
                    })
                    .inner
                })
                .inner;
            if self.focus_once {
                resp.request_focus();
                self.focus_once = false;
            }
            if resp.changed() {
                self.sug_dirty = true;
                self.sug_t = Instant::now();
                self.show_sug = true;
                self.sug_sel = None;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                go = true;
            }
            // Keyboard navigation for suggestions.
            if self.show_sug && !self.suggestions.is_empty() {
                if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                    let n = self.suggestions.len();
                    self.sug_sel = Some(match self.sug_sel { Some(i) => (i + 1).min(n.saturating_sub(1)), None => 0 });
                }
                if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                    self.sug_sel = Some(match self.sug_sel { Some(i) if i > 0 => i - 1, _ => 0 });
                }
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) && self.sug_sel.is_some() {
                    if let Some(i) = self.sug_sel {
                        if i < self.suggestions.len() {
                            pick = Some(self.suggestions[i].clone());
                        }
                    }
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.show_sug = false;
                    self.suggestions.clear();
                    self.sug_sel = None;
                }
            }
            if ui.add_sized([136.0, 52.0], m3_filled(th, ic::SEARCH, "Search")).clicked() {
                go = true;
            }
        });
        // suggestions as you type (debounced)
        if self.sug_dirty && self.sug_t.elapsed() > Duration::from_millis(220) {
            self.sug_dirty = false;
            let q = self.query.trim().to_string();
            if q.chars().count() >= 2 {
                self.sug_req += 1;
                let id = self.sug_req;
                self.sug_loading = true;
                self.sug_sel = None;
                self.bg(ctx, move || match ytm::suggestions(&q) {
                    Ok(v) => Msg::Suggest(id, v),
                    Err(_) => Msg::Suggest(id, vec![]),
                });
            } else {
                self.suggestions.clear();
                self.sug_loading = false;
                self.sug_sel = None;
            }
        } else if self.sug_dirty {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if self.show_sug && (self.sug_loading || !self.suggestions.is_empty()) {
            ui.add_space(4.0);
            egui::Frame::none()
                .fill(th.card2)
                .rounding(16.0)
                .stroke(Stroke::new(1.0_f32, outline(th)))
                .shadow(egui::epaint::Shadow {
                    offset: Vec2::new(0.0, 6.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(80),
                })
                .inner_margin(Margin::symmetric(6.0, 6.0))
                .show(ui, |ui| {
                    let dw = (ui.available_width() - 156.0).min(900.0).max(240.0);
                    ui.set_width(dw);
                    if self.sug_loading && self.suggestions.is_empty() {
                        ui.horizontal(|ui| {
                            spin(ui, th);
                            ui.label(RichText::new("Searching…").size(13.0).color(th.dim));
                        });
                        return;
                    }
                    for (i, s) in self.suggestions.iter().enumerate() {
                        let highlighted = self.sug_sel == Some(i);
                        let bg = if highlighted { th.card } else { Color32::TRANSPARENT };
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
                        if highlighted || resp.hovered() {
                            ui.painter().rect_filled(rect, 10.0, bg);
                        }
                        let p = ui.painter().clone();
                        p.text(rect.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, ic::SEARCH, icon_font(14.0), th.dim);
                        p.text(rect.left_center() + Vec2::new(30.0, 0.0), Align2::LEFT_CENTER, s, FontId::proportional(13.5), th.text);
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            pick = Some(s.clone());
                        }
                    }
                    if self.suggestions.is_empty() && !self.sug_loading {
                        ui.label(RichText::new("No suggestions").size(13.0).color(th.dim));
                    }
                });
        } else if self.show_sug && self.query.trim().is_empty() && !self.cfg.recent_queries.is_empty() {
            // No typing yet: offer recent searches instead of an empty box.
            ui.add_space(4.0);
            ui.label(RichText::new("RECENT SEARCHES").font(bold_id(9.5)).color(th.dim));
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                for s in self.cfg.recent_queries.iter().take(8) {
                    if self.pill(ui, s, false).clicked() {
                        pick = Some(s.clone());
                    }
                }
            });
        }
        if let Some(s) = pick {
            self.query = s;
            go = true;
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, n) in ["All", "Songs", "Albums", "Artists", "Videos"].iter().enumerate() {
                if chip(ui, th, "", n, self.sfilter == i).clicked() && self.sfilter != i {
                    self.sfilter = i;
                    if !self.query.trim().is_empty() {
                        go = true;
                    }
                }
            }
        });
        if go {
            self.run_search(ctx);
        }
        ui.add_space(10.0);
        self.header(ui);
        if self.sres.is_empty() {
            if !self.loading && self.status.is_empty() {
                self.empty(ui, "Search for a song to get started", "No ads. Just music.");
                ui.add_space(24.0);
                let mut genre: Option<&str> = None;
                ui.vertical_centered(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        for s in ["Arijit Singh", "Anirudh Ravichander", "A. R. Rahman", "Lo-fi beats", "Taylor Swift", "The Weeknd", "Ilaiyaraaja", "Coke Studio"] {
                            if chip(ui, th, ic::SEARCH, s, false).clicked() {
                                genre = Some(s);
                            }
                        }
                    });
                });
                if let Some(s) = genre {
                    self.query = s.to_string();
                    self.run_search(ctx);
                }
            }
            return;
        }
        let cur = self.snap.current.as_ref().map(|c| c.id.clone());
        let mut act: Option<Act> = None;
        let mut open: Option<ytm::Card> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if !self.sres.songs.is_empty() {
                let n = if self.sfilter == 0 { 6 } else { self.sres.songs.len() };
                ui.label(RichText::new("Songs").font(bold_id(18.0)).color(th.text));
                ui.add_space(4.0);
                for (i, t) in self.sres.songs.iter().take(n).enumerate() {
                    track_row(ui, th, t, i, "sr", self.cfg.clean_titles, cur.as_deref(), false, &self.liked_ids, &mut act);
                }
            }
            for (title, list) in [("Albums", &self.sres.albums), ("Artists", &self.sres.artists), ("Playlists", &self.sres.playlists)] {
                if list.is_empty() {
                    continue;
                }
                section(ui, th, title, "");
                grid(ui, list.len().min(12), 160.0, |ui, i, w| {
                    if media_card(ui, th, &list[i], w).clicked() {
                        open = Some(list[i].clone());
                    }
                });
            }
            ui.add_space(20.0);
        });
        self.handle_act(act, None);
        if let Some(c) = open {
            self.open_card(ctx, c);
        }
    }

    pub(crate) fn page_detail(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        let mut back = false;
        let mut play: Option<bool> = None;
        let mut save = false;
        let mut subscribe = false;
        let mut radio = false;
        let mut open: Option<ytm::Card> = None;
        let mut act: Option<Act> = None;
        if !self.back.is_empty() && back_button(ui, th).clicked() {
            back = true;
        }
        ui.add_space(8.0);
        match &self.detail {
            None => {
                if self.loading {
                    ui.horizontal(|ui| {
                        spin(ui, th);
                        ui.label(RichText::new("Loading…").color(th.dim));
                    });
                }
                if !self.status.is_empty() {
                    ui.label(RichText::new(&self.status).color(th.accent));
                }
            }
            Some(d) => {
                let artist_page = self.detail_kind == ytm::Kind::Artist;
                // Material You hero card: large rounded cover, kind label, big title, actions.
                egui::Frame::none().fill(th.card).rounding(28.0).inner_margin(Margin::same(20.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let side = 168.0_f32;
                        let (r, rr) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
                        let k = anim_bool(ui, rr.id.with("h"), rr.hovered());
                        if k > 0.01 {
                            soft_shadow(ui.painter(), r.shrink(8.0), 24.0, (70.0 * k) as u8, 4.0, 16.0);
                        }
                        if d.thumb.is_empty() {
                            ui.painter().rect_filled(r, if artist_page { side / 2.0 } else { 24.0 }, th.card2);
                            ui.painter().text(r.center(), Align2::CENTER_CENTER, ic::ALBUM, icon_font(52.0), th.dim);
                        } else {
                            let rad = if artist_page { side / 2.0 } else { 24.0 };
                            cover_image(ui, &d.thumb, r, rad);
                        }
                        ui.add_space(18.0);
                        ui.vertical(|ui| {
                            ui.add_space(8.0);
                            let kind_label = match self.detail_kind {
                                ytm::Kind::Song => "SONG",
                                ytm::Kind::Album => "ALBUM",
                                ytm::Kind::Artist => "ARTIST",
                                ytm::Kind::Playlist => "PLAYLIST",
                            };
                            ui.label(RichText::new(kind_label).font(bold_id(11.0)).color(th.accent));
                            ui.add_space(2.0);
                            ui.add(egui::Label::new(RichText::new(&d.title).font(bold_id(34.0)).color(th.text)));
                            let sub = if !d.artist.is_empty() { format!("{} · {}", d.artist, d.sub) } else { d.sub.clone() };
                            ui.add(egui::Label::new(RichText::new(sub).size(15.0).color(th.dim)));
                            ui.add_space(14.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if !d.tracks.is_empty() {
                                    if ui.add_sized([118.0, 42.0], m3_filled(th, ic::PLAY, "Play")).clicked() {
                                        play = Some(false);
                                    }
                                    if ui.add_sized([126.0, 42.0], m3_tonal(th, ic::SHUFFLE, "Shuffle")).clicked() {
                                        play = Some(true);
                                    }
                                }
                                if artist_page {
                                    if self.cfg.signed_in && ui.add(m3_outlined(th, ic::STAR, "Subscribe")).clicked() {
                                        subscribe = true;
                                    }
                                    if d.tracks.first().is_some() && ui.add(m3_outlined(th, ic::RADIO, "Radio")).clicked() {
                                        radio = true;
                                    }
                                } else if self.cfg.signed_in && !d.playlist_id.is_empty() && ui.add(m3_outlined(th, ic::LIBRARY_ADD, "Save to library")).clicked() {
                                    save = true;
                                }
                            });
                            ui.add_space(8.0);
                        });
                    });
                });
                ui.add_space(14.0);
                let cur = self.snap.current.as_ref().map(|c| c.id.clone());
                if artist_page {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        if !d.tracks.is_empty() {
                            ui.label(RichText::new("Top songs").font(bold_id(18.0)).color(th.text));
                            for (i, t) in d.tracks.iter().take(10).enumerate() {
                                track_row(ui, th, t, i, "ar", self.cfg.clean_titles, cur.as_deref(), false, &self.liked_ids, &mut act);
                            }
                        }
                        for (si, shelf) in d.shelves.iter().enumerate() {
                            section(ui, th, &shelf.title, "");
                            ui.push_id(("ashelf", si), |ui| {
                                egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        for c in shelf.cards.iter().take(16) {
                                            if media_card(ui, th, c, 150.0).clicked() {
                                                open = Some(c.clone());
                                            }
                                        }
                                    });
                                });
                            });
                        }
                        ui.add_space(24.0);
                    });
                } else {
                    act = draw_tracks(ui, th, &d.tracks, cur.as_deref(), self.yt_removable(), &self.liked_ids, self.cfg.clean_titles);
                }
            }
        }
        if back {
            if let Some(v) = self.back.pop() {
                self.detail = None;
                self.go(ctx, v);
            }
        }
        if let Some(shuffle) = play {
            let tr = self.detail.as_ref().map(|d| d.tracks.clone()).unwrap_or_default();
            // The playlist / album id feeds the queue's playlist radio (dynamic shuffle
            // suggestions and autoplay continuation), the same as Limusic's source id.
            let source = self.detail.as_ref().map(|d| d.playlist_id.clone()).filter(|s| !s.is_empty());
            if !tr.is_empty() {
                if shuffle != self.snap.shuffle {
                    self.cfg.shuffle = shuffle;
                    self.cfg.save();
                    let _ = self.cmd.send(Cmd::Shuffle(shuffle));
                }
                let i = if shuffle { (store::now() as usize) % tr.len() } else { 0 };
                self.record_recent(tr[i].clone());
                match source {
                    Some(src) => {
                        let _ = self.cmd.send(Cmd::PlayPlaylist(tr, i, src));
                    }
                    None => {
                        let _ = self.cmd.send(Cmd::Play(tr, i));
                    }
                }
            }
        }
        if save {
            if let Some(pid) = self.detail.as_ref().map(|d| d.playlist_id.clone()) {
                self.bgn(move || match ytm::save_playlist(&pid, true) {
                    Ok(()) => Msg::Toast("Saved to your library".into()),
                    Err(e) => Msg::Toast(format!("Couldn’t save: {e}")),
                });
                self.fetch_cards(ctx, 0);
            }
        }
        if subscribe {
            let id = self.detail_id.clone();
            self.bgn(move || match ytm::subscribe(&id, true) {
                Ok(()) => Msg::Toast("Subscribed".into()),
                Err(e) => Msg::Toast(format!("Couldn’t subscribe: {e}")),
            });
        }
        if radio {
            if let Some(t) = self.detail.as_ref().and_then(|d| d.tracks.first().cloned()) {
                self.start_radio(&t.id);
            }
        }
        self.handle_act(act, None);
        if let Some(c) = open {
            self.open_card(ctx, c);
        }
    }

    pub(crate) fn page_cards(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, k: u8) {
        let th = self.theme;
        // Title row with Albums | Artists segmented tabs (one slim sidebar item).
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.label).font(bold_id(24.0)).color(th.text));
            if self.loading {
                ui.add_space(8.0);
                spin(ui, th);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.pill(ui, "Artists", k == 1).clicked() && k != 1 {
                    self.go(ctx, View::Artists);
                }
                if self.pill(ui, "Albums", k == 0).clicked() && k != 0 {
                    self.go(ctx, View::Albums);
                }
            });
        });
        let msg = if !self.status.is_empty() { self.status.clone() } else { self.snap.error.clone() };
        if !msg.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(msg).color(th.accent));
        }
        ui.add_space(10.0);
        if !self.cfg.signed_in {
            self.empty(ui, "Sign in to see your library", "Your saved albums and artists show up here.");
            return;
        }
        let list: Vec<ytm::Card> = if k == 0 { self.lib_albums.clone() } else { self.lib_artists.clone() };
        if list.is_empty() {
            if self.lib_loading {
                ui.horizontal(|ui| {
                    spin(ui, th);
                    ui.label(RichText::new("Loading…").color(th.dim));
                });
            } else if !self.lib_err.is_empty() {
                ui.label(RichText::new(&self.lib_err).color(th.accent));
                if ui.button("Retry").clicked() {
                    self.fetch_cards(ctx, k);
                }
            } else {
                self.empty(ui, "Nothing saved yet", "Save albums and subscribe to artists to see them here.");
            }
            return;
        }
        let mut open: Option<ytm::Card> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            grid(ui, list.len(), 160.0, |ui, i, w| {
                if media_card(ui, th, &list[i], w).clicked() {
                    open = Some(list[i].clone());
                }
            });
        });
        if let Some(c) = open {
            self.open_card(ctx, c);
        }
    }

    pub(crate) fn page_history(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        self.header(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if self.cfg.signed_in {
                if chip(ui, th, ic::PLAYLIST_PLAY, "YouTube Music", !self.hist_local).clicked() && self.hist_local {
                    self.hist_local = false;
                }
                if chip(ui, th, ic::LIBRARY, "On this device", self.hist_local).clicked() && !self.hist_local {
                    self.hist_local = true;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(m3_tonal(th, ic::BAR_CHART, "Listening stats").min_size(Vec2::new(0.0, 36.0))).clicked() {
                    self.go(ctx, View::Stats);
                }
            });
        });
        ui.add_space(6.0);
        let groups: Vec<(String, Vec<Track>)> = if self.hist_local || !self.cfg.signed_in {
            let today = (store::now() as i64 + tz_offset()).div_euclid(86_400);
            let mut out: Vec<(String, Vec<Track>)> = vec![];
            for h in store::history(400) {
                let d = today - (h.ts as i64 + tz_offset()).div_euclid(86_400);
                let label = match d {
                    0 => "Today".to_string(),
                    1 => "Yesterday".to_string(),
                    n => format!("{n} days ago"),
                };
                match out.last_mut() {
                    Some((l, v)) if *l == label => v.push(h.track),
                    _ => out.push((label, vec![h.track])),
                }
            }
            out
        } else {
            if self.hist_loading {
                ui.horizontal(|ui| {
                    spin(ui, th);
                    ui.label(RichText::new("Loading…").color(th.dim));
                });
            }
            if !self.hist_err.is_empty() {
                ui.label(RichText::new(&self.hist_err).color(th.accent));
            }
            self.history.clone()
        };
        if groups.is_empty() {
            if !self.hist_loading {
                self.empty(ui, "No history yet", "Songs you listen to show up here.");
            }
            return;
        }
        let cur = self.snap.current.as_ref().map(|c| c.id.clone());
        let mut picked: Option<(Vec<Track>, Act)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (gi, (label, tracks)) in groups.iter().enumerate() {
                ui.add_space(10.0);
                ui.label(RichText::new(label).font(bold_id(18.0)).color(th.text));
                for (i, t) in tracks.iter().enumerate() {
                    let mut a: Option<Act> = None;
                    track_row(ui, th, t, i, &format!("h{gi}"), self.cfg.clean_titles, cur.as_deref(), false, &self.liked_ids, &mut a);
                    if let Some(a) = a {
                        picked = Some((tracks.clone(), a));
                    }
                }
            }
            ui.add_space(20.0);
        });
        if let Some((list, a)) = picked {
            self.tracks = list;
            self.handle_act(Some(a), None);
        }
    }

    pub(crate) fn page_stats(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        let th = self.theme;
        // Title + tabs are drawn by page_system_tabs.
        let (plays, secs, songs) = store::totals();
        if plays == 0 && secs < 1.0 {
            self.empty(ui, "No stats yet", "Rustym counts what you play on this device — nothing leaves your computer.");
            return;
        }
        let top = store::top_tracks(25);
        let artists = store::top_artists(12);
        let cur = self.snap.current.as_ref().map(|c| c.id.clone());
        let mut picked: Option<(Vec<Track>, Act)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (glyph, big, small) in [
                    (ic::PLAY, plays.to_string(), "plays"),
                    (ic::TIMER, fmt_hms(secs), "listened"),
                    (ic::NOTE, songs.to_string(), "different songs"),
                ] {
                    egui::Frame::none().fill(th.card).rounding(24.0).inner_margin(Margin::symmetric(24.0, 16.0)).show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(big).font(bold_id(30.0)).color(th.accent));
                            ui.label(icon_text(glyph, &small, 12.5, th.dim));
                        });
                    });
                }
            });
            section(ui, th, "Top artists", "");
            for (i, (name, p, s)) in artists.iter().enumerate() {
                egui::Frame::none().fill(th.card).rounding(16.0).inner_margin(Margin::symmetric(12.0, 8.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 14.0, th.accent.gamma_multiply(0.16));
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, format!("{}", i + 1), FontId::proportional(12.5), th.accent);
                        ui.label(RichText::new(name).size(15.0).color(th.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{p} plays · {}", fmt_hms(*s))).size(12.0).color(th.dim));
                        });
                    });
                });
                ui.add_space(4.0);
            }
            section(ui, th, "Top songs", "");
            let list: Vec<Track> = top.iter().map(|s| s.track.clone()).collect();
            for (i, t) in list.iter().enumerate() {
                let mut a: Option<Act> = None;
                track_row(ui, th, t, i, "st", self.cfg.clean_titles, cur.as_deref(), false, &self.liked_ids, &mut a);
                if let Some(a) = a {
                    picked = Some((list.clone(), a));
                }
            }
            ui.add_space(20.0);
        });
        if let Some((list, a)) = picked {
            self.tracks = list;
            self.handle_act(Some(a), None);
        }
    }

    pub(crate) fn page_local(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        self.header(ui);
        let mut rescan = false;
        let mut remove: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            for (i, d) in self.cfg.local_dirs.iter().enumerate() {
                egui::Frame::none().fill(th.card).rounding(16.0).inner_margin(Margin::symmetric(10.0, 4.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(icon_text(ic::FOLDER, d, 12.5, th.dim2));
                        if glyph_btn(ui, th, ic::CLOSE, 26.0, false).clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            egui::Frame::none()
                .fill(th.card)
                .rounding(20.0)
                .inner_margin(Margin::symmetric(14.0, 6.0))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.local_input)
                            .hint_text("Add a music folder, e.g. ~/Music/Albums")
                            .frame(false)
                            .desired_width(320.0),
                    );
                });
            if ui.add(m3_tonal(th, ic::ADD, "Add folder").min_size(Vec2::new(0.0, 40.0))).clicked() && !self.local_input.trim().is_empty() {
                self.cfg.local_dirs.push(self.local_input.trim().to_string());
                self.local_input.clear();
                self.cfg.save();
                rescan = true;
            }
            if ui.add(m3_tonal(th, ic::REFRESH, "Rescan").min_size(Vec2::new(0.0, 40.0))).clicked() {
                rescan = true;
            }
            if !self.local_tracks.is_empty() && ui.add(m3_filled(th, ic::PLAY, "Play all")).clicked() {
                let _ = self.cmd.send(Cmd::Play(self.local_tracks.clone(), 0));
            }
        });
        if let Some(i) = remove {
            self.cfg.local_dirs.remove(i);
            self.cfg.save();
            rescan = true;
        }
        if rescan {
            self.scan_local(ctx);
        }
        ui.add_space(8.0);
        if self.local_tracks.is_empty() {
            if !self.loading {
                self.empty(ui, "No music files found", "Add a folder with mp3 / flac / ogg / opus / m4a files.");
            }
            return;
        }
        self.tracks = self.local_tracks.clone();
        let cur = self.snap.current.as_ref().map(|c| c.id.clone());
        let act = draw_tracks(ui, th, &self.local_tracks, cur.as_deref(), false, &self.liked_ids, self.cfg.clean_titles);
        self.handle_act(act, None);
    }

    pub(crate) fn page_now(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        let th = self.theme;
        let Some(t) = self.snap.current.clone() else {
            self.empty(ui, "Nothing playing yet", "Choose a track from Search, Home or your library. Your player will appear here automatically.");
            return;
        };

        ui.add_space(8.0);

        let available = ui.available_width().max(320.0);
        let available_height = ui.available_height();
        let page_h = available_height; // whole page height, before any scroll
        let lyrics_shown = self.lyrics_enabled;
        let wide = available >= 980.0;
        // What goes into the right pane on wide windows:
        //  * the vinyl player by default (also when no lyrics were found),
        //  * the lyrics panel when lyrics are enabled and found (or being found),
        //  * the vinyl again whenever the user presses the vinyl ring button.
        let lyrics_ready = self.lyrics.as_ref().map_or(false, |l| !l.synced.is_empty() || !l.plain.trim().is_empty());
        // Keep the lyrics card visible (showing "not found") when a search for
        // this track finished without any lyrics, instead of silently hiding it.
        let lyrics_not_found = !self.lyrics_loading
            && self.lyrics.is_none()
            && !self.lyrics_err.is_empty()
            && self.lyrics_for == t.id;
        let show_lyrics_pane = wide && lyrics_shown && (lyrics_ready || self.lyrics_loading || lyrics_not_found);
        let show_vinyl_pane = wide && (!show_lyrics_pane || self.vinyl_open);

        // When the visualiser is hidden, use the full vertical space left by the
        // top bar and bottom player (small breathing margin only).
        let expanded_height = !self.cfg.show_visualiser;
        let wide_pane = show_lyrics_pane || show_vinyl_pane;
        let (art_side, info_width, _pane_width) =
            hero_widths(available, available_height, expanded_height, wide_pane);
        let inner_width = (available - 40.0).max(240.0);
        let card_content_height = if expanded_height { (available_height - 26.0).max(300.0) } else { 0.0 };
        let card_min_height = if expanded_height { card_content_height } else { 0.0 };
        let column_height = if expanded_height { (card_content_height - 40.0).max(art_side) } else { art_side.max(332.0) };
        let playing = self.snap.playing && !self.snap.paused;
        let liked = self.liked_ids.contains(&t.id);

        // The card and the visualiser live inside a scroll area, so a very long
        // song title can never clip anything: when the card grows taller than
        // the page, the visualiser (still sized to the space actually left)
        // becomes reachable by scrolling instead of being cut in half at the
        // panel edge. The visualiser's height is computed from the card's
        // MEASURED height, not from ui.available_height() (which stops being
        // reliable inside a scroll area).
        egui::ScrollArea::vertical()
            .id_salt("now-playing-page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
        let card = egui::Frame::none()
            .fill(th.card)
            .rounding(32.0)
            .inner_margin(Margin::same(24.0))
            .show(ui, |ui| {
                if card_min_height > 0.0 {
                    ui.set_min_height(card_min_height - 40.0);
                }
                ui.set_width(inner_width);
                // Stable origin for absolute positioning of the vinyl player.
                let card_origin = ui.min_rect().min;

                // ---------- info column (shared by every layout) ----------
                let info_column = |ui: &mut egui::Ui, s: &mut Self, col_h: f32| {
                    if expanded_height {
                        ui.set_min_height(col_h);
                    }
                    // Explicit vertical spaces below, so no hidden item spacing
                    // piles up between rows.
                    let sx = ui.spacing().item_spacing.x;
                    ui.spacing_mut().item_spacing = Vec2::new(sx, 0.0);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        eq_mark(ui, th, playing);
                        ui.label(RichText::new("NOW PLAYING").font(bold_id(11.0)).color(th.accent));
                    });
                    ui.add_space(10.0);
                    // Title is limited to two lines, with an ellipsis after that.
                    let title_job = {
                        let w = ui.available_width().max(80.0);
                        let mut job = egui::text::LayoutJob::simple(shown_title(&s.cfg, &t), serif_id(36.0), th.text, w);
                        job.wrap.max_rows = 2;
                        job.wrap.overflow_character = Some('…');
                        job
                    };
                    ui.add(egui::Label::new(title_job));
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new(&t.artist).font(serif_italic_id(19.0)).color(th.dim2)));
                    ui.add_space(14.0);
                    // Meta row: like state · album
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if liked {
                            ui.label(icon_text(ic::FAVORITE, "Liked", 13.0, th.accent));
                        }
                        if !t.album.is_empty() {
                            let album = if s.cfg.clean_titles { lyrics::clean_title(&t.album) } else { t.album.clone() };
                            ui.label(RichText::new(album).size(13.0).color(th.dim));
                        }
                    });
                    ui.add_space(16.0);
                    // Actions: one compact row of tonal icon buttons.
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let like_icon = if liked { ic::FAVORITE } else { ic::FAVORITE_BORDER };
                        if ring_btn(ui, th, like_icon, liked).on_hover_text(if liked { "Unlike" } else { "Like" }).clicked() && t.local.is_empty() {
                            s.toggle_like(&t);
                        }
                        if ring_btn(ui, th, ic::LYRICS, lyrics_shown).on_hover_text("Lyrics").clicked() {
                            s.lyrics_enabled = !lyrics_shown;
                            s.cfg.auto_show_lyrics = s.lyrics_enabled;
                            s.cfg.save();
                        }
                        if ring_btn(ui, th, ic::ALBUM, s.vinyl_open).on_hover_text("Vinyl").clicked() {
                            s.vinyl_open = !s.vinyl_open;
                        }
                        if ring_btn(ui, th, ic::EQ, s.cfg.show_visualiser).on_hover_text("Visualiser").clicked() {
                            s.cfg.show_visualiser = !s.cfg.show_visualiser;
                            s.cfg.save();
                        }
                        if ring_btn(ui, th, ic::ADD, false).on_hover_text("Add to playlist").clicked() {
                            s.adding = Some(t.clone());
                        }
                        if ring_btn(ui, th, ic::QUEUE, s.show_queue).on_hover_text("Queue").clicked() {
                            s.show_queue = !s.show_queue;
                        }
                    });
                    ui.add_space(18.0);
                    // Status anchored to the bottom of the column when the card is
                    // expanded, so no dead space is left under the actions.
                    if expanded_height {
                        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                            if s.snap.loading {
                                ui.horizontal(|ui| {
                                    spin(ui, th);
                                    ui.label(RichText::new("Preparing your track…").size(12.5).color(th.dim));
                                });
                            } else if s.snap.paused {
                                ui.label(RichText::new("Paused").size(12.5).color(th.dim));
                            } else {
                                ui.label(RichText::new("Enjoying your music").size(12.5).color(th.dim));
                            }
                        });
                    } else if s.snap.loading {
                        ui.horizontal(|ui| {
                            spin(ui, th);
                            ui.label(RichText::new("Preparing your track…").size(12.5).color(th.dim));
                        });
                    } else if s.snap.paused {
                        ui.label(RichText::new("Paused").size(12.5).color(th.dim));
                    } else {
                        ui.label(RichText::new("Enjoying your music").size(12.5).color(th.dim));
                    }
                };

                if wide_pane {
                    // Fixed vinyl column so its position never shifts with the title.
                    let vinyl_w = 320.0_f32;
                    let info_width = (inner_width - art_side - 30.0 - vinyl_w).max(120.0);
                    // Hero: artwork | info | lyrics panel or vinyl player.
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(Vec2::new(art_side, art_side), Layout::top_down(Align::Center), |ui| {
                            let (art, _) = ui.allocate_exact_size(Vec2::splat(art_side), Sense::hover());
                            glow_art(ui, th, t.thumb_src(), art, playing);
                        });
                        ui.add_space(18.0);
                        // Fixed height keeps the row from resizing with the title.
                        let info_h = column_height;
                        ui.allocate_ui_with_layout(Vec2::new(info_width, info_h), Layout::top_down(Align::Min), |ui| {
                            info_column(ui, self, column_height);
                        });
                    }); // close horizontal_top: vinyl/lyrics must not be in the flow
                    // Anchor the vinyl (or lyrics) panel to the right side of the card,
                    // independent of the song metadata.
                    let vinyl_x = card_origin.x + inner_width - 320.0;
                    let vinyl_rect = Rect::from_min_size(
                        Pos2::new(vinyl_x, card_origin.y),
                        Vec2::new(320.0, column_height),
                    );
                    ui.allocate_new_ui(UiBuilder::new().max_rect(vinyl_rect), |ui| {
                            if show_vinyl_pane {
                                let vsize = 240.0_f32;
                                let disp = self.disp.clone();
                                vinyl(ui, th, vsize, playing, &disp);
                            } else {
                                egui::Frame::none().fill(th.panel).rounding(24.0)
                                    .inner_margin(Margin::same(16.0)).show(ui, |ui| {
                                        ui.set_width(292.0);
                                        ui.set_min_height((column_height - 32.0).max(120.0));
                                        ui.add_space(2.0);
                                        egui::ScrollArea::vertical()
                                            .id_salt("now-playing-lyrics-panel")
                                            .max_height((column_height - 38.0).max(120.0))
                                            .max_width(292.0)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                ui.set_width(288.0);
                                                self.draw_lyrics(ui);
                                            });
                                    });
                            }
                        });
                } else {
                    // Compact: artwork and metadata share a bounded row; lyrics
                    // become a full-width, height-limited panel beneath it.
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(Vec2::new(art_side, art_side), Layout::top_down(Align::Center), |ui| {
                            let (art, _) = ui.allocate_exact_size(Vec2::splat(art_side), Sense::hover());
                            glow_art(ui, th, t.thumb_src(), art, playing);
                        });
                        ui.add_space(18.0);
                        let info_h = if expanded_height { art_side } else { 0.0 };
                        ui.allocate_ui_with_layout(Vec2::new(info_width, info_h), Layout::top_down(Align::Min), |ui| {
                            info_column(ui, self, art_side);
                        });
                    });
                    if lyrics_shown {
                        ui.add_space(16.0);
                        let compact_lyrics_height = if expanded_height {
                            (card_content_height - art_side - 96.0).max(160.0)
                        } else {
                            260.0
                        };
                        egui::Frame::none().fill(th.panel).rounding(24.0)
                            .inner_margin(Margin::same(16.0)).show(ui, |ui| {
                                ui.set_width(inner_width - 28.0);
                                if expanded_height {
                                    ui.set_min_height(compact_lyrics_height - 28.0);
                                }
                                ui.add_space(2.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("now-playing-lyrics-compact")
                                    .max_height(compact_lyrics_height - 48.0)
                                    .max_width(inner_width - 28.0)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.set_width(inner_width - 32.0);
                                        self.draw_lyrics(ui);
                                    });
                            });
                    }
                }
            });
        let card_h = card.response.rect.height();

        if self.cfg.show_visualiser {
            ui.add_space(18.0);
            let style = self.cfg.viz;
            let vw = (ui.available_width() - 28.0).max(200.0);
            // Give the visualiser frame EXACTLY the space left between the card
            // and the player bar (6 px breathing pad at the bottom). The bars
            // area is whatever remains inside the frame after its own margins,
            // header row and spacing, measured from the real cursor position —
            // so the bars always fill the frame with no dead band and the frame
            // never extends past the panel edge.
            // ui.available_height() cannot be used here: inside the scroll area
            // it is the viewport height, not the space left below the card, so
            // the size comes from the page height and the card's measured
            // height. When the card is taller than the page (very long title),
            // the floor keeps a 96 px visualiser and the scroll area above
            // makes it reachable instead of clipping it in half.
            let total_h = (page_h - card_h - 18.0).max(96.0) - 6.0;
            egui::Frame::none()
                .fill(th.panel)
                .rounding(24.0)
                .inner_margin(Margin::symmetric(16.0, 12.0))
                .show(ui, |ui| {
                    ui.set_min_height((total_h - 24.0).max(52.0));
                    ui.set_width(vw);
                    let content_top = ui.cursor().top();
                    ui.horizontal(|ui| {
                        ui.label(icon_text(ic::EQ, "Audio visualiser", 11.0, th.dim));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for (i, name) in ["Radial", "Mirror", "Bars"].iter().enumerate() {
                                let active = self.cfg.viz == 2 - i;
                                if chip(ui, th, "", name, active).clicked() {
                                    self.cfg.viz = 2 - i;
                                    self.cfg.save();
                                }
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let header_used = ui.cursor().top() - content_top;
                    let vh = ((total_h - 24.0) - header_used - 6.0).max(40.0);
                    let resp = draw_viz(ui, th, &self.disp, style, Vec2::new(vw, vh));
                    if resp.clicked() {
                        self.cfg.viz = (self.cfg.viz + 1) % 3;
                        self.cfg.save();
                    }
                });
        }
        });
    }
    
    fn draw_lyrics(&mut self, ui: &mut egui::Ui) {
        let th = self.theme;
        ui.horizontal(|ui| {
            ui.label(icon_text(ic::LYRICS, "Lyrics", 19.0, th.text));
            if let Some(l) = &self.lyrics {
                ui.label(RichText::new(format!("via {}", l.source)).size(11.0).color(th.dim));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.lyrics.as_ref().map_or(false, |l| !l.synced.is_empty()) {
                    if self.cfg.lyrics_offset != 0 {
                        ui.label(RichText::new(format!("{:+} ms", self.cfg.lyrics_offset)).size(11.0).color(th.accent));
                    }
                    if chip(ui, th, ic::ADD, "0.5 s", false).clicked() {
                        self.cfg.lyrics_offset += 500;
                        self.cfg.save();
                    }
                    if chip(ui, th, ic::CLOSE, "0.5 s", false).clicked() {
                        self.cfg.lyrics_offset -= 500;
                        self.cfg.save();
                    }
                }
            });
        });
        ui.add_space(6.0);
        if self.lyrics_loading {
            ui.horizontal(|ui| {
                spin(ui, th);
                ui.label(RichText::new("Finding lyrics…").color(th.dim));
            });
            return;
        }
        let offset = self.cfg.lyrics_offset;
        let pos = self.snap.pos;
        let mut seek: Option<f64> = None;
        let mut new_cur = self.lyric_cur;
        match &self.lyrics {
            Some(l) if !l.synced.is_empty() => {
                let cur = lyrics::current(&l.synced, pos, offset);
                ui.add_space(12.0);
                for (i, line) in l.synced.iter().enumerate() {
                        let active = Some(i) == cur;
                        let txt = if line.text.trim().is_empty() { "…".to_string() } else { line.text.clone() };
                        let r = if active && !line.words.is_empty() {
                            // build a job with per-word colouring
                            let mut job = egui::text::LayoutJob::default();
                            let p = pos + offset as f64 / 1000.0;
                            for w in &line.words {
                                let col = if w.t <= p { th.accent } else { th.dim };
                                job.append(&w.text, 0.0, egui::text::TextFormat {
                                    font_id: bold_id(24.0),
                                    color: col,
                                    ..Default::default()
                                });
                            }
                            if job.text.is_empty() { job.append(&txt, 0.0, egui::text::TextFormat { font_id: bold_id(24.0), color: th.accent, ..Default::default() }); }
                            ui.add(egui::Label::new(job).sense(Sense::click()))
                        } else {
                            let rt = if active {
                                RichText::new(txt).font(bold_id(24.0)).color(th.accent)
                            } else {
                                RichText::new(txt).font(FontId::proportional(18.0)).color(th.dim)
                            };
                            ui.add(egui::Label::new(rt).sense(Sense::click()))
                        };
                        if active && cur != self.lyric_cur {
                            r.scroll_to_me(Some(Align::Center));
                        }
                        if r.clicked() {
                            seek = Some((line.t - offset as f64 / 1000.0).max(0.0));
                        }
                    ui.add_space(6.0);
                }
                ui.add_space(24.0);
                new_cur = cur;
            }
            Some(l) => {
                ui.label(RichText::new(&l.plain).size(16.0).color(th.text));
            }
            None => {
                let msg = if self.lyrics_err.is_empty() { "Lyrics not found." } else { self.lyrics_err.as_str() };
                ui.label(RichText::new(msg).color(th.dim));
            }
        }
        self.lyric_cur = new_cur;
        if let Some(t) = seek {
            let _ = self.cmd.send(Cmd::Seek(t));
        }
    }
}

/// Hero-row sizing for the Now Playing card: `(art_side, info_width, pane_width)`.
/// Pure so the tests below can prove the row never overflows the card: the row
/// is art | info | pane joined by ~70 px of gaps on wide layouts and ~28 px in
/// compact, so the info and pane columns only get what remains after the
/// artwork, and the artwork shrinks before any column can push the card past
/// the window edge. (The old fixed 250/200/190 px minimums overflowed the card
/// on narrow windows, and the unwrapped play/pause row overflowed on top of
/// that — dragging the whole card outside the display.)
fn hero_widths(available: f32, available_height: f32, expanded_height: bool, wide_pane: bool) -> (f32, f32, f32) {
    let inner_width = (available - 40.0).max(240.0);
    const COMPACT_GAP: f32 = 28.0;
    const WIDE_GAP: f32 = 70.0;
    const INFO_FLOOR: f32 = 120.0;

    let card_content_height = if expanded_height { (available_height - 26.0).max(300.0) } else { 0.0 };
    let mut art_side = if expanded_height && wide_pane {
        ((card_content_height - 40.0).min(inner_width * 0.36)).clamp(280.0, 420.0)
    } else if available >= 900.0 {
        280.0
    } else {
        (available * 0.38).clamp(150.0, 230.0)
    };

    if wide_pane {
        // Reserve a fixed right pane (vinyl / lyrics) of 260 px so it never
        // overflows the card; shrink the artwork first to keep the info column.
        const PANE_W: f32 = 320.0;
        art_side = art_side.min((inner_width - WIDE_GAP - INFO_FLOOR - PANE_W).max(150.0));
        let free = (inner_width - art_side - WIDE_GAP).max(0.0);
        let info = (free - PANE_W).min(340.0).max(INFO_FLOOR.min(free));
        let pane = (free - info).max(0.0);
        (art_side, info, pane)
    } else {
        // Compact: shrink the artwork first so the info column keeps at least
        // INFO_FLOOR when the window allows it.
        art_side = art_side.min((inner_width - COMPACT_GAP - INFO_FLOOR).max(150.0));
        let info = (inner_width - art_side - COMPACT_GAP).max(0.0);
        (art_side, info, 0.0)
    }
}

#[cfg(test)]
mod hero_width_tests {
    use super::hero_widths;

    /// The hero row must fit inside the card on every window width, every
    /// layout (wide pane / compact pane, expanded / visualiser height).
    #[test]
    fn hero_row_never_overflows() {
        for available in [320.0, 400.0, 500.0, 646.0, 700.0, 860.0, 980.0, 1180.0, 1400.0, 1920.0, 3000.0] {
            for expanded_height in [true, false] {
                for wide_pane in [true, false] {
                    for ah in [500.0, 760.0, 1200.0] {
                        let (art, info, pane) = hero_widths(available, ah, expanded_height, wide_pane);
                        let inner = (available - 40.0).max(240.0);
                        let gap = if wide_pane { 70.0 } else { 28.0 };
                        let total = art + gap + info + pane;
                        assert!(
                            total <= inner + 0.5,
                            "available={available} expanded={expanded_height} wide={wide_pane}: \
                             row {art} + {gap} + {info} + {pane} = {total} > card {inner}"
                        );
                    }
                }
            }
        }
    }

    /// On realistic window widths the info column keeps usable room for the
    /// play/pause row and the wrapped ring buttons.
    #[test]
    fn info_column_stays_usable() {
        // Minimum app window: 860 px wide minus the 214 px sidebar.
        let (_, info, _) = hero_widths(646.0, 760.0, true, false);
        assert!(info >= 300.0, "compact info column {info} too narrow");
        // Wide window with all panes open.
        let (_, info, pane) = hero_widths(1180.0, 760.0, true, true);
        assert!(info >= 250.0 && pane >= 160.0, "wide columns {info}/{pane} too narrow");
    }
}
