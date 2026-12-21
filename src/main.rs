//! Rustym - simple, ad-free YouTube Music player (UI).
// Release builds on Windows are normal windowed apps: no console window opens.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod distro;
mod engine;
mod imgcache;
mod local;
mod lyrics;
mod mpris;
mod pages;
mod store;
mod ytm;

use eframe::egui::{
    self, Align, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, ImageSource, Layout, Margin,
    Pos2, Rect, RichText, Sense, Shape, Stroke, UiBuilder, Vec2,
};
use engine::*;
use eframe::egui::load::{BytesLoader, ImageLoader};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

// ---------------- themes ----------------

#[derive(Clone, Copy)]
struct Theme {
    name: &'static str,
    bg: Color32,
    panel: Color32,
    card: Color32,
    card2: Color32,
    accent: Color32,
    text: Color32,
    dim: Color32,
    dim2: Color32,
    light: bool,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const THEMES: [Theme; 7] = [
    Theme { name: "Crimson", bg: rgb(11, 11, 14), panel: rgb(18, 18, 23), card: rgb(28, 28, 36), card2: rgb(44, 44, 58),
            accent: rgb(255, 61, 94), text: rgb(240, 240, 245), dim: rgb(140, 140, 155), dim2: rgb(175, 175, 190), light: false },
    Theme { name: "Ocean", bg: rgb(8, 12, 20), panel: rgb(13, 19, 31), card: rgb(22, 31, 48), card2: rgb(34, 48, 72),
            accent: rgb(62, 153, 255), text: rgb(236, 242, 250), dim: rgb(130, 148, 172), dim2: rgb(168, 184, 205), light: false },
    Theme { name: "Emerald", bg: rgb(8, 14, 12), panel: rgb(13, 21, 18), card: rgb(22, 34, 29), card2: rgb(34, 52, 45),
            accent: rgb(30, 215, 130), text: rgb(236, 248, 242), dim: rgb(126, 152, 140), dim2: rgb(166, 190, 178), light: false },
    Theme { name: "Violet", bg: rgb(12, 10, 18), panel: rgb(19, 16, 29), card: rgb(30, 26, 46), card2: rgb(46, 40, 70),
            accent: rgb(168, 120, 255), text: rgb(242, 238, 250), dim: rgb(146, 136, 168), dim2: rgb(184, 176, 205), light: false },
    Theme { name: "Sunset", bg: rgb(16, 11, 10), panel: rgb(25, 17, 15), card: rgb(40, 28, 24), card2: rgb(60, 42, 36),
            accent: rgb(255, 140, 50), text: rgb(250, 242, 236), dim: rgb(166, 146, 136), dim2: rgb(204, 184, 172), light: false },
    Theme { name: "Snow", bg: rgb(245, 245, 248), panel: rgb(255, 255, 255), card: rgb(236, 236, 242), card2: rgb(220, 220, 230),
            accent: rgb(255, 45, 85), text: rgb(22, 22, 30), dim: rgb(110, 110, 125), dim2: rgb(75, 75, 90), light: true },
    // Warm near-black with a cream accent - the signature Rustym look.
    Theme { name: "Midnight", bg: rgb(22, 17, 14), panel: rgb(15, 12, 10), card: rgb(34, 27, 22), card2: rgb(51, 41, 32),
            accent: rgb(242, 201, 162), text: rgb(247, 240, 231), dim: rgb(158, 143, 130), dim2: rgb(199, 183, 167), light: false },
];

/// Material You typography: Noto Sans Regular for body text, Medium for labels
/// and controls, Bold for headings and titles. The helper names stay short.
const M3_SANS: &str = "m3-sans";
const M3_MEDIUM: &str = "m3-medium";
const M3_BOLD: &str = "m3-bold";

/// Bold display font for headings and titles.
fn serif_id(size: f32) -> FontId {
    bold_id(size)
}

/// Regular body font (sub-titles, artist names, lyrics).
fn serif_italic_id(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Medium weight for labels, buttons, chips and track names.
pub(crate) fn medium_id(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(M3_MEDIUM.into()))
}

/// Bold weight for titles and strong text.
pub(crate) fn bold_id(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(M3_BOLD.into()))
}

// ---------------- Material You (Material 3) toolkit ----------------

/// Icon code points from Material Icons Round (bundled in assets/fonts).
pub(crate) mod ic {
    pub const HOME: &str = "\u{e88a}";
    pub const SEARCH: &str = "\u{e8b6}";
    pub const FAVORITE: &str = "\u{e87d}";
    pub const FAVORITE_BORDER: &str = "\u{e87e}";
    pub const PLAY: &str = "\u{e037}";
    pub const PAUSE: &str = "\u{e034}";
    pub const NEXT: &str = "\u{e044}";
    pub const PREV: &str = "\u{e045}";
    pub const SHUFFLE: &str = "\u{e043}";
    pub const REPEAT: &str = "\u{e040}";
    pub const REPEAT_ONE: &str = "\u{e041}";
    pub const LIBRARY: &str = "\u{e030}";
    pub const HISTORY: &str = "\u{e889}";
    pub const FOLDER: &str = "\u{e2c7}";
    pub const SETTINGS: &str = "\u{e8b8}";
    pub const QUEUE: &str = "\u{e03d}";
    pub const LYRICS: &str = "\u{ec0b}";
    pub const EQ: &str = "\u{e1b8}";
    pub const TUNE: &str = "\u{e429}";
    pub const VOLUME: &str = "\u{e050}";
    pub const ADD: &str = "\u{e145}";
    pub const CLOSE: &str = "\u{e5cd}";
    pub const BACK: &str = "\u{e5c4}";
    pub const NOTE: &str = "\u{e405}";
    pub const ALBUM: &str = "\u{e019}";
    pub const RADIO: &str = "\u{e03e}";
    pub const STOP: &str = "\u{e047}";
    pub const REFRESH: &str = "\u{e5d5}";
    pub const LOGIN: &str = "\u{ea77}";
    pub const LOGOUT: &str = "\u{e9ba}";
    pub const UP: &str = "\u{e316}";
    pub const DOWN: &str = "\u{e313}";
    pub const DELETE: &str = "\u{e872}";
    pub const PLAYLIST_ADD: &str = "\u{e03b}";
    pub const PLAYLIST_PLAY: &str = "\u{e05f}";
    pub const TIMER: &str = "\u{e425}";
    pub const BEDTIME: &str = "\u{ef44}";
    pub const BUG: &str = "\u{e868}";
    pub const INFO: &str = "\u{e88e}";
    pub const WARNING: &str = "\u{e002}";
    pub const ERROR: &str = "\u{e000}";
    pub const CHECK_CIRCLE: &str = "\u{e86c}";
    pub const UPDATE: &str = "\u{e8d7}";
    pub const SAVE: &str = "\u{e161}";
    pub const CLEAN: &str = "\u{f0ff}";
    pub const SPEED: &str = "\u{e9e4}";
    pub const STAR: &str = "\u{e838}";
    pub const HEADPHONES: &str = "\u{f01f}";
    pub const BAR_CHART: &str = "\u{e26b}";
    pub const LIBRARY_ADD: &str = "\u{e02e}";
}

const M3_ICONS: &str = "m3-icons";

/// Font id for the Material icon family.
pub(crate) fn icon_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(M3_ICONS.into()))
}

/// Text colour that sits on an accent fill (M3 `on-primary`).
pub(crate) fn on_accent(th: Theme) -> Color32 {
    if th.light {
        Color32::WHITE
    } else {
        rgb(20, 15, 11)
    }
}

/// M3 outline role, toned from the text colour.
pub(crate) fn outline(th: Theme) -> Color32 {
    lerp_col(th.bg, th.text, 0.24)
}

/// Emphasised deceleration curve used by Material You motion.
pub(crate) fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// Smoothly animated boolean (0..1) with M3 timing.
pub(crate) fn anim_bool(ui: &egui::Ui, id: impl std::hash::Hash, on: bool) -> f32 {
    ui.ctx()
        .animate_bool_with_time_and_easing(ui.id().with(id), on, 0.20, ease_out)
}

/// A widget text that starts with a Material icon and then a label.
pub(crate) fn icon_text(glyph: &str, label: &str, size: f32, color: Color32) -> egui::WidgetText {
    let mut job = egui::text::LayoutJob::default();
    if !glyph.is_empty() {
        job.append(
            glyph,
            0.0,
            egui::TextFormat {
                font_id: icon_font(size * 1.20),
                color,
                ..Default::default()
            },
        );
    }
    if !label.is_empty() {
        if !glyph.is_empty() {
            job.append(" ", 0.0, egui::TextFormat { font_id: FontId::proportional(size), color, ..Default::default() });
        }
        job.append(label, 0.0, egui::TextFormat { font_id: FontId::proportional(size), color, ..Default::default() });
    }
    job.into()
}

/// Soft layered drop shadow (M3 elevation). Cheap: a few translucent rounded rects.
pub(crate) fn soft_shadow(p: &egui::Painter, rect: Rect, rounding: f32, alpha: u8, dy: f32, blur: f32) {
    if alpha == 0 {
        return;
    }
    let steps = 5;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32;
        let grow = t * blur * 0.45;
        let a = (alpha as f32 * (1.0 - t * 0.72) / steps as f32) as u8;
        p.rect_filled(
            rect.translate(Vec2::new(0.0, dy * (0.35 + 0.65 * (1.0 - t)))).expand(grow),
            rounding + grow,
            Color32::from_black_alpha(a),
        );
    }
}

/// Material ripple: an expanding, fading circle clipped inside `rect` after a press or click.
pub(crate) fn ripple(ui: &mut egui::Ui, resp: &egui::Response, rect: Rect, rounding: f32, color: Color32) {
    let id = resp.id.with("m3-ripple");
    let now = ui.input(|i| i.time);
    if resp.is_pointer_button_down_on() {
        if let Some(pos) = ui.ctx().pointer_interact_pos() {
            ui.data_mut(|d| d.insert_temp(id, (now, pos, rect.width().max(rect.height()) * 1.1)));
        }
    }
    let Some((t0, pos, maxr)) = ui.data(|d| d.get_temp::<(f64, Pos2, f32)>(id)) else { return };
    let age = (now - t0) as f32;
    let dur = 0.45;
    if age < 0.0 || age >= dur {
        return;
    }
    let k = age / dur;
    let r = maxr * ease_out(k);
    let a = (1.0 - k) * 0.20 * (color.a() as f32 / 255.0);
    let rr = rounding.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let clip = rect.intersect(ui.clip_rect()).shrink(rr * 0.15);
    if clip.width() <= 0.0 || clip.height() <= 0.0 {
        return;
    }
    ui.painter().with_clip_rect(clip).circle_filled(
        pos,
        r,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (a * 255.0) as u8),
    );
    ui.ctx().request_repaint();
}

fn apply_theme(ctx: &egui::Context, th: &Theme) {
    let mut v = if th.light { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = th.bg;
    v.window_fill = th.panel;
    v.extreme_bg_color = th.card;
    v.faint_bg_color = th.card;
    v.code_bg_color = th.card;
    v.selection.bg_fill = th.accent.gamma_multiply(0.35);
    v.hyperlink_color = th.accent;
    v.widgets.noninteractive.fg_stroke.color = th.dim2;
    v.widgets.inactive.fg_stroke.color = th.text;
    v.widgets.hovered.fg_stroke.color = th.text;
    v.widgets.active.fg_stroke.color = th.text;
    v.widgets.inactive.weak_bg_fill = th.card;
    v.widgets.inactive.bg_fill = th.card;
    v.widgets.hovered.weak_bg_fill = th.card2;
    v.widgets.hovered.bg_fill = th.card2;
    v.widgets.active.weak_bg_fill = th.card2;
    v.widgets.active.bg_fill = th.card2;
    // Material You shapes: pill buttons, rounded fields and dialogs.
    v.widgets.noninteractive.rounding = 12.0.into();
    v.widgets.inactive.rounding = 20.0.into();
    v.widgets.hovered.rounding = 20.0.into();
    v.widgets.active.rounding = 20.0.into();
    v.widgets.open.rounding = 12.0.into();
    v.window_rounding = 28.0.into();
    v.menu_rounding = 16.0.into();
    v.widgets.noninteractive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.active.bg_stroke = Stroke::NONE;
    v.widgets.hovered.expansion = 0.0;
    v.widgets.active.expansion = 0.0;
    v.window_stroke = Stroke::new(1.0_f32, th.card2);
    v.window_shadow.offset = Vec2::new(0.0, 12.0);
    v.window_shadow.blur = 36.0;
    v.window_shadow.color = Color32::from_black_alpha(130);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        s.spacing.button_padding = Vec2::new(18.0, 9.0);
        s.spacing.interact_size.y = 36.0;
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.spacing.scroll.bar_width = 6.0;
        s.spacing.scroll.floating_allocated_width = 8.0;
        // Buttons and menus use the regular body font.
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Heading, bold_id(20.0));
    });
}

// ---------------- helpers ----------------

enum Msg {
    Results(u64, Vec<Track>),
    Error(u64, String),
    Trending(Vec<Track>),
    TrendingErr(String),
    Remote(Vec<RemotePl>),
    RemoteErr(String),
    /// Some(browser) when a browser login was found, None when cookies.txt was used.
    LoginOk(Option<String>),
    LoginFail(String),
    LoginProgress(String),
    Home(Vec<ytm::Shelf>),
    HomeErr(String),
    SearchRes(u64, ytm::SearchOut),
    Suggest(u64, Vec<String>),
    Detail(u64, ytm::Detail),
    DetailErr(u64, String),
    /// 0 = albums, 1 = artists
    Cards(u8, Vec<ytm::Card>),
    CardsErr(u8, String),
    History(Vec<(String, Vec<Track>)>),
    HistoryErr(String),
    Lyrics(String, lyrics::Lyrics),
    LyricsErr(String, String),
    LikedIds(Vec<String>),
    /// Google account name + avatar URL.
    Account(String, String),
    /// Spotify import finished: (playlist name, matched tracks).
    SpotifyImported(String, Vec<Track>),
    /// User-facing notice shown as a toast.
    Toast(String),
    PlayNow(Vec<Track>),
    Local(Vec<Track>),
    /// Something changed in the YouTube library: reload the playlist list.
    LibraryChanged,
    /// Finished updating yt-dlp / deno from Settings > Dependencies.
    Deps(String),
}

#[derive(PartialEq, Clone, Copy)]
enum View {
    Home,
    Mix(usize),
    Remote(usize),
    Search,
    Liked,
    Now,
    Playlists,
    Playlist(usize),
    Settings,
    Logs,
    Albums,
    Artists,
    History,
    Stats,
    Local,
    Detail,
}

enum Act {
    Play(usize),
    Add(usize),
    Remove(usize),
    PlayNext(usize),
    Enqueue(usize),
    Like(usize),
    Radio(usize),
    ToArtist(usize),
    ToAlbum(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Shuffle,
    Repeat,
    RepeatOne,
    Heart,
}

fn icon_char(icon: Icon, active: bool) -> &'static str {
    match icon {
        Icon::Play => ic::PLAY,
        Icon::Pause => ic::PAUSE,
        Icon::Next => ic::NEXT,
        Icon::Prev => ic::PREV,
        Icon::Shuffle => ic::SHUFFLE,
        Icon::Repeat => ic::REPEAT,
        Icon::RepeatOne => ic::REPEAT_ONE,
        Icon::Heart => if active { ic::FAVORITE } else { ic::FAVORITE_BORDER },
    }
}


struct Mix {
    title: &'static str,
    sub: &'static str,
    query: &'static str,
    c1: Color32,
    c2: Color32,
}

static MIXES: [Mix; 8] = [
    Mix { title: "Top Hits", sub: "The biggest songs right now", query: "top hits 2026 official audio", c1: rgb(255, 61, 94), c2: rgb(120, 20, 80) },
    Mix { title: "Tamil Hits", sub: "Kollywood favourites", query: "tamil hit songs 2026", c1: rgb(255, 150, 40), c2: rgb(160, 40, 30) },
    Mix { title: "Hindi Hits", sub: "Bollywood chartbusters", query: "latest hindi songs 2026", c1: rgb(250, 90, 160), c2: rgb(90, 30, 140) },
    Mix { title: "Chill Vibes", sub: "Relax and unwind", query: "chill songs playlist relaxing", c1: rgb(60, 190, 200), c2: rgb(30, 70, 140) },
    Mix { title: "Workout Energy", sub: "Power through your set", query: "workout gym motivation songs", c1: rgb(255, 100, 60), c2: rgb(130, 20, 40) },
    Mix { title: "Lo-fi Focus", sub: "Beats to work and study to", query: "lofi beats songs focus", c1: rgb(130, 120, 255), c2: rgb(40, 30, 110) },
    Mix { title: "Throwback", sub: "Classics you know by heart", query: "best 2000s hit songs", c1: rgb(240, 190, 60), c2: rgb(140, 70, 20) },
    Mix { title: "Late Night Drive", sub: "Your after-hours soundtrack", query: "late night drive songs", c1: rgb(40, 120, 255), c2: rgb(20, 20, 70) },
];

static PAL: [(Color32, Color32); 5] = [
    (rgb(255, 61, 94), rgb(90, 20, 90)),
    (rgb(62, 153, 255), rgb(30, 40, 120)),
    (rgb(30, 215, 130), rgb(10, 80, 70)),
    (rgb(255, 140, 50), rgb(130, 40, 30)),
    (rgb(168, 120, 255), rgb(60, 30, 120)),
];

fn lerp_col(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Filled rounded rectangle with a diagonal two-colour gradient.
fn rounded_gradient(p: &egui::Painter, r: Rect, rad: f32, c1: Color32, c2: Color32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let rad = rad.min(r.height() / 2.0).min(r.width() / 2.0);
    let corners = [
        (Pos2::new(r.right() - rad, r.top() + rad), -FRAC_PI_2),
        (Pos2::new(r.right() - rad, r.bottom() - rad), 0.0),
        (Pos2::new(r.left() + rad, r.bottom() - rad), FRAC_PI_2),
        (Pos2::new(r.left() + rad, r.top() + rad), PI),
    ];
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.center(), lerp_col(c1, c2, 0.5));
    let mut n = 0u32;
    for (c, a0) in corners {
        for k in 0..=6 {
            let a = a0 + FRAC_PI_2 * k as f32 / 6.0;
            let pt = Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin());
            let t = ((pt.x - r.left()) / r.width().max(1.0)) * 0.35 + ((pt.y - r.top()) / r.height().max(1.0)) * 0.65;
            m.colored_vertex(pt, lerp_col(c1, c2, t.clamp(0.0, 1.0)));
            n += 1;
        }
    }
    for i in 1..n {
        m.add_triangle(0, i, i + 1);
    }
    m.add_triangle(0, n, 1);
    p.add(Shape::mesh(m));
}

#[derive(Clone, Copy)]
enum Glyph {
    Home,
    Search,
    Heart,
    History,
    Playlist,
    Album,
    Folder,
    Gear,
}

fn glyph_char(g: Glyph) -> &'static str {
    match g {
        Glyph::Home => ic::HOME,
        Glyph::Search => ic::SEARCH,
        Glyph::Heart => ic::FAVORITE,
        Glyph::History => ic::HISTORY,
        Glyph::Playlist => ic::PLAYLIST_PLAY,
        Glyph::Album => ic::ALBUM,
        Glyph::Folder => ic::FOLDER,
        Glyph::Gear => ic::SETTINGS,
    }
}

fn section(ui: &mut egui::Ui, th: Theme, title: &str, sub: &str) {
    ui.add_space(20.0);
    ui.label(RichText::new(title).font(serif_id(22.0)).color(th.text));
    if !sub.is_empty() {
        ui.label(RichText::new(sub).size(13.0).color(th.dim));
    }
    ui.add_space(8.0);
}

/// Lays `n` cards out in a responsive grid; `f(ui, index, card_width)` draws one card.
fn grid(ui: &mut egui::Ui, n: usize, min_w: f32, mut f: impl FnMut(&mut egui::Ui, usize, f32)) {
    let gap = 16.0;
    let avail = ui.available_width();
    let cols = (((avail + gap) / (min_w + gap)).floor() as usize).max(1);
    let w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).floor();
    let mut i = 0;
    while i < n {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for j in i..(i + cols).min(n) {
                f(ui, j, w);
            }
        });
        ui.add_space(gap - 8.0);
        i += cols;
    }
}

/// Small Material floating action button that scales and fades in on hover.
fn play_bubble(p: &egui::Painter, th: Theme, c: Pos2, k: f32) {
    if k < 0.02 {
        return;
    }
    let r = 22.0 * (0.70 + 0.30 * k);
    soft_shadow(p, Rect::from_center_size(c, Vec2::splat(r * 2.0)), r, (90.0 * k) as u8, 3.0, 10.0);
    p.circle_filled(c, r, th.accent.gamma_multiply(k));
    p.text(c, Align2::CENTER_CENTER, ic::PLAY, icon_font(22.0 * (0.7 + 0.3 * k)), on_accent(th).gamma_multiply(k));
}

/// Draws `text` on one line at `pos` (left-centre) and ends it with "…" when it is wider than
/// `max_w`, instead of being chopped off at the card edge.
fn ellipsis_text(p: &egui::Painter, pos: Pos2, text: &str, font: FontId, color: Color32, max_w: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width: max_w.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = p.layout_job(job);
    let top_left = Pos2::new(pos.x, pos.y - galley.size().y / 2.0);
    p.galley(top_left, galley, color);
}

/// UV rectangle that crops an image of `img` pixels so it *covers* a box of `boxs` without
/// stretching (centre crop).
pub(crate) fn cover_uv(img: Vec2, boxs: Vec2) -> Rect {
    if img.x <= 0.0 || img.y <= 0.0 || boxs.x <= 0.0 || boxs.y <= 0.0 {
        return Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    }
    let ia = img.x / img.y;
    let ba = boxs.x / boxs.y;
    if ia > ba {
        let w = ba / ia;
        Rect::from_min_max(Pos2::new((1.0 - w) / 2.0, 0.0), Pos2::new((1.0 + w) / 2.0, 1.0))
    } else {
        let h = ia / ba;
        Rect::from_min_max(Pos2::new(0.0, (1.0 - h) / 2.0), Pos2::new(1.0, (1.0 + h) / 2.0))
    }
}

/// Network picture that fills `rect` (cropped, never stretched). Used by the home page cards.
pub(crate) fn cover_image(ui: &egui::Ui, uri: &str, rect: Rect, radius: f32) {
    let img = egui::Image::new(ImageSource::Uri(uri.to_owned().into()));
    let uv = match img.load_for_size(ui.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => cover_uv(texture.size, rect.size()),
        _ => Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
    };
    img.uv(uv).fit_to_exact_size(rect.size()).rounding(radius).paint_at(ui, rect);
}

fn track_card(ui: &mut egui::Ui, th: Theme, t: &Track, w: f32) -> egui::Response {
    // Material You card: 20 px corners, tonal surface that lifts on hover, rounded artwork
    // and a floating play button that scales in.
    let pad = 12.0;
    let side = (w - pad * 2.0).floor();
    let h = side + pad + 60.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let p = ui.painter().clone();
    if k > 0.01 {
        soft_shadow(&p, rect.shrink(4.0), 20.0, (80.0 * k) as u8, 4.0 + 4.0 * k, 18.0);
    }
    p.rect_filled(rect, 20.0, lerp_col(th.card, th.card2, k));
    let img = Rect::from_min_size(rect.min + Vec2::splat(pad), Vec2::splat(side));
    thumb(ui, t.thumb_src(), img, 16.0);
    let p = ui.painter().clone();
    if k > 0.01 {
        p.rect_filled(img, 16.0, Color32::from_black_alpha((50.0 * k) as u8));
    }
    play_bubble(&p, th, img.right_bottom() + Vec2::new(-28.0, -28.0 + 8.0 * (1.0 - k)), k);
    let tw = w - 24.0;
    ellipsis_text(&p, Pos2::new(rect.left() + 12.0, img.bottom() + 20.0), &t.title, medium_id(14.5), th.text, tw);
    ellipsis_text(&p, Pos2::new(rect.left() + 12.0, img.bottom() + 40.0), &t.artist, FontId::proportional(12.5), th.dim, tw);
    if press > 0.01 {
        p.rect_filled(rect, 20.0, Color32::from_black_alpha((18.0 * press) as u8));
    }
    ripple(ui, &resp, rect, 20.0, th.text);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn mix_card(ui: &mut egui::Ui, th: Theme, title: &str, sub: &str, c1: Color32, c2: Color32, w: f32) -> egui::Response {
    let h = (w * 0.66).floor();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w + 4.0, h + 12.0), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let lift = k * (1.0 - 0.5 * press);
    let r = Rect::from_min_size(rect.min + Vec2::new(2.0, 8.0 - 6.0 * lift), Vec2::new(w, h));
    let p = ui.painter().clone();
    if lift > 0.01 {
        soft_shadow(&p, r.shrink(4.0), 24.0, (90.0 * lift) as u8, 4.0 + 5.0 * lift, 20.0);
    }
    rounded_gradient(&p, r, 24.0, c1, c2);
    let t = ui.input(|i| i.time) as f32;
    let _ = t;
    let clip = p.with_clip_rect(Rect::from_min_max(r.left_top(), Pos2::new(r.right() - 62.0, r.bottom())).shrink(2.0));
    clip.text(Pos2::new(r.left() + 18.0, r.bottom() - 38.0), Align2::LEFT_CENTER, title, FontId::proportional(19.0), Color32::WHITE);
    clip.text(Pos2::new(r.left() + 18.0, r.bottom() - 16.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), Color32::from_white_alpha(205));
    play_bubble(&p, th, Pos2::new(r.right() - 34.0, r.bottom() - 34.0 + 8.0 * (1.0 - k)), k);
    if press > 0.01 {
        p.rect_filled(r, 24.0, Color32::from_black_alpha((20.0 * press) as u8));
    }
    ripple(ui, &resp, r, 24.0, Color32::WHITE);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Premium collection card for YouTube playlists: layered gradients, a soft accent blob,
/// a semi-transparent glyph, title + subtitle + count, and a play bubble on hover.
fn collection_card(ui: &mut egui::Ui, th: Theme, title: &str, sub: &str, count: Option<usize>, c1: Color32, c2: Color32, _c3: Color32, w: f32) -> egui::Response {
    let h = (w * 0.78).floor();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h + 12.0), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let lift = k * (1.0 - 0.5 * press);
    let r = Rect::from_min_size(rect.min + Vec2::new(0.0, 8.0 - 6.0 * lift), Vec2::new(w, h));
    let p = ui.painter().clone();
    if lift > 0.01 {
        soft_shadow(&p, r.shrink(3.0), 26.0, (95.0 * lift) as u8, 4.0 + 5.0 * lift, 20.0);
    }
    rounded_gradient(&p, r, 22.0, c1, c2);
    // subtle sheen across the card
    p.rect_filled(Rect::from_min_max(r.left_top(), Pos2::new(r.right(), r.top() + h * 0.45)), 22.0, Color32::from_white_alpha(12));
    // large glyph, centre-left, faint
    let glyph_size = h * 0.42 * (1.0 + 0.05 * k);
    p.text(Pos2::new(r.left() + 20.0, r.top() + h * 0.34), Align2::LEFT_CENTER, ic::PLAYLIST_PLAY, icon_font(glyph_size), Color32::from_white_alpha(38));
    // dark gradient overlay at the bottom for text readability
    p.rect_filled(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - h * 0.42), r.right_bottom()), 22.0, Color32::from_black_alpha(90));
    let clip = p.with_clip_rect(r.shrink(2.0));
    clip.text(Pos2::new(r.left() + 18.0, r.bottom() - 52.0), Align2::LEFT_CENTER, title, FontId::proportional(19.0), Color32::WHITE);
    clip.text(Pos2::new(r.left() + 18.0, r.bottom() - 30.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), Color32::from_white_alpha(200));
    if let Some(n) = count {
        clip.text(Pos2::new(r.left() + 18.0, r.bottom() - 12.0), Align2::LEFT_CENTER, format!("{n} videos"), FontId::proportional(11.0), Color32::from_white_alpha(150));
    }
    play_bubble(&p, th, Pos2::new(r.right() - 34.0, r.bottom() - 34.0 + 6.0 * (1.0 - k)), k);
    if press > 0.01 {
        p.rect_filled(r, 22.0, Color32::from_black_alpha((20.0 * press) as u8));
    }
    ripple(ui, &resp, r, 22.0, Color32::WHITE);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Premium local playlist card: collage artwork from the first four tracks, name + count,
/// and a play bubble on hover.
fn playlist_card(ui: &mut egui::Ui, th: Theme, p: &Playlist, w: f32) -> egui::Response {
    let pad = 12.0;
    let art_side = (w - pad * 2.0).floor();
    let h = art_side + 64.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let painter = ui.painter().clone();
    if k > 0.01 {
        soft_shadow(&painter, rect.shrink(4.0), 20.0, (70.0 * k) as u8, 3.0 + 3.0 * k, 16.0);
    }
    painter.rect_filled(rect, 20.0, lerp_col(th.card, th.card2, k));
    if press > 0.01 {
        painter.rect_filled(rect, 20.0, th.text.gamma_multiply(0.05 * press));
    }
    let art = Rect::from_min_size(rect.min + Vec2::splat(pad), Vec2::splat(art_side));
    let tracks = &p.tracks;
    if tracks.is_empty() {
        rounded_gradient(&painter, art, 16.0, th.accent.gamma_multiply(0.30), th.card2);
        painter.text(art.center(), Align2::CENTER_CENTER, ic::PLAYLIST_PLAY, icon_font(art_side * 0.32), th.accent);
    } else if tracks.len() == 1 {
        thumb(ui, tracks[0].thumb_src(), art, 16.0);
    } else {
        // 2x2 collage of the first four tracks
        let half = (art_side / 2.0).floor();
        let gap = 2.0;
        let cell = half - gap;
        for (idx, t) in tracks.iter().take(4).enumerate() {
            let col = idx % 2;
            let row = idx / 2;
            let cell_rect = Rect::from_min_size(
                art.min + Vec2::new(col as f32 * half + gap * 0.5, row as f32 * half + gap * 0.5),
                Vec2::splat(cell),
            );
            thumb(ui, t.thumb_src(), cell_rect, 6.0);
        }
        if tracks.len() > 4 {
            let p = ui.painter().clone();
            p.rect_filled(art, 16.0, Color32::from_black_alpha(90));
            p.text(art.center(), Align2::CENTER_CENTER, format!("+{}", tracks.len() - 4), FontId::proportional(art_side * 0.22), Color32::WHITE);
        }
    }
    let painter = ui.painter().clone();
    if k > 0.01 {
        painter.rect_filled(art, 16.0, Color32::from_black_alpha((40.0 * k) as u8));
    }
    play_bubble(&painter, th, art.right_bottom() + Vec2::new(-26.0, -26.0 + 6.0 * (1.0 - k)), k);
    let tw = w - 24.0;
    ellipsis_text(&painter, Pos2::new(rect.left() + 12.0, art.bottom() + 18.0), &p.name, medium_id(14.5), th.text, tw);
    ellipsis_text(&painter, Pos2::new(rect.left() + 12.0, art.bottom() + 38.0), &format!("{} songs", p.tracks.len()), FontId::proportional(12.0), th.dim, tw);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ripple(ui, &resp, rect, 20.0, th.accent);
    resp
}

/// Title shown in the UI. "Short titles" strips YouTube video title noise.
fn shown_title(cfg: &Config, t: &Track) -> String {
    if cfg.clean_titles && t.local.is_empty() {
        lyrics::clean_title(&t.title)
    } else {
        t.title.clone()
    }
}

/// First `n` characters of a name, with "…" when it was cut.
fn short_name(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

/// Round Google account picture (falls back to the first letter of the name).
fn account_avatar(ui: &mut egui::Ui, th: Theme, photo: &str, name: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if photo.is_empty() {
        let p = ui.painter();
        p.circle_filled(rect.center(), size / 2.0, th.accent);
        let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
        p.text(rect.center(), Align2::CENTER_CENTER, letter, FontId::proportional(size * 0.46), on_accent(th));
    } else {
        ui.painter().circle_filled(rect.center(), size / 2.0, th.card2);
        cover_image(ui, photo, rect, size / 2.0);
    }
}

fn greeting() -> String {
    let h = engine::local_hour();
    let g = match h {
        5..=11 => "Good morning",
        12..=16 => "Good afternoon",
        17..=21 => "Good evening",
        _ => "Late-night listening",
    };
    g.to_string()
}

/// Material circular progress indicator: a spinning, breathing arc.
fn spin(ui: &mut egui::Ui, th: Theme) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let c = r.center();
    let rad = 7.5_f32;
    let rot = t * 3.2;
    let sweep = 1.9 + 0.9 * (t * 3.2).sin();
    let pts: Vec<Pos2> = (0..=24)
        .map(|k| {
            let a = rot + k as f32 / 24.0 * sweep;
            Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin())
        })
        .collect();
    ui.painter().add(Shape::line(pts, Stroke::new(2.2_f32, th.accent)));
    ui.ctx().request_repaint_after(Duration::from_millis(16));
}

fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn thumb(ui: &egui::Ui, source: &str, rect: Rect, radius: f32) {
    let side = rect.width().max(rect.height());
    let px = side as u32;

    // Local files: just show a placeholder.
    if source.starts_with("local:") {
        ui.painter().rect_filled(rect, radius, ui.visuals().extreme_bg_color);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "FILE", FontId::proportional(11.0), ui.visuals().weak_text_color());
        return;
    }

    // Limusic-style thumbnail handling: rewrite Google image URLs to the size
    // the slot actually renders, and prefer maxresdefault for large i.ytimg
    // video thumbs.
    let url = if source.starts_with("http") {
        // i.ytimg.com video thumbnail: prefer the 1280x720 file for large slots.
        let vid = source
            .strip_prefix("https://i.ytimg.com/vi/")
            .or_else(|| source.strip_prefix("http://i.ytimg.com/vi/"))
            .and_then(|r| r.split('/').next())
            .filter(|id| id.len() == 11);
        if let Some(v) = vid {
            if px >= 720 {
                format!("https://i.ytimg.com/vi/{v}/maxresdefault.jpg")
            } else if px <= 200 {
                format!("https://i.ytimg.com/vi/{v}/mqdefault.jpg")
            } else {
                format!("https://i.ytimg.com/vi/{v}/hqdefault.jpg")
            }
        } else {
            // googleusercontent-style URLs carry the size in the URL; rewrite it.
            rewrite_thumb_size(source, px.max(1))
        }
    } else {
        // Treat as a YouTube video id.
        let variant = if px <= 200 { "mqdefault.jpg" } else if px >= 720 { "maxresdefault.jpg" } else { "hqdefault.jpg" };
        format!("https://i.ytimg.com/vi/{source}/{variant}")
    };

    // Cover the whole slot: centre-crop the source to the slot's aspect ratio so
    // there is no letterboxing, black padding or stretching, regardless of the
    // source image's own aspect ratio.
    let img = egui::Image::new(ImageSource::Uri(url.clone().into()));
    // YouTube's 4:3 thumbnails (hqdefault/sddefault/default) carry black bars
    // above and below the 16:9 frame; crop those out too before covering.
    let uv = if url.contains("hqdefault") || url.contains("sddefault") || url.ends_with("default.jpg") {
        Rect::from_min_max(Pos2::new(0.21875, 0.125), Pos2::new(0.78125, 0.875))
    } else {
        match img.load_for_size(ui.ctx(), rect.size()) {
            Ok(egui::load::TexturePoll::Ready { texture }) => cover_uv(texture.size, rect.size()),
            _ => Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        }
    };
    img.uv(uv).fit_to_exact_size(rect.size()).rounding(radius).paint_at(ui, rect);
}

fn rewrite_thumb_size(url: &str, px: u32) -> String {
    let mut out = String::with_capacity(url.len());
    let b = url.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' && i + 1 < b.len() {
            if b[i + 1] == b'w' && i + 2 < b.len() && b[i + 2].is_ascii_digit() {
                let mut j = i + 2;
                while j < b.len() && b[j].is_ascii_digit() { j += 1; }
                if j < b.len() && b[j] == b'-' && j + 2 < b.len() && b[j + 1] == b'h' && b[j + 2].is_ascii_digit() {
                    let mut k = j + 2;
                    while k < b.len() && b[k].is_ascii_digit() { k += 1; }
                    out.push_str(&format!("=w{px}-h{px}"));
                    i = k;
                    continue;
                }
            } else if b[i + 1] == b's' && i + 2 < b.len() && b[i + 2].is_ascii_digit() {
                let mut j = i + 2;
                while j < b.len() && b[j].is_ascii_digit() { j += 1; }
                out.push_str(&format!("=s{px}"));
                i = j;
                continue;
            }
        }
        out.push(b[i] as char);
        i += 1;
    }
    out
}

/// Round icon button with a Material state layer. `circle` draws a filled accent FAB.
fn icon_btn(ui: &mut egui::Ui, th: Theme, icon: Icon, size: f32, circle: bool, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let c = rect.center();
    let p = ui.painter().clone();
    let fg;
    if circle {
        // Filled accent FAB with elevation, like the Material play button.
        let s = size * (1.0 - 0.05 * press);
        if k > 0.01 || press > 0.01 {
            soft_shadow(&p, Rect::from_center_size(c, Vec2::splat(s - 4.0)), s / 2.0, (90.0 * k.max(press)) as u8, 3.0 + 2.0 * k, 12.0);
        }
        p.circle_filled(c, s / 2.0, lerp_col(th.accent, lerp_col(th.accent, th.text, 0.10), k));
        if k > 0.01 {
            p.circle_filled(c, s / 2.0, Color32::from_white_alpha((24.0 * k) as u8));
        }
        fg = on_accent(th);
    } else {
        let r = size * 0.46;
        if active {
            p.circle_filled(c, r, th.accent.gamma_multiply(0.18));
        } else if k > 0.01 {
            p.circle_filled(c, r, th.text.gamma_multiply(0.08 * k));
        }
        if press > 0.01 {
            p.circle_filled(c, r, th.text.gamma_multiply(0.10 * press));
        }
        fg = if active { th.accent } else { lerp_col(th.dim2, th.text, k) };
    }
    let glyph = icon_char(icon, active);
    p.text(c, Align2::CENTER_CENTER, glyph, icon_font(size * if circle { 0.58 } else { 0.62 }), fg);
    ripple(ui, &resp, rect, size / 2.0, if circle { on_accent(th) } else { th.accent });
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Round icon button for any Material icon code point (arrows, close, delete ...).
pub(crate) fn glyph_btn(ui: &mut egui::Ui, th: Theme, glyph: &str, size: f32, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let c = rect.center();
    let p = ui.painter().clone();
    let r = size * 0.46;
    if active {
        p.circle_filled(c, r, th.accent.gamma_multiply(0.18));
    } else if k > 0.01 {
        p.circle_filled(c, r, th.text.gamma_multiply(0.08 * k));
    }
    if press > 0.01 {
        p.circle_filled(c, r, th.text.gamma_multiply(0.10 * press));
    }
    let fg = if active { th.accent } else { lerp_col(th.dim2, th.text, k) };
    p.text(c, Align2::CENTER_CENTER, glyph, icon_font(size * 0.58), fg);
    ripple(ui, &resp, rect, size / 2.0, th.accent);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Material 3 slider: thick rounded active track, gap around a growing handle, stop dot.
fn bar(ui: &mut egui::Ui, th: Theme, frac: f32, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(24.0), 24.0), Sense::click_and_drag());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered() || resp.dragged());
    let y = rect.center().y;
    let f = frac.clamp(0.0, 1.0);
    let x = rect.left() + rect.width() * f;
    let hr = 5.0 + 3.0 * k;
    let ah = 3.0 + 3.0 * k;
    let p = ui.painter();
    // Inactive track up to the stop dot (a visible step above the surface).
    let idle_track = lerp_col(th.panel, th.text, 0.16);
    let stop_x = rect.right() - 4.0;
    p.rect_filled(
        Rect::from_min_max(Pos2::new(rect.left(), y - 2.0), Pos2::new(stop_x, y + 2.0)),
        2.0,
        idle_track,
    );
    p.circle_filled(Pos2::new(stop_x, y), 2.0, idle_track);
    // Active track, stopping before the handle to leave the M3 gap.
    let gap = hr + 2.0;
    let active_end = (x - gap).max(rect.left());
    if active_end > rect.left() + 0.5 {
        p.rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), y - ah / 2.0), Pos2::new(active_end, y + ah / 2.0)),
            ah / 2.0,
            th.accent,
        );
    }
    if x + gap < stop_x {
        p.rect_filled(
            Rect::from_min_max(Pos2::new(x + gap, y - 2.0), Pos2::new(stop_x, y + 2.0)),
            2.0,
            idle_track,
        );
    }
    // Handle with a soft state layer when hovered.
    if k > 0.01 {
        p.circle_filled(Pos2::new(x, y), hr + 6.0 * k, th.accent.gamma_multiply(0.18 * k));
    }
    p.circle_filled(Pos2::new(x, y), hr, th.accent);
    if k > 0.01 {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Material 3 navigation drawer item: pill indicator, icon and label.
fn nav_item(ui: &mut egui::Ui, th: Theme, icon: Glyph, label: &str, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let ak = anim_bool(ui, resp.id.with("a"), active);
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let p = ui.painter().clone();
    let pill = rect.shrink2(Vec2::new(0.0, 3.0));
    if ak > 0.01 {
        p.rect_filled(pill, 22.0, th.accent.gamma_multiply(0.18 * ak));
    }
    if k > 0.01 || press > 0.01 {
        p.rect_filled(pill, 22.0, th.text.gamma_multiply((0.07 * k + 0.05 * press) * (1.0 - ak)));
    }
    let col = if active { th.accent } else { lerp_col(th.dim2, th.text, k) };
    p.text(
        Pos2::new(rect.left() + 23.0, rect.center().y),
        Align2::CENTER_CENTER,
        glyph_char(icon),
        icon_font(21.0 * (1.0 + 0.06 * ak)),
        col,
    );
    p.text(
        Pos2::new(rect.left() + 44.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        medium_id(13.5),
        if active { th.text } else { lerp_col(th.dim2, th.text, k) },
    );
    ripple(ui, &resp, pill, 22.0, th.accent);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Filled button with a leading Material icon.
pub(crate) fn m3_filled(th: Theme, glyph: &str, label: &str) -> egui::Button<'static> {
    egui::Button::new(icon_text(glyph, label, 14.0, on_accent(th)))
        .fill(th.accent)
        .rounding(20.0)
        .min_size(Vec2::new(0.0, 40.0))
}

/// Tonal button (accent container fill) with a leading icon.
pub(crate) fn m3_tonal(th: Theme, glyph: &str, label: &str) -> egui::Button<'static> {
    egui::Button::new(icon_text(glyph, label, 14.0, th.accent))
        .fill(th.accent.gamma_multiply(0.16))
        .rounding(20.0)
        .min_size(Vec2::new(0.0, 40.0))
}

/// Outlined button with a leading icon.
pub(crate) fn m3_outlined(th: Theme, glyph: &str, label: &str) -> egui::Button<'static> {
    egui::Button::new(icon_text(glyph, label, 14.0, th.text))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0_f32, outline(th)))
        .rounding(20.0)
        .min_size(Vec2::new(0.0, 40.0))
}

/// Material 3 filter chip / assist chip with an optional leading icon and animated fill.
pub(crate) fn chip(ui: &mut egui::Ui, th: Theme, _glyph: &str, label: &str, active: bool) -> egui::Response {
    // Clean text-only capsule: no icon, regular weight label, compact size.
    let size = 12.0_f32;
    let pad = 12.0_f32;
    let h = 28.0_f32;
    let font = FontId::proportional(size);
    let tw = ui.fonts(|f| f.layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).rect.width());
    let w = pad * 2.0 + tw;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let ak = anim_bool(ui, resp.id.with("a"), active);
    let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
    let p = ui.painter().clone();
    let fill = lerp_col(lerp_col(th.card, th.card2, k), th.accent, ak);
    p.rect_filled(rect, h / 2.0, fill);
    if ak < 0.99 {
        p.rect_stroke(rect, h / 2.0, Stroke::new(1.0_f32, lerp_col(lerp_col(outline(th), th.text, 0.10 * k), th.accent, ak)));
    }
    if press > 0.01 {
        p.rect_filled(rect, h / 2.0, th.text.gamma_multiply(0.06 * press * (1.0 - ak)));
    }
    let col = lerp_col(lerp_col(th.dim2, th.text, k), on_accent(th), ak);
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, col);
    ripple(ui, &resp, rect, h / 2.0, th.accent);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Material 3 switch (used by Settings): animated track and thumb.
pub(crate) fn m3_switch(ui: &mut egui::Ui, th: Theme, on: &mut bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(52.0, 32.0), Sense::click());
    let k = ui.ctx().animate_bool_with_time_and_easing(resp.id.with("k"), *on, 0.20, ease_out);
    let hov = anim_bool(ui, resp.id.with("h"), resp.hovered());
    let p = ui.painter().clone();
    let track = Rect::from_center_size(rect.center(), Vec2::new(52.0, 32.0));
    let fill = lerp_col(th.card2, th.accent, k);
    p.rect_filled(track, 16.0, fill);
    if k < 0.99 {
        p.rect_stroke(track, 16.0, Stroke::new(2.0_f32, lerp_col(outline(th), th.accent, k)));
    }
    if hov > 0.01 {
        p.circle_filled(rect.center(), 20.0, th.accent.gamma_multiply(0.12 * hov));
    }
    let r = 8.0 + 4.0 * k;
    let cx = track.left() + 16.0 + (track.width() - 32.0) * k;
    let thumb_col = lerp_col(th.dim2, on_accent(th), k);
    p.circle_filled(Pos2::new(cx, rect.center().y), r, thumb_col);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Back button used by detail pages: M3 tonal pill with an arrow icon.
pub(crate) fn back_button(ui: &mut egui::Ui, th: Theme) -> egui::Response {
    ui.add(m3_tonal(th, ic::BACK, "Back").min_size(Vec2::new(0.0, 36.0)))
}

/// "Now playing" equalizer mark: three animated bars.
pub(crate) fn eq_mark(ui: &mut egui::Ui, th: Theme, playing: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(18.0, 16.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();
    for (i, dx) in [-5.0f32, 0.0, 5.0].iter().enumerate() {
        let ph = t * 6.0 + i as f32 * 1.3;
        let h = if playing { 5.0 + 8.0 * (0.5 + 0.5 * ph.sin()) } else { 5.0 + 3.0 * i as f32 };
        let r = Rect::from_center_size(Pos2::new(rect.center().x + dx, rect.center().y), Vec2::new(3.0, h));
        p.rect_filled(r, 1.5, th.accent);
    }
}

/// Load system fonts as fallbacks for scripts egui's built-in font lacks
/// (Bengali, Gurmukhi, Gujarati, Odia, Sinhala, Tamil, Devanagari, Telugu,
/// Kannada, Malayalam, Arabic, Thai, CJK ...). Looks in several common
/// distro locations and also asks fontconfig, so it works on Arch, Debian/Ubuntu,
/// Fedora, etc.
fn setup_fonts(ctx: &egui::Context) {
    use std::path::{Path, PathBuf};
    let mut fonts = FontDefinitions::default();

    let mut dirs: Vec<&str> = vec![
        "/usr/share/fonts/noto",
        "/usr/share/fonts/truetype/noto",
        "/usr/share/fonts/opentype/noto",
        "/usr/share/fonts/noto-cjk",
        "/usr/share/fonts/google-noto",
        "/usr/share/fonts/google-noto-vf",
        "/usr/share/fonts/google-noto-cjk",
        "/usr/share/fonts/truetype/lohit",
        "/usr/share/fonts/truetype/freefont",
        "/usr/share/fonts/TTF",
        "/usr/share/fonts/truetype",
        "/usr/share/fonts/opentype",
    ];
    // Windows ships fonts for the Indic, Arabic, Thai and CJK scripts.
    if cfg!(windows) {
        dirs.push(r"C:\Windows\Fonts");
    }
    // File-name stems, in priority order. Bengali first. (The heavy CJK
    // fallbacks are discovered below but only loaded when needed.)
    let stems = [
        "NotoSansBengali", "NotoSansBengaliUI",
        // Windows: Devanagari, Bengali, Tamil, Telugu, Kannada, Malayalam,
        // Gujarati, Gurmukhi, Odia and Sinhala.
        "Nirmala",
        "LeelawUI", "LeelaUIb", // Windows: Thai
        "tahoma", "arial", // Windows: Arabic, Hebrew, Thai, Greek, Cyrillic
        "NotoSansDevanagari", "NotoSansTamil", "NotoSansTelugu", "NotoSansKannada",
        "NotoSansMalayalam", "NotoSansGujarati", "NotoSansGurmukhi", "NotoSansOriya",
        "NotoSansSinhala", "NotoSansArabic", "NotoSansThai",
    ];
    let mut found: Vec<PathBuf> = Vec::new();
    let push = |p: PathBuf, found: &mut Vec<PathBuf>| {
        if p.is_file() && !found.contains(&p) {
            found.push(p);
        }
    };
    for stem in stems {
        for &d in &dirs {
            for ext in ["-Regular.ttf", "-Regular.otf", "[wdth,wght].ttf", "-VF.ttf", ".ttf", ".ttc", "-Regular.ttc"] {
                push(Path::new(d).join(format!("{stem}{ext}")), &mut found);
            }
        }
    }
    // Fontconfig lookups cover fonts in unusual locations or with other names.
    // The Indic / Arabic / Thai fallbacks together are only ~2 MB, so they stay
    // part of the startup set; the ~19 MB CJK .ttc is discovered here but kept
    // for lazy loading (CJK_FONT_FILES), see `font_cjk_needed` / `load_cjk_fonts`.
    let mut cjk: Vec<PathBuf> = Vec::new();
    let push_cjk = |p: PathBuf, cjk: &mut Vec<PathBuf>| {
        if p.is_file() && !cjk.contains(&p) {
            cjk.push(p);
        }
    };
    for stem in ["NotoSansCJK-Regular", "NotoSansCJKjp-Regular"] {
        for &d in &dirs {
            for ext in ["-Regular.ttc", ".ttc", ".ttf", ".otf", "-Regular.otf"] {
                push_cjk(Path::new(d).join(format!("{stem}{ext}")), &mut cjk);
            }
        }
    }
    // Windows CJK fonts: Chinese, Japanese and Korean. Loaded lazily like Noto CJK.
    if cfg!(windows) {
        for file in ["msyh.ttc", "YuGothR.ttc", "malgun.ttf"] {
            push_cjk(Path::new(r"C:\Windows\Fonts").join(file), &mut cjk);
        }
    }
    // Fontconfig is Linux-only; Windows uses the system font folder above.
    if cfg!(not(windows)) {
        for query in [
            ":lang=bn", ":lang=hi", ":lang=ta", ":lang=te", ":lang=kn", ":lang=ml",
            ":lang=gu", ":lang=pa", ":lang=or", ":lang=si", ":lang=ar", ":lang=th",
        ] {
            if let Ok(out) = std::process::Command::new("fc-match")
                .args(["-f", "%{file}", query])
                .output()
            {
                if out.status.success() {
                    let f = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !f.is_empty() {
                        push(PathBuf::from(f), &mut found);
                    }
                }
            }
        }
        // A CJK font for the lazy loader, even when the stems above did not match.
        if let Ok(out) = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", ":lang=ja"])
            .output()
        {
            if out.status.success() {
                let f = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !f.is_empty() {
                    push_cjk(PathBuf::from(f), &mut cjk);
                }
            }
        }
    }
    let _ = CJK_FONT_FILES.set(cjk.iter().map(|p| p.to_string_lossy().to_string()).collect());

    for (i, p) in found.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(p) {
            let name = format!("sysfont{i}");
            fonts.font_data.insert(name.clone(), FontData::from_owned(bytes));
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                if let Some(f) = fonts.families.get_mut(&fam) {
                    f.push(name.clone());
                }
            }
        }
    }
    // Material You typography: bundled Noto Sans Regular / Medium / Bold.
    // Regular replaces egui's thin default for body text; Medium is used for
    // labels and controls; Bold for headings and titles.
    fonts.font_data.insert(M3_SANS.to_owned(), FontData::from_static(include_bytes!("../assets/fonts/NotoSans-Regular.ttf")));
    fonts.font_data.insert(M3_MEDIUM.to_owned(), FontData::from_static(include_bytes!("../assets/fonts/NotoSans-Medium.ttf")));
    fonts.font_data.insert(M3_BOLD.to_owned(), FontData::from_static(include_bytes!("../assets/fonts/NotoSans-Bold.ttf")));
    if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
        f.insert(0, M3_SANS.to_owned());
    }
    let tail: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let fallback: Vec<String> = tail.iter().filter(|n| n.as_str() != M3_SANS).cloned().collect();
    for (fam, name) in [(M3_MEDIUM, "m3-medium-src"), (M3_BOLD, "m3-bold-src")] {
        let file: &'static [u8] = if fam == M3_MEDIUM {
            include_bytes!("../assets/fonts/NotoSans-Medium.ttf")
        } else {
            include_bytes!("../assets/fonts/NotoSans-Bold.ttf")
        };
        fonts.font_data.insert(name.to_owned(), FontData::from_static(file));
        let mut list = vec![name.to_owned()];
        list.extend(fallback.iter().cloned());
        fonts.families.insert(FontFamily::Name(fam.into()), list);
    }
    // Serif display family kept as an optional extra (Noto Serif on most distros).
    // Missing glyphs fall through to the default proportional family.
    for (fam, candidates) in [
        ("rustym-serif", ["NotoSerif-Regular", "NotoSerif-Medium", "DejaVuSerif", "LiberationSerif-Regular", "FreeSerif"].as_slice()),
        ("rustym-serif-italic", ["NotoSerif-Italic", "DejaVuSerif-Italic", "LiberationSerif-Italic"].as_slice()),
    ] {
        let mut loaded: Vec<String> = Vec::new();
        for stem in candidates {
            for d in dirs.iter().chain(["/usr/share/fonts/dejavu", "/usr/share/fonts/truetype/dejavu", "/usr/share/fonts/truetype/liberation"].iter()) {
                let p = Path::new(d).join(format!("{stem}.ttf"));
                if p.is_file() {
                    if let Ok(bytes) = std::fs::read(&p) {
                        let name = format!("{stem}-display");
                        fonts.font_data.insert(name.clone(), FontData::from_owned(bytes));
                        loaded.push(name);
                        break;
                    }
                }
            }
            if !loaded.is_empty() {
                break;
            }
        }
        if !loaded.is_empty() {
            let mut list = loaded;
            list.extend(tail.iter().cloned());
            fonts.families.insert(FontFamily::Name(fam.into()), list);
        }
    }
    // Last-resort fallback bundled in the binary, so Bengali always renders even when
    // no system Bengali font is installed. System fonts above take priority.
    fonts.font_data.insert(
        "bundled-bengali".to_owned(),
        FontData::from_static(include_bytes!("../assets/fonts/FreeSans-Bengali-subset.ttf")),
    );
    for fam in [
        FontFamily::Proportional,
        FontFamily::Monospace,
        FontFamily::Name(M3_MEDIUM.into()),
        FontFamily::Name(M3_BOLD.into()),
    ] {
        if let Some(f) = fonts.families.get_mut(&fam) {
            f.push("bundled-bengali".to_owned());
        }
    }
    // Material You icon font (bundled, Apache 2.0): a private-use glyph set mapped by code point.
    fonts.font_data.insert(
        M3_ICONS.to_owned(),
        FontData::from_static(include_bytes!("../assets/fonts/MaterialIconsRound-Regular.otf")),
    );
    fonts
        .families
        .insert(FontFamily::Name(M3_ICONS.into()), vec![M3_ICONS.to_owned()]);
    eprintln!("[rustym] fonts: {} system fallback fonts loaded: {:?}", found.len(), found);
    let _ = BASE_FONTS.set(fonts.clone());
    ctx.set_fonts(fonts);
}

/// CJK codepoints that need the heavy NotoSansCJK fallback. That .ttc is
/// ~19 MB, so it is only loaded once CJK characters actually appear in the
/// displayed text (titles, artists, lyrics, account names…).
fn font_cjk_needed(s: &str) -> bool {
    s.chars().any(|c| {
        let u = c as u32;
        (0x2E80..=0x9FFF).contains(&u) // CJK radicals, kana, ideographs
            || (0xAC00..=0xD7AF).contains(&u) // Hangul syllables
            || (0xF900..=0xFAFF).contains(&u) // CJK compatibility ideographs
            || (0xFF00..=0xFFEF).contains(&u) // fullwidth forms (＋, 　, …)
    })
}

static CJK_FONT_FILES: OnceLock<Vec<String>> = OnceLock::new();
static CJK_FONTS_LOADED: AtomicBool = AtomicBool::new(false);
/// Font definitions without the heavy CJK fallbacks (the startup set).
static BASE_FONTS: OnceLock<FontDefinitions> = OnceLock::new();

/// Registers the discovered CJK fallback fonts (once). Rebuilding the font
/// definitions is safe any time; egui just rebuilds its glyph atlas.
fn load_cjk_fonts(ctx: &egui::Context) {
    use std::path::Path;
    if CJK_FONTS_LOADED.swap(true, SeqCst) {
        return;
    }
    let Some(paths) = CJK_FONT_FILES.get() else { return };
    let Some(base) = BASE_FONTS.get() else { return };
    let mut fonts = base.clone();
    for (i, p) in paths.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(Path::new(p)) {
            let name = format!("sysfont-cjk-{i}");
            fonts.font_data.insert(name.clone(), FontData::from_owned(bytes));
            for fam in [
                FontFamily::Proportional,
                FontFamily::Monospace,
                FontFamily::Name(M3_MEDIUM.into()),
                FontFamily::Name(M3_BOLD.into()),
            ] {
                if let Some(f) = fonts.families.get_mut(&fam) {
                    f.push(name.clone());
                }
            }
        }
    }
    ctx.set_fonts(fonts);
    log(0, "fonts", "CJK fallback fonts loaded");
}

fn fake_levels(t: f32) -> Vec<f32> {
    (0..BANDS)
        .map(|i| {
            let x = i as f32;
            let v = 0.38 + 0.34 * (t * 2.3 + x * 0.35).sin() * (t * 1.4 + x * 0.12).sin();
            (v * (1.0 - x / BANDS as f32 * 0.5)).clamp(0.04, 1.0)
        })
        .collect()
}

fn draw_viz(ui: &mut egui::Ui, th: Theme, lv: &[f32], style: usize, size: Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter_at(rect);
    // Paused / silent: show a calm, dim idle wave instead of flat accent dots.
    let t = ui.input(|i| i.time) as f32;
    let idle = lv.is_empty() || (lv.iter().sum::<f32>() / lv.len() as f32) < 0.04;
    let idle_v: Vec<f32> = if idle {
        (0..lv.len().max(1))
            .map(|i| {
                let ph = t * 1.5 + i as f32 * 0.24;
                0.18 + 0.16 * (0.5 + 0.5 * ph.sin()) + 0.07 * (0.5 + 0.5 * (t * 2.2 + i as f32 * 0.38).sin())
            })
            .collect()
    } else {
        Vec::new()
    };
    let lv: &[f32] = if idle { &idle_v } else { lv };
    let n = lv.len();
    let col = |v: f32| {
        if idle {
            th.text.gamma_multiply(0.10 + 0.16 * v)
        } else {
            th.accent.gamma_multiply(0.45 + 0.55 * v)
        }
    };
    match style {
        0 => {
            let gap = 4.0;
            let bw = ((rect.width() - gap * (n as f32 - 1.0)) / n as f32).max(1.0);
            for (i, &v) in lv.iter().enumerate() {
                let h = (v * rect.height()).max(4.0);
                let x = rect.left() + i as f32 * (bw + gap);
                let r = Rect::from_min_max(Pos2::new(x, rect.bottom() - h), Pos2::new(x + bw, rect.bottom()));
                p.rect_filled(r, bw / 2.0, col(v));
            }
        }
        1 => {
            let gap = 4.0;
            let bw = ((rect.width() - gap * (n as f32 - 1.0)) / n as f32).max(1.0);
            let mid = rect.center().y;
            for (i, &v) in lv.iter().enumerate() {
                let h = (v * rect.height() * 0.5).max(3.0);
                let x = rect.left() + i as f32 * (bw + gap);
                let r = Rect::from_min_max(Pos2::new(x, mid - h), Pos2::new(x + bw, mid + h));
                p.rect_filled(r, bw / 2.0, col(v));
            }
        }
        _ => {
            let c = rect.center();
            let m = rect.height().min(rect.width());
            let r0 = m * 0.22;
            let rmax = m * 0.5 - 4.0;
            let spokes = 96usize;
            for i in 0..spokes {
                let k = if i < 48 { i } else { 95 - i };
                let v = lv[(k * n / 48).min(n - 1)];
                let a = i as f32 / spokes as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let (s, co) = a.sin_cos();
                let r1 = r0 + 4.0 + v * (rmax - r0);
                p.line_segment(
                    [Pos2::new(c.x + co * r0, c.y + s * r0), Pos2::new(c.x + co * r1, c.y + s * r1)],
                    Stroke::new(4.0_f32, col(v)),
                );
            }
            p.circle_stroke(c, r0 - 3.0, Stroke::new(2.0_f32, th.card2));
        }
    }
    if idle {
        ui.ctx().request_repaint_after(Duration::from_millis(70));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// One song row. Left click plays, "+" adds to a playlist, right click opens the song menu.
#[allow(clippy::too_many_arguments)]
fn track_row(
    ui: &mut egui::Ui,
    th: Theme,
    t: &Track,
    i: usize,
    salt: &str,
    clean: bool,
    cur: Option<&str>,
    removable: bool,
    liked: &HashSet<String>,
    act: &mut Option<Act>,
) {
    let row_h = 64.0;
    let title = if clean && t.local.is_empty() { lyrics::clean_title(&t.title) } else { t.title.clone() };
    ui.push_id((salt, i), |ui| {
        let playing = cur == Some(t.id.as_str());
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
        let hovered = resp.hovered();
        let k = anim_bool(ui, resp.id.with("h"), hovered);
        let press = anim_bool(ui, resp.id.with("p"), resp.is_pointer_button_down_on());
        let p = ui.painter().clone();
        let shape = rect.shrink2(Vec2::new(0.0, 2.0));
        if playing {
            p.rect_filled(shape, 18.0, th.accent.gamma_multiply(0.14));
        } else if k > 0.01 {
            p.rect_filled(shape, 18.0, th.card.gamma_multiply(k));
        }
        if press > 0.01 {
            p.rect_filled(shape, 18.0, th.text.gamma_multiply(0.05 * press));
        }
        let img = Rect::from_min_size(shape.min + Vec2::new(10.0, 8.0), Vec2::splat(48.0));
        thumb(ui, t.thumb_src(), img, 14.0);
        let tx = img.right() + 14.0;
        let clip = Rect::from_min_max(Pos2::new(tx, rect.top()), Pos2::new(rect.right() - 150.0, rect.bottom()));
        let pc = p.with_clip_rect(clip);
        pc.text(
            Pos2::new(tx, rect.center().y - 10.0),
            Align2::LEFT_CENTER,
            &title,
            medium_id(15.0),
            if playing { th.accent } else { th.text },
        );
        let sub = if t.album.is_empty() { t.artist.clone() } else { format!("{} · {}", t.artist, t.album) };
        pc.text(Pos2::new(tx, rect.center().y + 11.0), Align2::LEFT_CENTER, sub, FontId::proportional(13.0), th.dim);
        if let Some(d) = t.dur {
            p.text(Pos2::new(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, fmt_time(d), FontId::proportional(12.5), th.dim);
        }
        if playing {
            let c = Pos2::new(rect.right() - 132.0, rect.center().y);
            let t0 = ui.input(|i| i.time) as f32;
            for (bi, dx) in [-4.0f32, 0.0, 4.0].iter().enumerate() {
                let ph = t0 * 6.0 + bi as f32 * 1.3;
                let h = 5.0 + 9.0 * (0.5 + 0.5 * ph.sin());
                p.rect_filled(
                    Rect::from_center_size(Pos2::new(c.x + dx, c.y), Vec2::new(3.0, h)),
                    1.5,
                    th.accent,
                );
            }
        }
        // + (add to playlist) or x (remove) button, as a tonal circle button.
        let bc = Pos2::new(rect.right() - 74.0, rect.center().y);
        let br = Rect::from_center_size(bc, Vec2::splat(36.0));
        let bresp = ui.interact(br, ui.make_persistent_id(("rowbtn", i)), Sense::click());
        let bk = anim_bool(ui, bresp.id.with("hb"), bresp.hovered());
        let p = ui.painter().clone();
        if bk > 0.01 || bresp.hovered() {
            p.circle_filled(bc, 16.0, th.accent.gamma_multiply(0.16 * bk.max(0.5)));
        }
        let col = if bresp.hovered() { th.accent } else { lerp_col(th.dim, th.dim2, k) };
        p.text(
            bc,
            Align2::CENTER_CENTER,
            if removable { ic::CLOSE } else { ic::ADD },
            icon_font(20.0),
            col,
        );
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if bresp.clicked() {
            *act = Some(if removable { Act::Remove(i) } else { Act::Add(i) });
        } else if resp.clicked() {
            *act = Some(Act::Play(i));
        }
        ripple(ui, &resp, shape, 18.0, th.accent);
        let is_liked = liked.contains(&t.id);
        let local = !t.local.is_empty();
        resp.context_menu(|ui| {
            if ui.button("Play next").clicked() {
                *act = Some(Act::PlayNext(i));
                ui.close_menu();
            }
            if ui.button("Add to queue").clicked() {
                *act = Some(Act::Enqueue(i));
                ui.close_menu();
            }
            if ui.button("Add to playlist…").clicked() {
                *act = Some(Act::Add(i));
                ui.close_menu();
            }
            if !local {
                if ui.button(if is_liked { "Unlike" } else { "Like" }).clicked() {
                    *act = Some(Act::Like(i));
                    ui.close_menu();
                }
                if ui.button("Start radio").clicked() {
                    *act = Some(Act::Radio(i));
                    ui.close_menu();
                }
                if !t.artist_id.is_empty() && ui.button("Go to artist").clicked() {
                    *act = Some(Act::ToArtist(i));
                    ui.close_menu();
                }
                if !t.album_id.is_empty() && ui.button("Go to album").clicked() {
                    *act = Some(Act::ToAlbum(i));
                    ui.close_menu();
                }
            }
            if removable && ui.button("Remove from this playlist").clicked() {
                *act = Some(Act::Remove(i));
                ui.close_menu();
            }
        });
    });
}

fn draw_tracks(ui: &mut egui::Ui, th: Theme, tracks: &[Track], cur: Option<&str>, removable: bool, liked: &HashSet<String>, clean_titles: bool) -> Option<Act> {
    let row_h = 64.0;
    let mut act: Option<Act> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, row_h, tracks.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for i in range {
                track_row(ui, th, &tracks[i], i, "tr", clean_titles, cur, removable, liked, &mut act);
            }
        });
    act
}

// Windows: a small launcher in the user's Startup folder.
#[cfg(windows)]
fn set_desktop_autostart(enabled: bool) -> std::io::Result<()> {
    let dir = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "APPDATA is not set"))?
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Startup");
    let file = dir.join("rustym.cmd");
    if enabled {
        std::fs::create_dir_all(&dir)?;
        let exe = std::env::current_exe()?;
        std::fs::write(
            file,
            format!("@echo off\r\nstart \"\" \"{}\"\r\n", exe.to_string_lossy()),
        )?;
    } else if file.exists() {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

// Create/remove a standard XDG autostart entry for Linux desktop sessions.
#[cfg(not(windows))]
fn set_desktop_autostart(enabled: bool) -> std::io::Result<()> {
    let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(v) => std::path::PathBuf::from(v),
        None => std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join(".config"))
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "HOME is not set"))?,
    };
    let dir = base.join("autostart");
    let file = dir.join("rustym.desktop");
    if enabled {
        std::fs::create_dir_all(&dir)?;
        let exe = std::env::current_exe()?;
        let escaped = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        // X-GNOME / X-KDE / X-MATE keys make the entry honoured by every common desktop.
        std::fs::write(
            file,
            format!(
                "[Desktop Entry]\nType=Application\nName=Rustym\nComment=Ad-free YouTube Music\nExec=\"{escaped}\" --show\nIcon=rustym\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-KDE-autostart-after=panel\nX-MATE-Autostart-enabled=true\n"
            ),
        )?;
    } else if file.exists() {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

// ---------------- app ----------------

struct Rustym {
    cfg: Config,
    theme: Theme,
    cmd: Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
    viz: Option<Arc<Mutex<VizData>>>,
    snap: Shared,
    query: String,
    label: String,
    status: String,
    view: View,
    tracks: Vec<Track>,
    loading: bool,
    login_waiting: bool,
    login_msg: String,
    login_cancel: Arc<AtomicBool>,
    req: u64,
    trending: Vec<Track>,
    trending_loading: bool,
    trending_err: String,
    mix_cache: HashMap<usize, Vec<Track>>,
    remote: Vec<RemotePl>,
    remote_loading: bool,
    remote_err: String,
    remote_cache: HashMap<String, Vec<Track>>,
    greeting: String,
    drag: Option<f32>,
    focus_once: bool,
    new_pl: String,
    adding: Option<Track>,
    disp: Vec<f32>,
    t0: Instant,
    /// Bounded decoded-image cache (see imgcache.rs).
    img: std::sync::Arc<imgcache::BoundedImageLoader>,
    /// Last time the image-cache janitor ran.
    img_t: Instant,
    /// Cached logs page snapshot (avoids cloning the log vec every frame).
    logs_cache: (Instant, std::sync::Arc<Vec<LogEntry>>),
    msg_tx: Sender<Msg>,
    msg_rx: Receiver<Msg>,
    // ---- v0.4 ----
    shelves: Vec<ytm::Shelf>,
    home_loading: bool,
    sres: ytm::SearchOut,
    sfilter: usize,
    suggestions: Vec<String>,
    sug_req: u64,
    sug_dirty: bool,
    sug_t: Instant,
    show_sug: bool,
    sug_sel: Option<usize>,
    sug_loading: bool,
    detail: Option<ytm::Detail>,
    detail_kind: ytm::Kind,
    detail_id: String,
    back: Vec<View>,
    lib_albums: Vec<ytm::Card>,
    lib_artists: Vec<ytm::Card>,
    lib_loading: bool,
    lib_err: String,
    history: Vec<(String, Vec<Track>)>,
    hist_loading: bool,
    hist_err: String,
    hist_local: bool,
    lyrics_for: String,
    lyrics: Option<lyrics::Lyrics>,
    lyrics_loading: bool,
    lyrics_err: String,
    lyric_cur: Option<usize>,
    liked_ids: HashSet<String>,
    toast: Option<(String, Instant)>,
    local_tracks: Vec<Track>,
    local_input: String,
    /// Settings > Dependencies: detected versions + paths of the runtime deps.
    deps_info: Vec<engine::DepRow>,
    deps_loaded: bool,
    deps_busy: bool,
    deps_report: String,
    show_queue: bool,
    fx_open: bool,
    help_open: bool,
    open_detail_later: Option<(ytm::Kind, String)>,
    /// Whether lyrics are enabled in Now Playing; remains on as the queue advances.
    lyrics_enabled: bool,
    /// Whether the Now Playing right pane shows the vinyl player (a ring button toggles it).
    vinyl_open: bool,
    /// Spotify playlist link typed into the import box.
    spotify_url: String,
    /// Last time listening stats were re-read from disk (the background process writes them).
    store_t: Instant,
    tray_ok: bool,
    tray_checked: Instant,
    last_current_id: String,
    /// Set when the track changes or text is typed: run the lazy CJK font check.
    cjk_check: bool,
    /// Page transition (Material motion): last view drawn and the flip state.
    last_view: View,
    page_started: f64,
}

impl Rustym {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = Config::load();
        let theme = THEMES[cfg.theme.min(THEMES.len() - 1)];
        egui_extras::install_image_loaders(&cc.egui_ctx);
        // Our bounded loader is tried first for decoded images (LRU + size-aware
        // decode); egui_extras' loader stays installed as the fallback/bytes fetcher.
        let img = imgcache::BoundedImageLoader::install(&cc.egui_ctx);
        setup_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, &theme);
        cc.egui_ctx.set_zoom_factor((cfg.ui_scale / 100.0).clamp(0.80, 1.25));

        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = cc.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    engine::set_hwnd(w.hwnd.get() as *mut std::ffi::c_void);
                }
            }
        }

        let c2 = cc.egui_ctx.clone();
        let repaint: Repaint = Arc::new(move || c2.request_repaint());
        // This is the window process. The engine, tray icon and media keys live in the background
        // process; the window just talks to it, so closing the window never interrupts playback.
        let (cmd, shared) = connect_backend(repaint.clone());
        // Only capture audio (parec) when the visualiser is actually shown.
        let viz = if cfg.show_visualiser { Some(spawn_viz()) } else { None };

        let (msg_tx, msg_rx) = channel();
        let trending = cfg.trending.clone();
        let remote = cfg.remote.clone();
        let signed = cfg.signed_in;
        let auto_show_lyrics = cfg.auto_show_lyrics;
        let mut app = Rustym {
            cfg,
            theme,
            cmd,
            shared,
            viz,
            img,
            img_t: Instant::now(),
            logs_cache: (Instant::now(), Arc::new(Vec::new())),
            snap: Shared::default(),
            query: String::new(),
            label: "Home".into(),
            status: String::new(),
            view: View::Home,
            tracks: vec![],
            loading: false,
            login_waiting: false,
            login_msg: String::new(),
            login_cancel: Arc::new(AtomicBool::new(false)),
            req: 0,
            trending,
            trending_loading: false,
            trending_err: String::new(),
            mix_cache: HashMap::new(),
            remote,
            remote_loading: false,
            remote_err: String::new(),
            remote_cache: HashMap::new(),
            greeting: greeting(),
            drag: None,
            focus_once: false,
            new_pl: String::new(),
            adding: None,
            disp: vec![0.0; BANDS],
            t0: Instant::now(),
            msg_tx,
            msg_rx,
            shelves: vec![],
            home_loading: false,
            sres: ytm::SearchOut::default(),
            sfilter: 0,
            suggestions: vec![],
            sug_req: 0,
            sug_dirty: false,
            sug_t: Instant::now(),
            show_sug: false,
            sug_sel: None,
            sug_loading: false,
            detail: None,
            detail_kind: ytm::Kind::Album,
            detail_id: String::new(),
            back: vec![],
            lib_albums: vec![],
            lib_artists: vec![],
            lib_loading: false,
            lib_err: String::new(),
            history: vec![],
            hist_loading: false,
            hist_err: String::new(),
            hist_local: false,
            lyrics_for: String::new(),
            lyrics: None,
            lyrics_loading: false,
            lyrics_err: String::new(),
            lyric_cur: None,
            // saved liked songs make the Like buttons right before the network answers
            liked_ids: if signed { liked_cache_load().into_iter().map(|t| t.id).collect() } else { HashSet::new() },
            toast: None,
            local_tracks: vec![],
            local_input: String::new(),
            deps_info: vec![],
            deps_loaded: false,
            deps_busy: false,
            deps_report: String::new(),
            show_queue: false,
            fx_open: false,
            help_open: false,
            open_detail_later: None,
            lyrics_enabled: auto_show_lyrics,
            store_t: Instant::now().checked_sub(Duration::from_secs(10)).unwrap_or_else(Instant::now),
            vinyl_open: false,
            spotify_url: String::new(),
            tray_ok: true,
            tray_checked: Instant::now(),
            last_current_id: String::new(),
            cjk_check: true,
            last_view: View::Home,
            page_started: 0.0,
        };
        let _ = app.cmd.send(Cmd::Shuffle(app.cfg.shuffle));
        let _ = app.cmd.send(Cmd::SetRepeat(app.cfg.repeat));
        let _ = app.cmd.send(Cmd::Autoplay(app.cfg.autoplay));
        let _ = app.cmd.send(Cmd::SetFx(app.cfg.fx.clone()));
        // Restore the preferred start page from Settings.
        match app.cfg.start_view {
            1 => {
                app.view = View::Search;
                app.label = "Search".into();
                app.focus_once = true;
            }
            2 => {
                app.view = View::Liked;
                app.label = "Liked songs".into();
                app.load_liked(&cc.egui_ctx);
            }
            _ => {}
        }
        app.fetch_home(&cc.egui_ctx);
        if signed {
            app.fetch_liked_ids(&cc.egui_ctx);
            app.fetch_account(&cc.egui_ctx);
        }
        app.fetch_trending(&cc.egui_ctx);
        if signed {
            app.fetch_remote(&cc.egui_ctx);
        }
        app
    }

    // ----- actions -----

    fn fetch_trending(&mut self, ctx: &egui::Context) {
        if self.trending_loading {
            return;
        }
        self.trending_loading = true;
        self.trending_err.clear();
        let tx = self.msg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let args: Vec<String> = vec![
                "--flat-playlist".into(),
                "--dump-json".into(),
                "--no-warnings".into(),
                "ytsearch16:top songs this week official audio".into(),
            ];
            let native = ytm::search("top songs this week", 1).map(|o| o.songs);
            let m = match native.or_else(|_| run_ytdlp(args)) {
                Ok(t) => Msg::Trending(t),
                Err(e) => Msg::TrendingErr(e),
            };
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    fn fetch_remote(&mut self, ctx: &egui::Context) {
        if self.remote_loading || !self.cfg.signed_in {
            return;
        }
        self.remote_loading = true;
        self.remote_err.clear();
        let auth = auth_args(&self.cfg);
        let mk = |url: &str| -> Vec<String> {
            let mut a = auth.clone();
            a.extend(["--flat-playlist", "--dump-json", "--no-warnings", "--socket-timeout", "15", url].map(String::from));
            a
        };
        let chains = vec![
            mk("https://www.youtube.com/feed/playlists"),
            mk("https://www.youtube.com/feed/library"),
        ];
        let tx = self.msg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let m = match api_playlists().or_else(|e1| run_playlists(chains).map_err(|e2| format!("{e1} | yt-dlp: {e2}"))) {
                Ok(v) => Msg::Remote(v),
                Err(e) => Msg::RemoteErr(e),
            };
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    fn open_remote(&mut self, ctx: &egui::Context, i: usize) {
        let Some(r) = self.remote.get(i).cloned() else { return };
        self.view = View::Remote(i);
        self.status.clear();
        self.req += 1;
        self.loading = false;
        self.label = r.title.clone();
        if let Some(t) = self.remote_cache.get(&r.id) {
            self.tracks = t.clone();
            return;
        }
        self.tracks.clear();
        let mut args = auth_args(&self.cfg);
        args.extend(
            [
                "--flat-playlist",
                "--dump-json",
                "--no-warnings",
                "--playlist-end",
                "300",
                "--socket-timeout",
                "15",
            ]
            .map(String::from),
        );
        args.push(format!("https://www.youtube.com/playlist?list={}", r.id));
        self.start_api(ctx, r.title, "playlist", r.id, vec![args]);
    }

    fn record_recent(&mut self, t: Track) {
        self.cfg.recent.retain(|x| x.id != t.id);
        self.cfg.recent.insert(0, t);
        self.cfg.recent.truncate(12);
        self.cfg.save();
    }

    fn open_mix(&mut self, ctx: &egui::Context, i: usize) {
        let m = &MIXES[i];
        self.view = View::Mix(i);
        self.status.clear();
        self.req += 1;
        self.loading = false;
        self.label = m.title.to_string();
        if let Some(t) = self.mix_cache.get(&i) {
            self.tracks = t.clone();
            return;
        }
        self.tracks.clear();
        self.start_query(ctx, m.title.to_string(), m.query.to_string());
    }

    fn sign_out(&mut self) {
        self.cfg.signed_in = false;
        self.cfg.account_name.clear();
        self.cfg.account_photo.clear();
        forget_login();
        self.remote.clear();
        self.cfg.remote.clear();
        self.remote_cache.clear();
        liked_cache_clear();
        self.liked_ids.clear();
        self.cfg.save();
        if self.view == View::Liked {
            self.tracks.clear();
        }
    }

    fn cancel_login(&mut self) {
        self.login_cancel.store(true, SeqCst);
        self.login_waiting = false;
    }

    fn use_cookie_file(&mut self, ctx: &egui::Context) {
        if self.login_waiting {
            return;
        }
        self.login_waiting = true;
        self.login_msg.clear();
        let tx = self.msg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let m = match check_cookie_file() {
                Ok(()) => Msg::LoginOk(None),
                Err(e) => Msg::LoginFail(e),
            };
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    /// Fetches tracks from the YouTube Music API, falling back to yt-dlp (`chains`).
    fn start_api(&mut self, ctx: &egui::Context, label: String, mode: &'static str, arg: String, chains: Vec<Vec<String>>) {
        self.loading = true;
        self.status.clear();
        self.label = label;
        self.req += 1;
        let id = self.req;
        let tx = self.msg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = api_tracks(mode, &arg).or_else(|e1| run_chain(chains).map_err(|e2| format!("{e1} | yt-dlp: {e2}")));
            let m = match r {
                Ok(t) => Msg::Results(id, t),
                Err(e) => Msg::Error(id, e),
            };
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    fn load_liked(&mut self, ctx: &egui::Context) {
        if !self.cfg.signed_in {
            self.tracks.clear();
            return;
        }
        let auth = auth_args(&self.cfg);
        let mk = |url: &str| -> Vec<String> {
            let mut a = auth.clone();
            a.extend(["--flat-playlist", "--dump-json", "--no-warnings", "--playlist-end", "200", "--socket-timeout", "15", url].map(String::from));
            a
        };
        // Liked Music first, then plain "Liked videos" as a fallback.
        let chains = vec![
            mk("https://www.youtube.com/playlist?list=LM"),
            mk("https://music.youtube.com/playlist?list=LM"),
            mk("https://www.youtube.com/playlist?list=LL"),
        ];
        self.start_api(ctx, "Liked songs".into(), "liked", String::new(), chains);
        // Saved copy first: the page opens instantly (and works offline); the fetch above then
        // refreshes it silently and updates the saved copy.
        let saved = liked_cache_load();
        if !saved.is_empty() {
            self.tracks = saved;
        }
    }

    fn start_login(&mut self, ctx: &egui::Context) {
        if self.login_waiting {
            return;
        }
        self.login_waiting = true;
        self.login_msg.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        self.login_cancel = cancel.clone();
        if let Err(e) = open_login() {
            self.login_waiting = false;
            self.login_msg = e;
            return;
        }
        let tx = self.msg_tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let tp = tx.clone();
            let cp = ctx.clone();
            let progress = move |t: String| {
                let _ = tp.send(Msg::LoginProgress(t));
                cp.request_repaint();
            };
            let m = match wait_for_login(&cancel, &progress) {
                Ok(()) => Msg::LoginOk(None),
                Err(e) => Msg::LoginFail(e),
            };
            let _ = tx.send(m);
            ctx.request_repaint();
        });
    }

    fn go(&mut self, ctx: &egui::Context, v: View) {
        self.view = v;
        self.status.clear();
        self.req += 1;
        self.loading = false;
        if v == View::Settings {
            self.deps_loaded = false; // re-detect versions on entry
        }
        match v {
            View::Home => self.label = "Home".into(),
            View::Playlists => {
                if self.cfg.signed_in && self.remote.is_empty() && self.remote_err.is_empty() {
                    self.fetch_remote(ctx);
                }
            }
            View::Search => {
                self.label = "Search".into();
                self.tracks.clear();
                self.focus_once = true;
            }
            View::Liked => {
                self.label = "Liked songs".into();
                self.tracks.clear();
                self.load_liked(ctx);
            }
            View::Albums => {
                self.label = "Albums".into();
                if self.lib_albums.is_empty() {
                    self.fetch_cards(ctx, 0);
                }
            }
            View::Artists => {
                self.label = "Artists".into();
                if self.lib_artists.is_empty() {
                    self.fetch_cards(ctx, 1);
                }
            }
            View::History => {
                self.label = "History".into();
                self.fetch_history(ctx);
            }
            View::Stats => self.label = "Listening stats".into(),
            View::Local => {
                self.label = "Local files".into();
                if self.local_tracks.is_empty() {
                    self.scan_local(ctx);
                }
            }
            View::Logs => {
                self.label = "Debug logs".into();
                if health_snapshot().is_empty() && !health_busy() {
                    run_health_checks(false);
                }
            }
            _ => {}
        }
    }

    fn pump(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.msg_rx.try_recv() {
            match m {
                Msg::Results(id, t) => {
                    if id != self.req {
                        continue;
                    }
                    self.loading = false;
                    if let View::Mix(i) = self.view {
                        self.mix_cache.insert(i, t.clone());
                    }
                    if let View::Remote(i) = self.view {
                        if let Some(r) = self.remote.get(i) {
                            self.remote_cache.insert(r.id.clone(), t.clone());
                        }
                    }
                    if self.view == View::Liked {
                        self.liked_ids = t.iter().map(|x| x.id.clone()).collect();
                        liked_cache_save(&t);
                    }
                    self.tracks = t;
                }
                Msg::Error(id, e) => {
                    log(2, "fetch", format!("{}: {e}", self.label));
                    if id != self.req {
                        continue;
                    }
                    self.loading = false;
                    if self.view == View::Liked && !self.tracks.is_empty() {
                        // keep the saved copy on screen instead of an empty page
                        self.status = "Couldn’t refresh liked songs right now, so this is your saved copy.".into();
                    } else {
                        self.tracks.clear();
                        self.status = if self.view == View::Liked {
                            format!("Couldn’t load liked songs ({e}). Try signing out and in again, and keep yt-dlp up to date (run: yt-dlp -U, or update it with your package manager).")
                        } else {
                            e
                        };
                    }
                }
                Msg::Trending(t) => {
                    self.trending_loading = false;
                    self.cfg.trending = t.clone();
                    self.trending = t;
                    self.cfg.save();
                }
                Msg::Remote(v) => {
                    self.remote_loading = false;
                    self.cfg.remote = v.clone();
                    self.remote = v;
                    self.cfg.save();
                }
                Msg::RemoteErr(e) => {
                    self.remote_loading = false;
                    log(2, "playlists", &e);
                    self.remote_err = e;
                }
                Msg::TrendingErr(e) => {
                    self.trending_loading = false;
                    log(1, "home", &e);
                    self.trending_err = e;
                }
                Msg::LoginOk(b) => {
                    self.login_waiting = false;
                    self.login_msg.clear();
                    let _ = b;
                    self.cfg.signed_in = true;
                    self.cfg.save();
                    self.mix_cache.clear();
                    self.remote_err.clear();
                    self.fetch_remote(ctx);
                    self.fetch_home(ctx);
                    self.fetch_liked_ids(ctx);
                    self.fetch_account(ctx);
                    if self.view == View::Liked {
                        self.load_liked(ctx);
                    }
                }
                Msg::LoginProgress(t) => {
                    if self.login_waiting {
                        self.login_msg = t;
                    }
                }
                Msg::Home(v) => {
                    self.home_loading = false;
                    self.shelves = v;
                }
                Msg::HomeErr(e) => {
                    self.home_loading = false;
                    log(1, "home", &e);
                }
                Msg::SearchRes(id, o) => {
                    if id == self.req {
                        self.loading = false;
                        self.tracks = o.songs.clone();
                        self.sres = o;
                    }
                }
                Msg::Suggest(id, v) => {
                    if id == self.sug_req {
                        self.suggestions = v;
                        self.sug_loading = false;
                    }
                }
                Msg::Detail(id, d) => {
                    if id == self.req {
                        self.loading = false;
                        self.label = d.title.clone();
                        self.tracks = d.tracks.clone();
                        self.detail = Some(d);
                    }
                }
                Msg::DetailErr(id, e) => {
                    log(2, "detail", &e);
                    if id == self.req {
                        self.loading = false;
                        self.status = e;
                    }
                }
                Msg::Cards(k, v) => {
                    self.lib_loading = false;
                    if k == 0 {
                        self.lib_albums = v;
                    } else {
                        self.lib_artists = v;
                    }
                }
                Msg::CardsErr(kind, e) => {
                    self.lib_loading = false;
                    log(2, "library", &e);
                    let section = if kind == 0 { "Albums" } else { "Artists" };
                    self.lib_err = format!("{section}: {e}");
                }
                Msg::History(h) => {
                    self.hist_loading = false;
                    self.history = h;
                }
                Msg::HistoryErr(e) => {
                    self.hist_loading = false;
                    log(1, "history", &e);
                    self.hist_err = e;
                }
                Msg::Lyrics(id, l) => {
                    if id == self.lyrics_for {
                        self.lyrics_loading = false;
                        self.lyrics = Some(l);
                    }
                }
                Msg::LyricsErr(id, e) => {
                    if id == self.lyrics_for {
                        self.lyrics_loading = false;
                        self.lyrics_err = e;
                    }
                }
                Msg::LikedIds(v) => self.liked_ids = v.into_iter().collect(),
                Msg::Account(n, ph) => {
                    if !self.cfg.signed_in {
                        continue;
                    }
                    if !n.is_empty() {
                        self.cfg.account_name = n;
                    }
                    if !ph.is_empty() {
                        self.cfg.account_photo = ph;
                    }
                    self.cfg.save();
                }
                Msg::Toast(t) => self.toast = Some((t, Instant::now())),
                Msg::Deps(report) => {
                    self.deps_busy = false;
                    self.deps_report = report;
                    self.deps_info = engine::dep_report();
                }
                Msg::SpotifyImported(name, tracks) => {
                    if tracks.is_empty() {
                        self.toast = Some(("No Spotify tracks could be matched".into(), Instant::now()));
                    } else {
                        let n = tracks.len();
                        self.cfg.playlists.push(Playlist { name: name.clone(), tracks });
                        self.cfg.save();
                        self.toast = Some((format!("Imported “{name}” with {n} tracks"), Instant::now()));
                    }
                }
                Msg::PlayNow(v) => {
                    if let Some(t) = v.first().cloned() {
                        let seed = t.id.clone();
                        self.record_recent(t);
                        let _ = self.cmd.send(Cmd::PlayRadio(v, 0, seed));
                        self.go_now();
                    }
                }
                Msg::Local(v) => {
                    self.loading = false;
                    if self.view == View::Local {
                        self.tracks = v.clone();
                    }
                    self.local_tracks = v;
                }
                Msg::LibraryChanged => {
                    self.remote_loading = false;
                    self.fetch_remote(ctx);
                }
                Msg::LoginFail(e) => {
                    self.login_waiting = false;
                    if e != "Cancelled." {
                        log(2, "login", &e);
                        self.login_msg = format!("Sign-in not detected. {e}");
                    }
                }
            }
        }
    }

    fn update_levels(&mut self) {
        let playing = self.snap.playing && !self.snap.paused;
        let target: Vec<f32> = match &self.viz {
            Some(v) => {
                let v = v.lock().unwrap();
                if v.live && v.updated.elapsed() < Duration::from_millis(1200) {
                    v.levels.clone()
                } else if playing {
                    fake_levels(self.t0.elapsed().as_secs_f32())
                } else {
                    vec![0.0; BANDS]
                }
            }
            // Visualiser is off: skip the capture thread entirely (no parec),
            // only animate the fake bars while music is playing.
            None if playing => fake_levels(self.t0.elapsed().as_secs_f32()),
            None => Vec::new(),
        };
        if target.is_empty() {
            for d in self.disp.iter_mut() {
                *d *= 0.88;
            }
            return;
        }
        for i in 0..BANDS {
            let t = target[i];
            let d = &mut self.disp[i];
            *d = if t > *d { *d * 0.35 + t * 0.65 } else { *d * 0.88 };
        }
    }

    fn go_now(&mut self) {
        self.view = View::Now;
        self.label = "Now playing".into();
        self.status.clear();
        self.back.clear();
    }

    fn handle_act(&mut self, act: Option<Act>, src: Option<usize>) {
        if act.is_none() {
            return;
        }
        let list: Vec<Track> = match src {
            Some(p) => self.cfg.playlists.get(p).map(|p| p.tracks.clone()).unwrap_or_default(),
            None => self.tracks.clone(),
        };
        match act {
            Some(Act::Play(i)) => {
                if let Some(t) = list.get(i).cloned() {
                    self.record_recent(t);
                }
                let _ = self.cmd.send(Cmd::Play(list, i));
                self.go_now();
            }
            Some(Act::Add(i)) => self.adding = list.get(i).cloned(),
            Some(Act::PlayNext(i)) => {
                if let Some(t) = list.get(i).cloned() {
                    let _ = self.cmd.send(Cmd::PlayNext(vec![t]));
                    self.toast = Some(("Will play next".into(), Instant::now()));
                }
            }
            Some(Act::Enqueue(i)) => {
                if let Some(t) = list.get(i).cloned() {
                    let _ = self.cmd.send(Cmd::Enqueue(vec![t]));
                    self.toast = Some(("Added to queue".into(), Instant::now()));
                }
            }
            Some(Act::Like(i)) => {
                if let Some(t) = list.get(i).cloned() {
                    self.toggle_like(&t);
                }
            }
            Some(Act::Radio(i)) => {
                if let Some(t) = list.get(i).cloned() {
                    self.start_radio(&t.id);
                }
            }
            Some(Act::ToArtist(i)) => {
                if let Some(t) = list.get(i) {
                    let id = t.artist_id.clone();
                    self.open_detail_later = Some((ytm::Kind::Artist, id));
                }
            }
            Some(Act::ToAlbum(i)) => {
                if let Some(t) = list.get(i) {
                    let id = t.album_id.clone();
                    self.open_detail_later = Some((ytm::Kind::Album, id));
                }
            }
            Some(Act::Remove(i)) => {
                if let Some(p) = src {
                    if let Some(pl) = self.cfg.playlists.get_mut(p) {
                        if i < pl.tracks.len() {
                            pl.tracks.remove(i);
                        }
                    }
                    self.cfg.save();
                } else if self.yt_removable() {
                    self.remove_from_yt(i);
                }
            }
            None => {}
        }
    }

    fn add_to_playlist(&mut self, pl: usize, t: Track) {
        if let Some(p) = self.cfg.playlists.get_mut(pl) {
            if !p.tracks.iter().any(|x| x.id == t.id) {
                p.tracks.push(t);
            }
        }
        self.cfg.save();
    }

    // ----- panels -----

    fn sidebar(&mut self, ctx: &egui::Context) {
        let th = self.theme;
        egui::SidePanel::left("side")
            .exact_width(200.0)
            .resizable(false)
            .frame(egui::Frame::none().fill(th.panel).inner_margin(Margin::symmetric(12.0, 14.0)))
            .show(ctx, |ui| {
                // Brand: Material icon badge + wordmark.
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                    let p = ui.painter();
                    soft_shadow(p, Rect::from_center_size(r.center(), Vec2::splat(26.0)), 17.0, 70, 3.0, 8.0);
                    p.circle_filled(r.center(), 17.0, th.accent);
                    p.text(r.center(), Align2::CENTER_CENTER, ic::NOTE, icon_font(20.0), on_accent(th));
                    ui.add_space(2.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new("Rustym").font(bold_id(18.0)).color(th.text));
                        ui.label(RichText::new("YouTube Music").size(11.0).color(th.dim));
                    });
                });
                ui.add_space(16.0);

                // Material navigation drawer.
                let is_library = matches!(self.view, View::Albums | View::Artists);
                let is_system = matches!(self.view, View::Settings | View::Stats | View::Logs);
                let sections: [(&str, Vec<(&str, bool, Glyph, View)>); 3] = [
                    (
                        "MENU",
                        vec![
                            ("Home", self.view == View::Home || matches!(self.view, View::Mix(_)), Glyph::Home, View::Home),
                            ("Search", self.view == View::Search, Glyph::Search, View::Search),
                        ],
                    ),
                    (
                        "LIBRARY",
                        vec![
                            ("Liked songs", self.view == View::Liked, Glyph::Heart, View::Liked),
                            ("Playlists", self.view == View::Playlists || matches!(self.view, View::Playlist(_) | View::Remote(_)), Glyph::Playlist, View::Playlists),
                            ("Albums & Artists", is_library, Glyph::Album, View::Albums),
                            ("History", self.view == View::History, Glyph::History, View::History),
                            ("Local files", self.view == View::Local, Glyph::Folder, View::Local),
                        ],
                    ),
                    (
                        "SYSTEM",
                        vec![("Settings", is_system, Glyph::Gear, View::Settings)],
                    ),
                ];
                let nav_h = (ui.available_height() - 150.0).max(150.0);
                egui::ScrollArea::vertical().max_height(nav_h).auto_shrink([false, true]).show(ui, |ui| {
                    for (section, items) in sections {
                        ui.add_space(2.0);
                        ui.label(RichText::new(section).font(bold_id(10.5)).color(th.dim));
                        ui.add_space(2.0);
                        for (name, active, g, v) in items {
                            if nav_item(ui, th, g, name, active).clicked() {
                                self.back.clear();
                                self.go(ctx, v);
                            }
                        }
                        ui.add_space(4.0);
                    }
                });

                // Your local playlists, right in the drawer.
                if !self.cfg.playlists.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("PLAYLISTS").font(bold_id(10.5)).color(th.dim));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if glyph_btn(ui, th, ic::PLAYLIST_ADD, 32.0, false).on_hover_text("All playlists").clicked() {
                                self.back.clear();
                                self.go(ctx, View::Playlists);
                            }
                        });
                    });
                    let max_shown = 5.min(self.cfg.playlists.len());
                    for i in 0..max_shown {
                        let name = self.cfg.playlists[i].name.clone();
                        let first_id = self.cfg.playlists[i].tracks.first().map(|t| t.id.clone());
                        let active = matches!(self.view, View::Playlist(v) if v == i);
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
                        let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
                        let ak = anim_bool(ui, resp.id.with("a"), active);
                        let p = ui.painter().clone();
                        let shape = rect.shrink2(Vec2::new(0.0, 2.0));
                        if ak > 0.01 {
                            p.rect_filled(shape, 19.0, th.accent.gamma_multiply(0.18 * ak));
                        }
                        if k > 0.01 {
                            p.rect_filled(shape, 19.0, th.text.gamma_multiply(0.07 * k));
                        }
                        let img = Rect::from_min_size(Pos2::new(shape.left() + 7.0, shape.center().y - 13.0), Vec2::splat(26.0));
                        match &first_id {
                            Some(id) => thumb(ui, id, img, 7.0),
                            None => {
                                p.rect_filled(img, 7.0, th.card2);
                                p.text(img.center(), Align2::CENTER_CENTER, ic::NOTE, icon_font(15.0), th.dim);
                            }
                        }
                        let p = ui.painter().clone();
                        p.text(
                            Pos2::new(img.right() + 9.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            short_name(&name, 16),
                            medium_id(13.0),
                            if active { th.text } else { lerp_col(th.dim2, th.text, k) },
                        );
                        ripple(ui, &resp, shape, 19.0, th.accent);
                        if resp.clicked() {
                            self.back.clear();
                            self.go(ctx, View::Playlist(i));
                        } else if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    if self.cfg.signed_in {
                        egui::Frame::none()
                            .fill(th.card)
                            .rounding(20.0)
                            .inner_margin(Margin::symmetric(12.0, 10.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    account_avatar(ui, th, &self.cfg.account_photo, &self.cfg.account_name, 34.0);
                                                        ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let nm = if self.cfg.account_name.is_empty() { "Signed in".to_string() } else { short_name(&self.cfg.account_name, 14) };
                        ui.label(RichText::new(nm).font(bold_id(13.0)).color(th.text));
                        ui.label(RichText::new("Google account").size(10.5).color(th.dim));
                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if glyph_btn(ui, th, ic::LOGOUT, 32.0, false).on_hover_text("Sign out").clicked() {
                                            self.sign_out();
                                        }
                                    });
                                });
                            });
                    } else if self.login_waiting {
                        if chip(ui, th, ic::CLOSE, "Cancel", false).clicked() {
                            self.cancel_login();
                        }
                        ui.horizontal(|ui| {
                            spin(ui, th);
                            ui.label(RichText::new("Finish signing in in the Rustym window…").size(12.0).color(th.dim));
                        });
                        if !self.login_msg.is_empty() {
                            ui.label(RichText::new(&self.login_msg).size(10.5).color(th.dim));
                        }
                    } else {
                        if ui
                            .add_sized([ui.available_width(), 44.0], m3_filled(th, ic::LOGIN, "Sign in with Google"))
                            .clicked()
                        {
                            self.start_login(ctx);
                        }
                        if !self.login_msg.is_empty() {
                            ui.label(RichText::new(&self.login_msg).size(11.0).color(th.accent));
                        }
                    }
                });
            });
    }

    fn player(&mut self, ctx: &egui::Context) {
        let th = self.theme;
        egui::TopBottomPanel::bottom("player")
            .exact_height(112.0)
            .frame(egui::Frame::none().fill(th.panel).inner_margin(Margin::symmetric(20.0, 10.0)))
            .show(ctx, |ui| {
                // Flat full-width mini-player bar.
                let full = ui.max_rect();
                let panel_top = full.top() - 10.0;
                ui.painter().hline(
                    ui.ctx().screen_rect().x_range(),
                    panel_top + 0.5,
                    Stroke::new(1.0_f32, lerp_col(th.panel, th.text, 0.12)),
                );
                let cur = self.snap.current.clone();
                let cur_title = cur.as_ref().map(|t| shown_title(&self.cfg, t)).unwrap_or_default();
                // Three justified columns on the card: track info on the left,
                // transport in the middle of the window, sound controls on the right.
                let win_cx = ui.ctx().screen_rect().center().x;
                const HALF_ROW: f32 = 200.0; // half of the widest centred row
                let left_w = (win_cx - HALF_ROW - 16.0 - full.left()).clamp(0.0, 440.0);
                let right_w = (full.right() - win_cx - HALF_ROW - 16.0).clamp(0.0, 470.0);
                let cw = ((win_cx - full.left() - left_w - 16.0) * 2.0)
                    .min((full.right() - right_w - 16.0 - win_cx) * 2.0)
                    .clamp(230.0, 480.0);
                let left_rect = Rect::from_min_max(full.left_top(), Pos2::new(full.left() + left_w, full.bottom()));
                let right_rect = Rect::from_min_max(Pos2::new(full.right() - right_w, full.top()), full.right_bottom());
                let center_rect = Rect::from_min_size(Pos2::new(win_cx - cw / 2.0, full.top()), Vec2::new(cw, full.height()));
                let row_h = full.height();
                let mut want_now = false;

                // ---- left: artwork, title / artist and the like heart ----
                ui.allocate_new_ui(UiBuilder::new().max_rect(left_rect), |ui| {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let Some(t) = &cur else {
                            ui.label(RichText::new("Nothing playing").size(13.0).color(th.dim));
                            return;
                        };
                        let show_art = left_w >= 200.0;
                        let show_heart = left_w >= 200.0 && t.local.is_empty();
                        let art_s = 60.0_f32;
                        let info_w = (left_w
                            - if show_art { art_s + 12.0 } else { 0.0 }
                            - if show_heart { 44.0 } else { 0.0 })
                        .clamp(40.0, 320.0);
                        if show_art {
                            let (r, rr) = ui.allocate_exact_size(Vec2::splat(art_s), Sense::click());
                            let k = anim_bool(ui, rr.id.with("h"), rr.hovered());
                            thumb(ui, t.thumb_src(), r, 16.0);
                            if k > 0.01 {
                                let p = ui.painter();
                                p.rect_filled(r, 16.0, Color32::from_black_alpha((80.0 * k) as u8));
                                p.text(r.center(), Align2::CENTER_CENTER, ic::PLAY, icon_font(24.0), Color32::from_white_alpha((255.0 * k) as u8));
                            }
                            if rr.clicked() {
                                want_now = true;
                            } else if rr.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                        }
                        ui.allocate_ui_with_layout(Vec2::new(info_w, 48.0), Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            // Long titles scroll like a marquee instead of truncating.
                            let tf = medium_id(15.0);
                            let title_w = ui.fonts(|f| f.layout_no_wrap(cur_title.clone(), tf.clone(), Color32::WHITE).rect.width());
                            let scroll = title_w > info_w - 2.0;
                            let (tr, tresp) = ui.allocate_exact_size(Vec2::new(info_w, 19.0), Sense::click());
                            let p = ui.painter().with_clip_rect(tr);
                            if scroll {
                                let gap = 40.0;
                                let time = ui.input(|i| i.time) as f32;
                                let off = (time * 32.0) % (title_w + gap);
                                p.text(Pos2::new(tr.left() - off, tr.center().y), Align2::LEFT_CENTER, &cur_title, tf.clone(), th.text);
                                p.text(Pos2::new(tr.left() - off + title_w + gap, tr.center().y), Align2::LEFT_CENTER, &cur_title, tf, th.text);
                            } else {
                                p.text(Pos2::new(tr.left(), tr.center().y), Align2::LEFT_CENTER, &cur_title, tf, th.text);
                            }
                            if tresp.on_hover_text(&t.title).clicked() {
                                want_now = true;
                            }
                            if ui
                                .add(egui::Label::new(RichText::new(&t.artist).font(FontId::proportional(12.5)).color(th.dim)).wrap_mode(egui::TextWrapMode::Truncate).sense(Sense::click()))
                                .clicked()
                            {
                                want_now = true;
                            }
                        });
                        if show_heart {
                            let liked = self.liked_ids.contains(&t.id);
                            if icon_btn(ui, th, Icon::Heart, 36.0, false, liked).on_hover_text(if liked { "Unlike" } else { "Like" }).clicked() {
                                self.toggle_like(t);
                            }
                        }
                    });
                });

                // ---- centre: transport controls above the seek bar ----
                ui.allocate_new_ui(UiBuilder::new().max_rect(center_rect), |ui| {
                    ui.with_layout(Layout::top_down(Align::Center), |ui| {
                        let block_h = 48.0 + 6.0 + 22.0;
                        ui.add_space(((row_h - block_h) * 0.5).max(0.0));
                        ui.allocate_ui_with_layout(Vec2::new(244.0, 48.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            if icon_btn(ui, th, Icon::Shuffle, 34.0, false, self.snap.shuffle).on_hover_text("Shuffle").clicked() {
                                let on = !self.snap.shuffle;
                                self.cfg.shuffle = on;
                                self.cfg.save();
                                let _ = self.cmd.send(Cmd::Shuffle(on));
                            }
                            if icon_btn(ui, th, Icon::Prev, 36.0, false, false).on_hover_text("Previous").clicked() {
                                let _ = self.cmd.send(Cmd::Prev);
                            }
                            let ic = if self.snap.paused || !self.snap.playing { Icon::Play } else { Icon::Pause };
                            if icon_btn(ui, th, ic, 48.0, true, false).clicked() {
                                let _ = self.cmd.send(Cmd::Toggle);
                            }
                            if icon_btn(ui, th, Icon::Next, 36.0, false, false).on_hover_text("Next").clicked() {
                                let _ = self.cmd.send(Cmd::Next);
                            }
                            let rep = if matches!(self.snap.repeat, Repeat::One) { Icon::RepeatOne } else { Icon::Repeat };
                            if icon_btn(ui, th, rep, 34.0, false, self.snap.repeat != Repeat::Off).on_hover_text("Repeat").clicked() {
                                let r = match self.snap.repeat {
                                    Repeat::Off => Repeat::All,
                                    Repeat::All => Repeat::One,
                                    Repeat::One => Repeat::Off,
                                };
                                self.cfg.repeat = r;
                                self.cfg.save();
                                let _ = self.cmd.send(Cmd::SetRepeat(r));
                            }
                        });
                        ui.add_space(6.0);
                        let dur = self.snap.dur;
                        let frac = self.drag.unwrap_or(if dur > 0.0 { (self.snap.pos / dur) as f32 } else { 0.0 });
                        let t1 = fmt_time(frac as f64 * dur);
                        let t2 = fmt_time(dur);
                        let tf = FontId::proportional(11.5);
                        let (w1, w2) = ui.ctx().fonts(|f| {
                            (
                                f.layout_no_wrap(t1.clone(), tf.clone(), Color32::WHITE).rect.width(),
                                f.layout_no_wrap(t2.clone(), tf.clone(), Color32::WHITE).rect.width(),
                            )
                        });
                        let bar_w = (cw * 0.72).max(140.0);
                        let row_w = w1 + w2 + bar_w + 24.0;
                        ui.allocate_ui_with_layout(Vec2::new(row_w, 22.0), Layout::left_to_right(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui.label(RichText::new(&t1).size(11.5).color(th.dim).font(tf.clone()));
                            let resp = bar(ui, th, frac, bar_w);
                            if resp.dragged() || resp.clicked() {
                                if let Some(p) = resp.interact_pointer_pos() {
                                    self.drag = Some(((p.x - resp.rect.left()) / resp.rect.width()).clamp(0.0, 1.0));
                                }
                            }
                            if resp.drag_stopped() || resp.clicked() {
                                if let Some(f) = self.drag.take() {
                                    if dur > 0.0 {
                                        let _ = self.cmd.send(Cmd::Seek(f as f64 * dur));
                                    }
                                }
                            }
                            ui.label(RichText::new(&t2).size(11.5).color(th.dim).font(tf));
                        });
                    });
                });

                // ---- right: sound chips above the volume slider ----
                ui.allocate_new_ui(UiBuilder::new().max_rect(right_rect), |ui| {
                    ui.with_layout(Layout::top_down(Align::Max), |ui| {
                        let cur_id = cur.as_ref().map(|c| c.id.clone()).unwrap_or_default();
                        let lyrics_shown = !cur_id.is_empty() && self.lyrics_enabled;
                        let bass_on = self.cfg.fx.eq_on && self.cfg.fx.eq == BASS_EQ;
                        let mut fx = self.cfg.fx.clone();
                        let narrow = right_w < 295.0;
                        let tight = right_w < 230.0; // no room for the volume slider
                        let row2_h = if narrow { 28.0 } else { 24.0 };
                        let block_h = 28.0 + 8.0 + row2_h;
                        ui.add_space(((row_h - block_h) * 0.5).max(0.0));
                        ui.allocate_ui_with_layout(Vec2::new(right_w, 28.0), Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if chip(ui, th, ic::TUNE, "Sound", self.fx_open || self.snap.sleep_left.is_some() || self.snap.sleep_eot).clicked() {
                                self.fx_open = !self.fx_open;
                            }
                            if chip(ui, th, ic::QUEUE, "Queue", self.show_queue).clicked() {
                                self.show_queue = !self.show_queue;
                            }
                            if chip(ui, th, ic::LYRICS, "Lyrics", lyrics_shown).clicked() {
                                self.lyrics_enabled = !self.lyrics_enabled;
                                self.cfg.auto_show_lyrics = self.lyrics_enabled;
                                self.cfg.save();
                                if self.lyrics_enabled && self.view != View::Now {
                                    self.go(ui.ctx(), View::Now);
                                }
                            }
                            if !narrow {
                                if chip(ui, th, ic::EQ, "Bass", bass_on).clicked() {
                                    if bass_on {
                                        fx.eq_on = false;
                                        fx.eq = [0.0; 10];
                                    } else {
                                        fx.eq_on = true;
                                        fx.eq = BASS_EQ;
                                    }
                                }
                                if chip(ui, th, ic::HEADPHONES, "8D", self.cfg.fx.eight_d).clicked() {
                                    fx.eight_d = !fx.eight_d;
                                }
                            }
                        });
                        ui.add_space(8.0);
                        ui.allocate_ui_with_layout(Vec2::new(right_w, row2_h), Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if narrow {
                                // Chips are now short text pills (34 px), so they fit
                                // above the volume slider on this row.
                                if chip(ui, th, "", "8D", self.cfg.fx.eight_d).clicked() {
                                    fx.eight_d = !fx.eight_d;
                                }
                                if chip(ui, th, ic::EQ, "Bass", bass_on).clicked() {
                                    if bass_on {
                                        fx.eq_on = false;
                                        fx.eq = [0.0; 10];
                                    } else {
                                        fx.eq_on = true;
                                        fx.eq = BASS_EQ;
                                    }
                                }
                            }
                            if !tight {
                                let resp = bar(ui, th, self.cfg.volume / 100.0, (right_w * 0.30).clamp(90.0, 150.0));
                                if resp.dragged() || resp.clicked() {
                                    if let Some(p) = resp.interact_pointer_pos() {
                                        let f = ((p.x - resp.rect.left()) / resp.rect.width()).clamp(0.0, 1.0);
                                        self.cfg.volume = f * 100.0;
                                        let _ = self.cmd.send(Cmd::Volume(self.cfg.volume));
                                    }
                                }
                                if resp.drag_stopped() || resp.clicked() {
                                    self.cfg.save();
                                }
                                let (icr, _) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::hover());
                                ui.painter().text(icr.center(), Align2::CENTER_CENTER, ic::VOLUME, icon_font(18.0), th.dim);
                            }
                        });
                        if fx != self.cfg.fx {
                            self.cfg.fx = fx.clone();
                            let _ = self.cmd.send(Cmd::SetFx(fx));
                            self.cfg.save();
                        }
                    });
                });
                if want_now {
                    self.view = View::Now;
                    self.label = "Now playing".into();
                    self.status.clear();
                    self.back.clear();
                }
            });
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let th = self.theme;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.label).font(serif_id(28.0)).color(th.text));
            if self.loading {
                ui.add_space(8.0);
                spin(ui, th);
            }
        });
        let msg = if !self.status.is_empty() { self.status.clone() } else { self.snap.error.clone() };
        if !msg.is_empty() {
            ui.add_space(8.0);
            egui::Frame::none()
                .fill(th.accent.gamma_multiply(0.14))
                .rounding(16.0)
                .inner_margin(Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.label(icon_text(ic::ERROR, &msg, 13.0, th.accent));
                });
        }
        ui.add_space(10.0);
    }

    fn empty(&self, ui: &mut egui::Ui, big: &str, small: &str) {
        let th = self.theme;
        ui.vertical_centered(|ui| {
            ui.add_space(96.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(76.0), Sense::hover());
            let p = ui.painter();
            p.text(r.center(), Align2::CENTER_CENTER, ic::NOTE, icon_font(34.0), th.accent);
            ui.add_space(12.0);
            ui.label(RichText::new(big).font(bold_id(20.0)).color(th.text));
            ui.label(RichText::new(small).size(13.5).color(th.dim));
        });
    }

    fn page_home(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        let mut open_mix: Option<usize> = None;
        let mut play: Option<(Vec<Track>, usize)> = None;
        let mut goto: Option<View> = None;
        let mut login = false;
        let mut retry = false;
        let mut open_card: Option<ytm::Card> = None;
        let time = ui.input(|i| i.time) as f32;
        let loading_shimmer = self.trending.is_empty() && self.trending_loading;
        let greet = match self.cfg.account_name.split_whitespace().next() {
            Some(n) if self.cfg.signed_in => format!("{}, {}", self.greeting, n),
            _ => self.greeting.clone(),
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // ---- Material You hero banner (compact) ----
            let hero_h = 132.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), hero_h), Sense::hover());
            rounded_gradient(ui.painter(), rect, 28.0, th.accent, lerp_col(th.accent, th.bg, 0.58));
            let _ = time;
            // Waveform-inspired visual on the right side of the banner.
            {
                let p = ui.painter();
                let bar_w = 3.0_f32;
                let gap = 5.0_f32;
                let count = 26usize;
                let total = count as f32 * (bar_w + gap);
                let start_x = rect.right() - total - 20.0;
                let mid_y = rect.center().y;
                for i in 0..count {
                    let x = start_x + i as f32 * (bar_w + gap);
                    let h = 8.0 + 34.0 * ((i as f32 * 0.45).sin().abs());
                    let top = mid_y - h / 2.0;
                    let bot = mid_y + h / 2.0;
                    let r = Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + bar_w, bot));
                    p.rect_filled(r, 1.5, Color32::from_white_alpha(55));
                }
            }
            let inner = rect.shrink2(Vec2::new(24.0, 16.0));
            ui.allocate_new_ui(UiBuilder::new().max_rect(inner), |ui| {
                ui.set_width((inner.width() - 230.0).max(300.0));
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                    ui.label(RichText::new("WELCOME BACK").font(bold_id(11.0)).color(Color32::from_white_alpha(190)));
                    ui.label(RichText::new(&greet).font(bold_id(24.0)).color(Color32::WHITE));
                    ui.label(RichText::new("Ad-free music, exactly the way you like it.").size(12.5).color(Color32::from_white_alpha(225)));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let play_btn = egui::Button::new(icon_text(ic::PLAY, "Play trending", 14.5, Color32::from_rgb(24, 18, 22)))
                            .fill(Color32::WHITE)
                            .rounding(22.0)
                            .min_size(Vec2::new(132.0, 36.0));
                        if ui.add(play_btn).clicked() && !self.trending.is_empty() {
                            play = Some((self.trending.clone(), 0));
                        }
                        if !self.cfg.signed_in && !self.login_waiting {
                            let btn = egui::Button::new(icon_text(ic::LOGIN, "Sign in with Google", 14.5, Color32::WHITE))
                                .fill(Color32::from_white_alpha(34))
                                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(80)))
                                .rounding(22.0)
                                .min_size(Vec2::new(160.0, 36.0));
                            if ui.add(btn).clicked() {
                                login = true;
                            }
                        }
                    });
                });
            });

            // ---- YouTube Music home shelves ----
            for (si, shelf) in self.shelves.iter().enumerate().take(8) {
                if !shelf.tracks.is_empty() {
                    // Song suggestion shelf ("Quick picks", "Listen again", ...): playable songs.
                    section(ui, th, &shelf.title, "Song suggestions");
                    ui.push_id(("shelf-songs", si), |ui| {
                        ui.horizontal(|ui| {
                            if ui.add(pages::play_pill(th, "Play all")).clicked() {
                                play = Some((shelf.tracks.clone(), 0));
                            }
                            ui.label(RichText::new(format!("{} songs", shelf.tracks.len())).size(12.0).color(th.dim));
                        });
                        ui.add_space(2.0);
                        let n = shelf.tracks.len().min(8);
                        let list = &shelf.tracks;
                        grid(ui, n, 190.0, |ui, i, w| {
                            if track_card(ui, th, &list[i], w).clicked() {
                                play = Some((list.clone(), i));
                            }
                        });
                    });
                } else if !shelf.cards.is_empty() {
                    section(ui, th, &shelf.title, "");
                }
                if !shelf.cards.is_empty() {
                    ui.push_id(("shelf", si), |ui| {
                        egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for c in shelf.cards.iter().take(14) {
                                    if pages::media_card(ui, th, c, 150.0).clicked() {
                                        open_card = Some(c.clone());
                                    }
                                }
                            });
                        });
                    });
                }
            }

            // ---- jump back in ----
            if !self.cfg.recent.is_empty() {
                section(ui, th, "Jump back in", "Pick up where you left off");
                let n = self.cfg.recent.len().min(8);
                let list = &self.cfg.recent;
                grid(ui, n, 190.0, |ui, i, w| {
                    if track_card(ui, th, &list[i], w).clicked() {
                        play = Some((list.clone(), i));
                    }
                });
            }

            // ---- trending ----
            section(ui, th, "Trending now", "Popular right now");
            if loading_shimmer {
                let a = 0.5 + 0.5 * (time * 3.0).sin();
                grid(ui, 4, 190.0, |ui, _i, w| {
                    let h = (w - 20.0).floor() + 70.0;
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
                    ui.painter().rect_filled(r, 14.0, lerp_col(th.card, th.card2, a));
                });
                ui.ctx().request_repaint_after(Duration::from_millis(33));
            } else if self.trending.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Couldn’t load trending songs.").color(th.dim));
                    if ui.button("Retry").clicked() {
                        retry = true;
                    }
                });
                if !self.trending_err.is_empty() {
                    ui.label(RichText::new(&self.trending_err).size(12.0).color(th.accent));
                }
            } else {
                let n = self.trending.len().min(8);
                let list = &self.trending;
                grid(ui, n, 190.0, |ui, i, w| {
                    if track_card(ui, th, &list[i], w).clicked() {
                        play = Some((list.clone(), i));
                    }
                });
            }

            // ---- mixes ----
            section(ui, th, "Made for you", "Mixes for every mood");
            grid(ui, MIXES.len(), 200.0, |ui, i, w| {
                let m = &MIXES[i];
                if mix_card(ui, th, m.title, m.sub, m.c1, m.c2, w).clicked() {
                    open_mix = Some(i);
                }
            });

            // ---- library ----
            section(ui, th, "Your library", "");
            let pls = self.cfg.playlists.len();
            let nrem = self.remote.len();
            let signed = self.cfg.signed_in;
            let total = 1 + pls + nrem;
            let pal = [
                (rgb(255, 61, 94), rgb(90, 20, 90)),
                (rgb(62, 153, 255), rgb(30, 40, 120)),
                (rgb(30, 215, 130), rgb(10, 80, 70)),
                (rgb(255, 140, 50), rgb(130, 40, 30)),
                (rgb(168, 120, 255), rgb(60, 30, 120)),
            ];
            grid(ui, total, 200.0, |ui, i, w| {
                if i == 0 {
                    let sub = if signed { "Your liked songs" } else { "Sign in to unlock" };
                    if mix_card(ui, th, "Liked Songs", sub, rgb(110, 90, 255), rgb(40, 20, 100), w).clicked() {
                        goto = Some(View::Liked);
                    }
                } else if i > pls {
                    let r = &self.remote[i - 1 - pls];
                    let (c1, c2) = pal[(i - 1) % pal.len()];
                    if mix_card(ui, th, &r.title, "YouTube playlist", c1, c2, w).clicked() {
                        goto = Some(View::Remote(i - 1 - pls));
                    }
                } else {
                    let pl = &self.cfg.playlists[i - 1];
                    let (c1, c2) = pal[(i - 1) % pal.len()];
                    let sub = format!("{} songs", pl.tracks.len());
                    if mix_card(ui, th, &pl.name, &sub, c1, c2, w).clicked() {
                        goto = Some(View::Playlist(i - 1));
                    }
                }
            });
            ui.add_space(30.0);
        });

        if let Some(c) = open_card {
            self.open_card(ctx, c);
        }
        if let Some((q, i)) = play {
            if let Some(t) = q.get(i).cloned() {
                self.record_recent(t);
            }
            let _ = self.cmd.send(Cmd::Play(q, i));
            self.go_now();
        }
        if let Some(i) = open_mix {
            self.open_mix(ctx, i);
        }
        if let Some(v) = goto {
            match v {
                View::Playlist(_) => self.view = v,
                View::Remote(i) => self.open_remote(ctx, i),
                _ => self.go(ctx, v),
            }
        }
        if login {
            self.start_login(ctx);
        }
        if retry {
            self.fetch_trending(ctx);
        }
    }

    fn page_remote(&mut self, ui: &mut egui::Ui, i: usize) {
        let th = self.theme;
        let Some(r) = self.remote.get(i).cloned() else {
            self.view = View::Playlists;
            return;
        };
        let (c1, c2) = PAL[i % PAL.len()];
        let mut back = false;
        let mut play = false;
        if back_button(ui, th).clicked() {
            back = true;
        }
        ui.add_space(6.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 144.0), Sense::hover());
        rounded_gradient(ui.painter(), rect, 28.0, c1, c2);
        let p = ui.painter();
        let clip = p.with_clip_rect(rect.shrink(4.0));
        clip.text(Pos2::new(rect.left() + 30.0, rect.top() + 42.0), Align2::LEFT_CENTER, &r.title, FontId::proportional(32.0), Color32::WHITE);
        clip.text(Pos2::new(rect.left() + 30.0, rect.top() + 76.0), Align2::LEFT_CENTER, "YouTube playlist", FontId::proportional(14.0), Color32::from_white_alpha(215));
        let b = Rect::from_min_size(Pos2::new(rect.left() + 30.0, rect.bottom() - 54.0), Vec2::new(150.0, 40.0));
        let btn = egui::Button::new(icon_text(ic::PLAY, "Play all", 14.5, Color32::BLACK))
            .fill(Color32::WHITE)
            .rounding(20.0);
        if ui.put(b, btn).clicked() {
            play = true;
        }
        ui.add_space(10.0);
        if self.loading {
            ui.horizontal(|ui| {
                spin(ui, th);
                ui.label(RichText::new("Loading songs…").color(th.dim));
            });
        }
        if !self.status.is_empty() {
            ui.label(RichText::new(&self.status).color(th.accent));
        }
        if back {
            let c = ui.ctx().clone();
            self.go(&c, View::Playlists);
            return;
        }
        if play && !self.tracks.is_empty() {
            let _ = self.cmd.send(Cmd::PlayPlaylist(self.tracks.clone(), 0, r.id.clone()));
            self.go_now();
        }
        if self.tracks.is_empty() {
            return;
        }
        let cur = self.snap.current.as_ref().map(|c| c.id.clone());
        let act = draw_tracks(ui, th, &self.tracks, cur.as_deref(), self.yt_removable(), &self.liked_ids, self.cfg.clean_titles);
        self.handle_act(act, None);
    }

    fn page_mix(&mut self, ui: &mut egui::Ui, i: usize) {
        let th = self.theme;
        let i = i.min(MIXES.len() - 1);
        let m = &MIXES[i];
        let mut back = false;
        let mut play = false;
        if back_button(ui, th).clicked() {
            back = true;
        }
        ui.add_space(6.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 160.0), Sense::hover());
        rounded_gradient(ui.painter(), rect, 28.0, m.c1, m.c2);
        let p = ui.painter();
        p.text(Pos2::new(rect.left() + 30.0, rect.top() + 46.0), Align2::LEFT_CENTER, m.title, FontId::proportional(36.0), Color32::WHITE);
        p.text(Pos2::new(rect.left() + 30.0, rect.top() + 84.0), Align2::LEFT_CENTER, m.sub, FontId::proportional(15.0), Color32::from_white_alpha(220));
        let b = Rect::from_min_size(Pos2::new(rect.left() + 30.0, rect.bottom() - 58.0), Vec2::new(150.0, 42.0));
        let btn = egui::Button::new(icon_text(ic::PLAY, "Play all", 14.5, Color32::BLACK))
            .fill(Color32::WHITE)
            .rounding(21.0);
        if ui.put(b, btn).clicked() {
            play = true;
        }
        ui.add_space(10.0);
        if self.loading {
            ui.horizontal(|ui| {
                spin(ui, th);
                ui.label(RichText::new("Loading songs…").color(th.dim));
            });
        }
        if !self.status.is_empty() {
            ui.label(RichText::new(&self.status).color(th.accent));
        }
        if back {
            self.view = View::Home;
            self.label = "Home".into();
            return;
        }
        if play && !self.tracks.is_empty() {
            let _ = self.cmd.send(Cmd::Play(self.tracks.clone(), 0));
            self.go_now();
        }
        if self.tracks.is_empty() {
            return;
        }
        let cur = self.snap.current.as_ref().map(|c| c.id.clone());
        let act = draw_tracks(ui, th, &self.tracks, cur.as_deref(), self.yt_removable(), &self.liked_ids, self.cfg.clean_titles);
        self.handle_act(act, None);
    }

    fn page_liked(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        if !self.cfg.signed_in {
            ui.vertical_centered(|ui| {
                ui.add_space(110.0);
                ui.label(RichText::new("Sign in to see your liked songs").font(bold_id(22.0)).color(th.text));
                ui.add_space(6.0);
                ui.label(RichText::new("Rustym opens its own Google sign-in window and detects it automatically.").color(th.dim));
                ui.add_space(18.0);
                if self.login_waiting {
                    spin(ui, th);
                    ui.label(RichText::new("Waiting for you to finish signing in…").color(th.dim));
                    if chip(ui, th, ic::CLOSE, "Cancel", false).clicked() {
                        self.cancel_login();
                    }
                    if !self.login_msg.is_empty() {
                        ui.label(RichText::new(&self.login_msg).size(12.0).color(th.dim));
                    }
                } else if ui.add_sized([244.0, 46.0], m3_filled(th, ic::LOGIN, "Sign in with Google")).clicked() {
                    self.start_login(ctx);
                }
                if !self.login_msg.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(&self.login_msg).size(12.0).color(th.accent));
                }
                if !self.status.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(&self.status).color(th.accent));
                }
            });
            return;
        }
        self.header(ui);
        if self.tracks.is_empty() {
            if !self.loading && self.status.is_empty() {
                self.empty(ui, "No liked songs found", "Like songs on music.youtube.com and they show up here.");
            }
            return;
        }
        // Hero card: count and a one-click Play all.
        egui::Frame::none().fill(th.card).rounding(20.0).inner_margin(Margin::same(20.0)).show(ui, |ui| {
            let p = ui.painter();
            let r = ui.max_rect();
                    ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Your liked songs").font(serif_id(28.0)).color(th.text));
                    ui.label(
                        RichText::new(format!("{} songs · synced from YouTube Music", self.tracks.len()))
                            .size(12.5)
                            .color(th.dim),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if chip(ui, th, ic::SHUFFLE, "Shuffle all", false).clicked() {
                        let _ = self.cmd.send(Cmd::Shuffle(true));
                        let _ = self.cmd.send(Cmd::Play(self.tracks.clone(), 0));
                    }
                    if ui.add(pages::play_pill(th, "Play all")).clicked() {
                        let _ = self.cmd.send(Cmd::Play(self.tracks.clone(), 0));
                    }
                });
            });
        });
        ui.add_space(12.0);
        let cur = self.snap.current.as_ref().map(|c| c.id.clone());
        let act = draw_tracks(ui, th, &self.tracks, cur.as_deref(), self.yt_removable(), &self.liked_ids, self.cfg.clean_titles);
        self.handle_act(act, None);
    }

        fn page_playlists(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
            let th = self.theme;
            let avail = ui.available_width();
            let content_w = avail.min(1180.0);
            let mut open = None;
            let mut open_remote: Option<usize> = None;
            let mut refresh = false;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                // ---- Header (editorial) ----
                ui.label(RichText::new("Your Playlists").font(bold_id(34.0)).color(th.text));
                ui.add_space(2.0);
                ui.label(RichText::new("Your music, your collections.").size(14.0).color(th.dim));
                let total = self.cfg.playlists.len() + self.remote.len();
                if total > 0 {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("{} playlist{}", total, if total == 1 { "" } else { "s" })).size(12.0).color(th.dim2));
                }
                ui.add_space(22.0);

                // ---- Create (compact, centred) ----
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    egui::Frame::none().fill(th.card).rounding(18.0)
                        .inner_margin(Margin::same(18.0)).show(ui, |ui| {
                        ui.set_width(520.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Create a playlist").font(medium_id(14.0)).color(th.text));
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let input_w = 520.0 - 120.0 - 16.0;
                            egui::Frame::none().fill(th.card2).rounding(16.0)
                                .inner_margin(Margin::symmetric(14.0, 7.0)).show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.new_pl)
                                        .hint_text("Playlist name...")
                                        .frame(false)
                                        .font(FontId::proportional(14.0))
                                        .desired_width(input_w - 28.0),
                                );
                            });
                            ui.add_space(8.0);
                            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                            let do_create = ui.add_sized([112.0, 36.0], m3_filled(th, ic::ADD, "Create")).clicked()
                                || (enter && !self.new_pl.trim().is_empty());
                            if do_create && !self.new_pl.trim().is_empty() {
                                self.cfg.playlists.push(Playlist { name: self.new_pl.trim().to_string(), tracks: vec![] });
                                self.new_pl.clear();
                                self.cfg.save();
                            }
                        });
                        ui.add_space(12.0);
                        let sep = ui.available_rect_before_wrap();
                        ui.painter().hline(sep.x_range(), sep.top(), Stroke::new(1.0_f32, th.card2));
                        ui.add_space(12.0);
                                                ui.add_space(12.0);
                                                let sep = ui.available_rect_before_wrap();
                                                ui.painter().hline(sep.x_range(), sep.top(), Stroke::new(1.0_f32, th.card2));
                                                ui.add_space(12.0);
                                                // Spotify import: distinct green-tinted panel
                                                egui::Frame::none().fill(Color32::from_rgb(18, 38, 28)).rounding(16.0)
                                                    .inner_margin(Margin::same(14.0)).show(ui, |ui| {
                                                    ui.set_width(492.0);
                                                    ui.horizontal(|ui| {
                                                        ui.label(RichText::new(ic::LIBRARY_ADD).font(icon_font(22.0)).color(rgb(30, 215, 96)));
                                                        ui.add_space(8.0);
                                                        ui.vertical(|ui| {
                                                            ui.label(RichText::new("Import from Spotify").font(medium_id(13.5)).color(th.text));
                                                            ui.label(RichText::new("Paste a public playlist link").size(10.5).color(th.dim));
                                                        });
                                                    });
                                                    ui.add_space(8.0);
                                                    ui.horizontal(|ui| {
                                                        let input_w = 492.0 - 100.0 - 12.0;
                                                        egui::Frame::none().fill(th.card2).rounding(12.0)
                                                            .inner_margin(Margin::symmetric(12.0, 6.0)).show(ui, |ui| {
                                                            ui.add(
                                                                egui::TextEdit::singleline(&mut self.spotify_url)
                                                                    .hint_text("https://open.spotify.com/playlist/...")
                                                                    .frame(false)
                                                                    .font(FontId::proportional(12.5))
                                                                    .desired_width(input_w - 24.0),
                                                            );
                                                        });
                                                        ui.add_space(8.0);
                                                        let green = rgb(30, 215, 96);
                                                        if ui.add(egui::Button::new(RichText::new("Import").color(Color32::WHITE).size(13.0))
                                                            .fill(green).rounding(12.0).min_size(Vec2::new(92.0, 32.0))).clicked() {
                                                            if self.spotify_url.trim().is_empty() {
                                                                self.toast = Some(("Paste a Spotify playlist link first".into(), Instant::now()));
                                                            } else {
                                                                let url = self.spotify_url.trim().to_string();
                                                                self.toast = Some(("Importing Spotify playlist...".into(), Instant::now()));
                                                                self.bg(ctx, move || match engine::spotify_import(&url) {
                                                                    Ok((name, tracks)) => Msg::SpotifyImported(name, tracks),
                                                                    Err(e) => Msg::Toast(format!("Spotify import failed: {e}")),
                                                                });
                                                            }
                                                        }
                                                    });
                                                });

                    });
                        });
                ui.add_space(26.0);
                // ---- YouTube collections ----
                if self.cfg.signed_in {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("From YouTube").font(bold_id(20.0)).color(th.text));
                        ui.add_space(8.0);
                        if self.remote_loading {
                            spin(ui, th);
                        } else if glyph_btn(ui, th, ic::REFRESH, 30.0, false).on_hover_text("Refresh").clicked() {
                            refresh = true;
                        }
                    });
                    ui.add_space(8.0);
                    if self.remote.is_empty() {
                        if !self.remote_loading {
                            let msg = if self.remote_err.is_empty() { "No YouTube playlists found.".to_string() } else { self.remote_err.clone() };
                            ui.label(RichText::new(msg).size(12.5).color(th.dim));
                        }
                    } else {
                        let ids = [0usize, 1, 2];
                        let palettes: [(Color32, Color32, Color32); 3] = [
                            (rgb(180, 20, 50), rgb(60, 8, 30), rgb(255, 90, 120)),
                            (rgb(30, 60, 160), rgb(10, 20, 70), rgb(90, 140, 255)),
                            (rgb(10, 120, 90), rgb(5, 40, 40), rgb(60, 210, 170)),
                        ];
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 18.0;
                            for (slot, &idx) in ids.iter().enumerate() {
                                if idx >= self.remote.len() { continue; }
                                let (c1, c2, c3) = palettes[slot % palettes.len()];
                                let t = &self.remote[idx];
                                if collection_card(ui, th, &t.title, "YouTube playlist", None, c1, c2, c3, (content_w - 36.0) / 3.0).clicked() {
                                    open_remote = Some(idx);
                                }
                            }
                        });
                        if self.remote.len() > 3 {
                            ui.add_space(14.0);
                            ui.label(RichText::new("More from YouTube").font(bold_id(15.0)).color(th.text));
                            ui.add_space(6.0);
                            let list = &self.remote;
                            grid(ui, list.len() - 3, 200.0, |ui, j, w| {
                                let i = j + 3;
                                let (c1, c2) = PAL[i % PAL.len()];
                                if collection_card(ui, th, &list[i].title, "YouTube playlist", None, c1, c2, c1, w).clicked() {
                                    open_remote = Some(i);
                                }
                            });
                        }
                    }
                    ui.add_space(22.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("On this device").font(bold_id(20.0)).color(th.text));
                        if !self.cfg.playlists.is_empty() {
                            ui.add_space(8.0);
                            ui.label(RichText::new(format!("{}", self.cfg.playlists.len())).size(12.0).color(th.dim));
                        }
                    });
                    ui.add_space(8.0);
                } else {
                    ui.label(RichText::new("On this device").font(bold_id(20.0)).color(th.text));
                    ui.add_space(8.0);
                }

                if self.cfg.playlists.is_empty() {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(content_w, 220.0), Sense::hover());
                    let p = ui.painter().clone();
                    let c = rect.center();
                    p.text(c + Vec2::new(0.0, -30.0), Align2::CENTER_CENTER, ic::PLAYLIST_PLAY, icon_font(40.0), th.accent);
                    p.text(c + Vec2::new(0.0, 36.0), Align2::CENTER_CENTER, "No playlists yet", FontId::proportional(17.0), th.text);
                    p.text(c + Vec2::new(0.0, 60.0), Align2::CENTER_CENTER, "Create one above or add songs with the + button on any track.", FontId::proportional(12.5), th.dim);
                } else {
                    grid(ui, self.cfg.playlists.len(), 210.0, |ui, i, w| {
                        let pl = &self.cfg.playlists[i];
                        if playlist_card(ui, th, pl, w).clicked() {
                            open = Some(i);
                        }
                    });
                }
            });
            if refresh {
                self.remote_err.clear();
                self.fetch_remote(ctx);
            }
            if let Some(i) = open_remote {
                self.open_remote(ctx, i);
                return;
            }
            if let Some(i) = open {
                self.view = View::Playlist(i);
            }
    }

    fn page_playlist(&mut self, ui: &mut egui::Ui, i: usize) {
        let th = self.theme;
        if i >= self.cfg.playlists.len() {
            self.view = View::Playlists;
            return;
        }
        let name = self.cfg.playlists[i].name.clone();
        let count = self.cfg.playlists[i].tracks.len();
        let mut delete = false;
        let mut play_all = false;
        let mut back = false;
        ui.horizontal(|ui| {
            if back_button(ui, th).clicked() {
                back = true;
            }
            ui.label(RichText::new(&name).font(bold_id(24.0)).color(th.text));
            ui.label(RichText::new(format!("{count} songs")).color(th.dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(m3_outlined(th, ic::DELETE, "Delete playlist").min_size(Vec2::new(0.0, 36.0))).clicked() {
                    delete = true;
                }
                if count > 0 && ui.add(m3_filled(th, ic::PLAY, "Play all").min_size(Vec2::new(0.0, 36.0))).clicked() {
                    play_all = true;
                }
            });
        });
        ui.add_space(12.0);
        if back {
            self.view = View::Playlists;
            return;
        }
        if delete {
            self.cfg.playlists.remove(i);
            self.cfg.save();
            self.view = View::Playlists;
            return;
        }
        if play_all {
            let q = self.cfg.playlists[i].tracks.clone();
            let _ = self.cmd.send(Cmd::Play(q, 0));
            self.go_now();
        }
        if count == 0 {
            self.empty(ui, "This playlist is empty", "Use the + button on any song to add it here.");
            return;
        }
        let cur = self.snap.current.as_ref().map(|c| c.id.clone());
        let act = draw_tracks(ui, th, &self.cfg.playlists[i].tracks, cur.as_deref(), true, &self.liked_ids, self.cfg.clean_titles);
        self.handle_act(act, Some(i));
    }

    fn page_logs(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        let red = Color32::from_rgb(255, 92, 92);
        let amber = Color32::from_rgb(255, 184, 76);
        let green = Color32::from_rgb(80, 210, 130);
        ctx.request_repaint_after(Duration::from_millis(500));
        // Snapshot the log at most once per second instead of cloning up to
        // 1500 entries on every frame.
        if self.logs_cache.0.elapsed() > Duration::from_secs(1) {
            self.logs_cache = (Instant::now(), Arc::new(logs_snapshot()));
        }
        let logs = self.logs_cache.1.clone();
        let health = health_snapshot();
        let busy = health_busy();
        let n_err = logs.iter().filter(|e| e.level == 2).count();
        let n_warn = logs.iter().filter(|e| e.level == 1).count();
        let fid = egui::Id::new("log_filter");
        let mut filter: u8 = ui.data(|d| d.get_temp::<u8>(fid)).unwrap_or(0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Title + tabs are drawn by page_system_tabs.
            ui.label(
                RichText::new(format!(
                    "{n_err} errors · {n_warn} warnings · {} entries · also saved to ~/.config/rustym/debug.log",
                    logs.len()
                ))
                .size(12.0)
                .color(if n_err > 0 { red } else { th.dim }),
            );
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add_enabled(!busy, m3_filled(th, ic::BUG, "Run diagnostics")).clicked() {
                    run_health_checks(false);
                }
                if ui.add_enabled(!busy, m3_tonal(th, ic::PLAY, "Test playback")).clicked() {
                    run_health_checks(true);
                }
                if ui.add(m3_tonal(th, ic::SAVE, "Copy report")).clicked() {
                    ctx.copy_text(logs_as_text());
                }
                if ui.add(m3_outlined(th, ic::DELETE, "Clear log")).clicked() {
                    logs_clear();
                    self.logs_cache = (Instant::now(), Arc::new(Vec::new()));
                }
                if busy {
                    spin(ui, th);
                    ui.label(RichText::new("Checking…").color(th.dim));
                }
            });

            ui.add_space(16.0);
            ui.label(RichText::new("Diagnostics").font(bold_id(16.0)).color(th.text));
            ui.label(
                RichText::new("Everything that can stop Rustym from running: mpv, its libraries, yt-dlp, python, deno, your Google login and YouTube Music itself.")
                    .size(12.0)
                    .color(th.dim),
            );
            ui.add_space(6.0);
            if health.is_empty() {
                ui.label(RichText::new("No results yet - press “Run diagnostics”.").color(th.dim));
            }
            for c in &health {
                let col = match c.sev {
                    0 => green,
                    1 => amber,
                    _ => red,
                };
                egui::Frame::none()
                    .fill(th.card)
                    .rounding(18.0)
                    .inner_margin(Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            let ig = match c.sev {
                                0 => ic::CHECK_CIRCLE,
                                1 => ic::WARNING,
                                _ => ic::ERROR,
                            };
                            ui.label(RichText::new(ig).font(icon_font(17.0)).color(col));
                            ui.label(RichText::new(c.name.clone()).font(bold_id(13.0)).color(th.text));
                            ui.label(RichText::new(c.detail.clone()).color(th.dim2));
                        });
                        if !c.fix.is_empty() {
                            ui.label(RichText::new(format!("Fix: {}", c.fix)).monospace().size(12.0).color(col));
                        }
                    });
                ui.add_space(4.0);
            }

            ui.add_space(16.0);
            ui.label(RichText::new("Last mpv / yt-dlp output").font(bold_id(16.0)).color(th.text));
            let mt = mpv_log_tail(30);
            ui.label(
                RichText::new(if mt.is_empty() { "(nothing yet - play a song)".to_string() } else { mt })
                    .monospace()
                    .size(11.5)
                    .color(th.dim2),
            );

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Log").font(bold_id(16.0)).color(th.text));
                ui.add_space(8.0);
                if chip(ui, th, "", "All", filter == 0).clicked() { filter = 0; }
                if chip(ui, th, ic::WARNING, "Warnings + errors", filter == 1).clicked() { filter = 1; }
                if chip(ui, th, ic::ERROR, "Errors", filter == 2).clicked() { filter = 2; }
            });
            ui.add_space(4.0);
            let shown: Vec<&LogEntry> = logs.iter().rev().filter(|e| e.level >= filter).take(400).collect();
            if shown.is_empty() {
                ui.label(RichText::new("Nothing logged at this level.").color(th.dim));
            }
            for e in shown {
                let col = match e.level {
                    0 => th.dim2,
                    1 => amber,
                    _ => red,
                };
                let tag = ["INFO", "WARN", "ERR "][e.level.min(2) as usize];
                ui.label(
                    RichText::new(format!("{}  {}  [{}]  {}", e.t, tag, e.src, e.msg))
                        .monospace()
                        .size(11.5)
                        .color(col),
                );
            }
        });
        ui.data_mut(|d| d.insert_temp(fid, filter));
    }

    /// Settings, Listening stats and Debug logs share one page with tabs, so
    /// the sidebar stays slim. The active tab follows `self.view`.
    fn page_system_tabs(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        let (tab, title) = match self.view {
            View::Stats => (1, "Listening stats"),
            View::Logs => (2, "Debug logs"),
            _ => (0, "Settings"),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(bold_id(28.0)).color(th.text));
            if self.loading && tab == 0 {
                ui.add_space(8.0);
                spin(ui, th);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.pill(ui, "Debug logs", tab == 2).clicked() && tab != 2 {
                    self.go(ctx, View::Logs);
                }
                if self.pill(ui, "Listening stats", tab == 1).clicked() && tab != 1 {
                    self.go(ctx, View::Stats);
                }
                if self.pill(ui, "General", tab == 0).clicked() && tab != 0 {
                    self.go(ctx, View::Settings);
                }
            });
        });
        let msg = if !self.status.is_empty() { self.status.clone() } else { self.snap.error.clone() };
        if !msg.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(msg).color(th.accent));
        }
        ui.add_space(10.0);
        match tab {
            1 => self.page_stats(ui, ctx),
            2 => self.page_logs(ui, ctx),
            _ => self.page_settings(ui, ctx),
        }
    }

    /// A titled settings section rendered as one Material card.
    fn settings_group(ui: &mut egui::Ui, th: Theme, title: &str, f: impl FnOnce(&mut egui::Ui)) {
        egui::Frame::none().fill(th.card).rounding(24.0).inner_margin(Margin::same(20.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).font(serif_id(18.0)).color(th.text));
            ui.add_space(10.0);
            f(ui);
        });
        ui.add_space(12.0);
    }

    /// Setting row with an animated Material 3 switch and a short description.
    fn settings_toggle(ui: &mut egui::Ui, th: Theme, on: &mut bool, title: &str, sub: &str) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            let tw = (ui.available_width() - 70.0).max(140.0);
            ui.allocate_ui_with_layout(Vec2::new(tw, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).size(14.5).color(th.text));
                if !sub.is_empty() {
                    ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(th.dim)).wrap());
                }
            });
            if m3_switch(ui, th, on).changed() {
                changed = true;
            }
        });
        ui.add_space(12.0);
        changed
    }

    fn page_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(2.0);

            // ---------- Appearance ----------
            Self::settings_group(ui, th, "Appearance", |ui| {
                let mut pick = None;
                ui.horizontal_wrapped(|ui| {
                    for (i, t) in THEMES.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(126.0, 64.0), Sense::click());
                        let sel = self.cfg.theme == i;
                        let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
                        let sk = anim_bool(ui, resp.id.with("s"), sel);
                        let p = ui.painter().clone();
                        if k > 0.01 && !sel {
                            soft_shadow(&p, rect.shrink(4.0), 20.0, (60.0 * k) as u8, 3.0, 12.0);
                        }
                        p.rect_filled(rect, 20.0, lerp_col(t.panel, t.card, k));
                        if sk > 0.01 {
                            p.rect_stroke(rect, 20.0, Stroke::new(2.0_f32, t.accent.gamma_multiply(sk)));
                            p.circle_filled(rect.right_top() - Vec2::new(18.0, 18.0), 8.0 * sk, t.accent);
                        } else {
                            p.rect_stroke(rect, 20.0, Stroke::new(1.0_f32, lerp_col(t.card2, t.accent, 0.25 * k)));
                        }
                        p.circle_filled(Pos2::new(rect.left() + 24.0, rect.center().y), 10.0, t.accent);
                        p.text(Pos2::new(rect.left() + 42.0, rect.center().y), Align2::LEFT_CENTER, t.name,
                               FontId::proportional(14.0), t.text);
                        ripple(ui, &resp, rect, 20.0, t.accent);
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            pick = Some(i);
                        }
                    }
                });
                if let Some(i) = pick {
                    self.cfg.theme = i;
                    self.theme = THEMES[i];
                    apply_theme(ctx, &self.theme);
                    self.cfg.save();
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Interface scale").size(13.5).color(th.dim2));
                    let resp = ui.add_sized([260.0, 26.0], egui::Slider::new(&mut self.cfg.ui_scale, 80.0..=125.0).suffix("%").show_value(true));
                    if resp.changed() {
                        self.cfg.ui_scale_custom = true;
                        self.cfg.save();
                    }
                    ui.label(RichText::new("Ctrl + +  /  Ctrl + −  /  Ctrl + 0").size(11.5).color(th.dim));
                });
                let scale_note = if self.cfg.ui_scale_custom {
                    "Custom scale. Reset with Ctrl + 0 to a fixed 100%.".to_string()
                } else {
                    format!(
                        "Automatic: follows the display scale ({}%).",
                        (ctx.native_pixels_per_point().unwrap_or(1.0) * 100.0).round()
                    )
                };
                ui.label(RichText::new(scale_note).size(11.5).color(th.dim));
                if ui.input(|i| i.pointer.any_released()) {
                    self.cfg.save();
                }
                if Self::settings_toggle(ui, th, &mut self.cfg.compact_mode, "Compact layout", "Tighter spacing and smaller controls everywhere.") {
                    self.cfg.save();
                }
            });

            // ---------- Playback & startup ----------
            Self::settings_group(ui, th, "Playback & startup", |ui| {
                ui.label(RichText::new("Show this page when Rustym starts").size(13.5).color(th.dim2));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for (i, name) in ["Home", "Search", "Liked songs"].iter().enumerate() {
                        if self.pill(ui, name, self.cfg.start_view == i as u8).clicked() {
                            self.cfg.start_view = i as u8;
                            self.cfg.save();
                        }
                    }
                });
                ui.add_space(10.0);
                if Self::settings_toggle(ui, th, &mut self.cfg.autoplay, "Autoplay", "Keep the queue going with YouTube Music radio when it ends.") {
                    let _ = self.cmd.send(Cmd::Autoplay(self.cfg.autoplay));
                    self.cfg.save();
                }
                ui.label(RichText::new("Visualiser style").size(13.5).color(th.dim2));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for (i, n) in ["Bars", "Mirror", "Radial"].iter().enumerate() {
                        if self.pill(ui, n, self.cfg.viz == i).clicked() {
                            self.cfg.viz = i;
                            self.cfg.save();
                        }
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Lyrics timing offset").size(13.5).color(th.dim2));
                    if ui
                        .add_sized([240.0, 24.0], egui::Slider::new(&mut self.cfg.lyrics_offset, -3000..=3000).suffix(" ms"))
                        .drag_stopped()
                    {
                        self.cfg.save();
                    }
                });
                ui.label(RichText::new("Tempo, pitch, equaliser, reverb, normalisation and the sleep timer are under “Sound” in the player bar.").size(11.5).color(th.dim));
            });

            // ---------- Interface & window ----------
            Self::settings_group(ui, th, "Interface & window", |ui| {
                if Self::settings_toggle(ui, th, &mut self.cfg.clean_titles, "Short song titles", "Show the song name only. It removes “(Official Video)”, “- Artist” and other YouTube video title noise.") {
                    self.cfg.save();
                }
                if Self::settings_toggle(ui, th, &mut self.cfg.auto_show_lyrics, "Keep Lyrics enabled on startup", "The Lyrics button also updates this preference.") {
                    self.lyrics_enabled = self.cfg.auto_show_lyrics;
                    self.cfg.save();
                }
                if Self::settings_toggle(ui, th, &mut self.cfg.background, "Close to tray", "Closing the window keeps the music playing in the background (X11 and Wayland alike).") {
                    self.cfg.save();
                }
                if self.cfg.background {
                    let (txt, col) = if self.tray_ok {
                        ("● Tray icon available".to_string(), th.dim)
                    } else {
                        (
                            format!(
                                "● No system tray detected: the window still closes and music keeps playing; reopen it by launching Rustym again or running `rustym --show`. {}",
                                distro::tray_advice()
                            ),
                            th.accent,
                        )
                    };
                    ui.label(RichText::new(txt).size(12.0).color(col));
                }
                if Self::settings_toggle(ui, th, &mut self.cfg.start_minimised, "Start minimised", "Starts in the background with just the tray icon — nothing pops up on the desktop, at sign-in or when you launch it. Open the window from the tray.") {
                    self.cfg.save();
                }
                let auto_before = self.cfg.start_at_login;
                if Self::settings_toggle(ui, th, &mut self.cfg.start_at_login, "Launch automatically at sign-in", "Uses your desktop's XDG autostart entry.") {
                    match set_desktop_autostart(self.cfg.start_at_login) {
                        Ok(()) => {
                            self.cfg.save();
                            self.toast = Some((if self.cfg.start_at_login { "Desktop auto-start enabled" } else { "Desktop auto-start disabled" }.into(), Instant::now()));
                        }
                        Err(e) => {
                            self.cfg.start_at_login = auto_before;
                            self.toast = Some((format!("Could not update auto-start: {e}"), Instant::now()));
                        }
                    }
                }
                ui.label(RichText::new("Control from a terminal or keybindings: rustym --toggle | --play-pause | --next | --prev | --quit").size(11.5).color(th.dim));
            });

            // ---------- Account ----------
            Self::settings_group(ui, th, "Account", |ui| {
                if self.cfg.signed_in {
                    ui.horizontal(|ui| {
                        account_avatar(ui, th, &self.cfg.account_photo, &self.cfg.account_name, 44.0);
                        ui.vertical(|ui| {
                            let nm = if self.cfg.account_name.is_empty() { "Signed in to Google" } else { self.cfg.account_name.as_str() };
                            ui.label(RichText::new(nm).font(bold_id(15.0)).color(th.text));
                            ui.label(icon_text(ic::CHECK_CIRCLE, "Signed in", 12.0, th.accent));
                        });
                        ui.add_space(10.0);
                        if ui.add(m3_tonal(th, ic::LOGOUT, "Sign out")).clicked() {
                            self.sign_out();
                        }
                    });
                } else if self.login_waiting {
                    ui.horizontal(|ui| {
                        spin(ui, th);
                        ui.label(RichText::new("Waiting for you to finish signing in…").color(th.dim));
                        if chip(ui, th, ic::CLOSE, "Cancel", false).clicked() {
                            self.cancel_login();
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        if ui.add(m3_filled(th, ic::LOGIN, "Sign in with Google")).clicked() {
                            self.start_login(ctx);
                        }
                        if ui.add(m3_outlined(th, ic::SAVE, "Use cookies.txt")).clicked() {
                            self.use_cookie_file(ctx);
                        }
                    });
                }
                if !self.login_msg.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(&self.login_msg).size(12.0).color(th.accent));
                }
            });

            // ---------- Dependencies ----------
            Self::settings_group(ui, th, "Dependencies", |ui| {
                if !self.deps_loaded {
                    self.deps_info = engine::dep_report();
                    self.deps_loaded = true;
                }
                ui.label(
                    RichText::new("Runtime tools Rustym and mpv need for YouTube. Bundled and user-updated copies always beat the distro's.")
                        .size(11.5)
                        .color(th.dim),
                );
                ui.add_space(8.0);
                let green = Color32::from_rgb(80, 210, 130);
                let red = Color32::from_rgb(255, 92, 92);
                for (name, ver, path, missing) in &self.deps_info {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("●").color(if *missing { red } else { green }));
                        ui.label(RichText::new(*name).font(bold_id(13.5)).color(th.text));
                        ui.label(RichText::new(if *missing { "not found".into() } else { ver.clone() })
                            .size(13.0).color(if *missing { red } else { th.dim2 }));
                        if !path.is_empty() {
                            ui.label(RichText::new(path.clone()).monospace().size(11.0).color(th.dim));
                        }
                    });
                }
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!self.deps_busy, m3_filled(th, ic::UPDATE, "Update yt-dlp & deno")).clicked() {
                        self.deps_busy = true;
                        self.deps_report = "Downloading the newest yt-dlp and deno…".into();
                        self.bg(ctx, || Msg::Deps(engine::update_runtime_deps()));
                    }
                    if self.deps_busy {
                        ui.add_space(4.0);
                        spin(ui, th);
                        ui.label(RichText::new("Updating…").color(th.dim));
                    }
                });
                if !self.deps_report.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(&self.deps_report).monospace().size(11.5).color(th.dim2));
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Installs the newest yt-dlp and deno into Rustym's own tools folder (~/.local/bin on Linux, %APPDATA%\\rustym\\bin on Windows) — no root needed. They take priority over the system copies.")
                        .size(11.5)
                        .color(th.dim),
                );
            });
            ui.add_space(10.0);

            // ---------- Maintenance ----------
            Self::settings_group(ui, th, "Maintenance", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if ui.add(m3_tonal(th, ic::CLEAN, "Clear artwork cache")).clicked() {
                        self.img.forget_all();
                        let loaders = ctx.loaders();
                        loaders.include.forget_all();
                        for b in loaders.bytes.lock().iter() {
                            b.forget_all();
                        }
                        for l in loaders.texture.lock().iter() {
                            l.forget_all();
                        }
                        self.toast = Some(("Artwork cache cleared".into(), Instant::now()));
                    }
                    if ui.add(m3_tonal(th, ic::FAVORITE_BORDER, "Clear saved liked songs")).clicked() {
                        liked_cache_clear();
                        self.toast = Some(("Saved liked songs cleared".into(), Instant::now()));
                    }
                    if ui.add(m3_tonal(th, ic::SAVE, "Export local playlists")).clicked() {
                        self.export_playlists();
                    }
                    if ui.add(m3_tonal(th, ic::FOLDER, "Import local playlists")).clicked() {
                        self.import_playlists();
                    }
                    if ui.add(m3_tonal(th, ic::DELETE, "Clear listening stats")).clicked() {
                        store::clear();
                        self.toast = Some(("Listening stats cleared".into(), Instant::now()));
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new("The artwork cache keeps decoded cover art in RAM bounded; clearing it frees memory immediately if Rustym has been open for days.").size(11.5).color(th.dim));
                ui.label(RichText::new(format!("Playlists export file: {}", config_dir().join("playlists-export.json").display())).size(11.5).color(th.dim));
            });

            // ---------- About ----------
            Self::settings_group(ui, th, "About", |ui| {
                ui.label(
                    RichText::new(format!("Rustym v{}", env!("CARGO_PKG_VERSION")))
                        .font(serif_id(19.0))
                        .color(th.text),
                );
                ui.label(RichText::new("An ad-free YouTube Music player for Linux — pure Rust + egui on top of mpv and yt-dlp.").size(12.0).color(th.dim));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("License: GNU GPL v3.0").size(12.0).color(th.dim2));
                    let repo = "https://github.com/Jagan-Srinivasan/Rustym";
                    if ui.add(m3_tonal(th, ic::SAVE, "Copy project link").min_size(Vec2::new(0.0, 36.0))).clicked() {
                        ui.ctx().copy_text(repo.to_string());
                        self.toast = Some(("Project link copied".into(), Instant::now()));
                    }
                });
                ui.label(
                    RichText::new("Rustym is an unofficial third-party client. Not affiliated with or endorsed by Google or YouTube. Thanks to mpv, yt-dlp, egui and LRCLIB.")
                        .size(11.5)
                        .color(th.dim),
                );
                ui.add_space(8.0);
                if ui.add(m3_outlined(th, ic::STOP, "Quit Rustym")).clicked() {
                    self.cfg.save();
                    let _ = self.cmd.send(Cmd::Quit);
                }
            });
        });
    }
    
    fn main_panel(&mut self, ctx: &egui::Context) {
        let th = self.theme;
        // Page change: Material fade + tiny upward slide. Time based, so every
        // page (including Home at startup) always settles at full opacity.
        let now = ctx.input(|i| i.time);
        let k = ease_out((((now - self.page_started) / 0.28).clamp(0.0, 1.0)) as f32);
        if k < 1.0 {
            ctx.request_repaint();
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(th.bg).inner_margin(Margin::symmetric(26.0, 20.0)))
            .show(ctx, |ui| {
                self.top_bar(ui, ctx);
                ui.add_space(6.0);
                ui.scope(|ui| {
                    ui.set_opacity(0.35 + 0.65 * k);
                    ui.add_space((1.0 - k) * 12.0);
                    match self.view {
                        View::Home => self.page_home(ui, ctx),
                        View::Mix(i) => self.page_mix(ui, i),
                        View::Remote(i) => self.page_remote(ui, i),
                        View::Search => self.page_search(ui, ctx),
                        View::Liked => self.page_liked(ui, ctx),
                        View::Now => self.page_now(ui, ctx),
                        View::Playlists => self.page_playlists(ui, ctx),
                        View::Playlist(i) => self.page_playlist(ui, i),
                        View::Settings | View::Stats | View::Logs => self.page_system_tabs(ui, ctx),
                        View::Albums => self.page_cards(ui, ctx, 0),
                        View::Artists => self.page_cards(ui, ctx, 1),
                        View::History => self.page_history(ui, ctx),
                        View::Local => self.page_local(ui, ctx),
                        View::Detail => self.page_detail(ui, ctx),
                    }
                });
            });
    }

    /// Floating top bar: back navigation and a rounded search pill that jumps
    /// into the Search page (like the mock's top-right search field).
    fn top_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let th = self.theme;
        ui.horizontal(|ui| {
            // Back button, only when there is somewhere to go back to.
            if !self.back.is_empty() {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                let k = anim_bool(ui, resp.id.with("h"), resp.hovered());
                let p = ui.painter().clone();
                if k > 0.01 {
                    p.circle_filled(r.center(), 20.0, th.text.gamma_multiply(0.08 * k));
                }
                p.text(r.center(), Align2::CENTER_CENTER, ic::BACK, icon_font(22.0), lerp_col(th.dim2, th.text, k));
                if resp.clicked() {
                    if let Some(v) = self.back.pop() {
                        self.go(ctx, v);
                    }
                } else if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // The Search page has its own input; don't show the pill twice.
                if self.view == View::Search {
                    return;
                }
                let w = (ui.available_width() * 0.44).clamp(250.0, 440.0);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
                let hk = anim_bool(ui, resp.id.with("h"), resp.hovered());
                let p = ui.painter().clone();
                if hk > 0.01 {
                    soft_shadow(&p, rect.shrink(4.0), 22.0, (60.0 * hk) as u8, 3.0, 12.0);
                }
                p.rect_filled(rect, 22.0, lerp_col(th.card, th.card2, hk));
                p.rect_stroke(rect, 22.0, Stroke::new(1.0_f32, lerp_col(outline(th), th.accent, 0.25 * hk)));
                p.text(
                    Pos2::new(rect.left() + 18.0, rect.center().y),
                    Align2::CENTER_CENTER,
                    ic::SEARCH,
                    icon_font(20.0),
                    lerp_col(th.dim, th.accent, 0.4 * hk),
                );
                p.text(
                    Pos2::new(rect.left() + 40.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    "Search songs, artists, playlists…",
                    FontId::proportional(14.0),
                    th.dim,
                );
                ripple(ui, &resp, rect, 22.0, th.accent);
                if resp.clicked() {
                    self.go(ctx, View::Search);
                } else if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            });
        });
    }

    fn add_modal(&mut self, ctx: &egui::Context) {
        let Some(t) = self.adding.clone() else { return };
        let th = self.theme;
        let mut close = false;
        let mut chosen: Option<usize> = None;
        let mut create = false;
        let mut chosen_yt: Option<usize> = None;
        let mut create_yt = false;
        egui::Window::new("Add to playlist")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.label(icon_text(ic::PLAYLIST_ADD, &t.title, 16.0, th.text));
                ui.label(RichText::new("Add to playlist").size(12.0).color(th.dim));
                ui.add_space(10.0);
                for (i, p) in self.cfg.playlists.iter().enumerate() {
                    if ui
                        .add_sized(
                            [ui.available_width(), 42.0],
                            egui::Button::new(icon_text(ic::PLAYLIST_PLAY, &p.name, 14.0, th.text))
                                .fill(th.card)
                                .rounding(16.0),
                        )
                        .clicked()
                    {
                        chosen = Some(i);
                    }
                }
                if self.cfg.signed_in && !self.remote.is_empty() && t.local.is_empty() {
                    ui.add_space(10.0);
                    ui.label(RichText::new("YouTube Music playlists").font(bold_id(12.0)).color(th.dim));
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        for (i, r) in self.remote.iter().enumerate() {
                            if ui
                                .add_sized(
                                    [ui.available_width(), 40.0],
                                    egui::Button::new(icon_text(ic::PLAYLIST_PLAY, &r.title, 14.0, th.text))
                                        .fill(th.card)
                                        .rounding(16.0),
                                )
                                .clicked()
                            {
                                chosen_yt = Some(i);
                            }
                        }
                    });
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    egui::Frame::none()
                        .fill(th.card)
                        .rounding(20.0)
                        .inner_margin(Margin::symmetric(14.0, 6.0))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_pl)
                                    .hint_text("New playlist…")
                                    .frame(false)
                                    .desired_width(170.0),
                            );
                        });
                    if ui.add(m3_filled(th, ic::ADD, "Create & add").min_size(Vec2::new(0.0, 40.0))).clicked() {
                        create = true;
                    }
                });
                if self.cfg.signed_in && t.local.is_empty() && ui.add(m3_tonal(th, ic::ADD, "New YouTube Music playlist")).clicked() {
                    create_yt = true;
                }
                ui.add_space(8.0);
                if chip(ui, th, ic::CLOSE, "Cancel", false).clicked() {
                    close = true;
                }
            });
        if create && !self.new_pl.trim().is_empty() {
            self.cfg.playlists.push(Playlist { name: self.new_pl.trim().to_string(), tracks: vec![] });
            self.new_pl.clear();
            chosen = Some(self.cfg.playlists.len() - 1);
        }
        if let Some(i) = chosen {
            self.add_to_playlist(i, t.clone());
            close = true;
        }
        if let Some(i) = chosen_yt {
            self.add_to_yt(i, t.clone());
            close = true;
        }
        if create_yt && !self.new_pl.trim().is_empty() {
            let name = self.new_pl.trim().to_string();
            self.new_pl.clear();
            self.create_yt_playlist(name, vec![t.id.clone()]);
            close = true;
        }
        if close {
            self.adding = None;
        }
    }
}

impl eframe::App for Rustym {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Closing the window just ends this process; the background process keeps playing
        // (or quits, when "close to tray" is off).
        if self.view == View::Settings && self.tray_checked.elapsed() > Duration::from_secs(3) {
            self.tray_ok = tray_host_running();
            self.tray_checked = Instant::now();
        }

        // Image-cache janitor: release decoded images, GPU textures and raw
        // bytes for thumbnails that have not been drawn for a while.
        if self.img_t.elapsed() > Duration::from_secs(15) {
            self.img_t = Instant::now();
            let stale = self.img.forget_stale();
            if !stale.is_empty() {
                let loaders = ctx.loaders();
                for u in &stale {
                    loaders.include.forget(u);
                    for b in loaders.bytes.lock().iter() {
                        b.forget(u);
                    }
                    for l in loaders.texture.lock().iter() {
                        l.forget(u);
                    }
                }
            }
            // glibc keeps freed pages in the arena, so the RSS never came down
            // even after every cache released its buffers. Hand freed pages
            // back to the OS on every janitor pass.
            #[cfg(target_os = "linux")]
            unsafe {
                libc::malloc_trim(0);
            }
        }
        // The ~19 MB CJK fallback font is loaded lazily, the first time CJK
        // text can appear (new track, lyrics, typed text, account names…).
        // Checked on track changes and each janitor pass; the scan is cheap.
        if !CJK_FONTS_LOADED.load(SeqCst)
            && (self.cjk_check || self.img_t.elapsed() > Duration::from_secs(15))
        {
            self.cjk_check = false;
            let mut texts: Vec<&str> = Vec::new();
            if let Some(t) = &self.snap.current {
                texts.push(&t.title);
                texts.push(&t.artist);
                texts.push(&t.album);
            }
            texts.push(self.query.as_str());
            texts.push(self.cfg.account_name.as_str());
            for t in &self.tracks {
                texts.push(&t.title);
                texts.push(&t.artist);
            }
            for p in &self.cfg.playlists {
                texts.push(&p.name);
            }
            if let Some(l) = &self.lyrics {
                texts.push(&l.plain);
                for s in &l.synced {
                    texts.push(&s.text);
                }
            }
            if texts.iter().any(|s| font_cjk_needed(s)) {
                load_cjk_fonts(ctx);
            }
        }
        // Visualiser lifecycle: run the audio capture only while shown.
        if self.cfg.show_visualiser && self.viz.is_none() {
            self.viz = Some(spawn_viz());
        } else if !self.cfg.show_visualiser && self.viz.is_some() {
            stop_viz();
            self.viz = None;
        }

        // Follow the display's DPI scaling until the user picks a scale by hand.
        if !self.cfg.ui_scale_custom {
            if let Some(native) = ctx.native_pixels_per_point() {
                let want = auto_ui_scale(native);
                if (want - self.cfg.ui_scale).abs() > 0.01 {
                    self.cfg.ui_scale = want;
                    self.cfg.save();
                }
            }
        }
        // Apply the saved interface preferences before laying out this frame.
        ctx.set_zoom_factor((self.cfg.ui_scale / 100.0).clamp(0.80, 1.25));
        ctx.style_mut(|style| {
            style.spacing.item_spacing = if self.cfg.compact_mode { Vec2::new(7.0, 5.0) } else { Vec2::new(10.0, 8.0) };
            style.spacing.button_padding = if self.cfg.compact_mode { Vec2::new(10.0, 5.0) } else { Vec2::new(14.0, 7.0) };
        });
        self.pump(ctx);
        self.snap = self.shared.lock().unwrap().clone();
        let current_id = self.snap.current.as_ref().map(|t| t.id.clone()).unwrap_or_default();
        if !current_id.is_empty() && current_id != self.last_current_id {
            self.last_current_id = current_id;
            self.cjk_check = true; // new track: CJK may have appeared in the text
            self.back.clear();
            self.view = View::Now;
            self.label = "Now playing".into();
        }
        // Minimise only once, after the first backend snapshot has arrived.
        // Note: the window process never self-minimises any more. Wayland
        // compositors ignore an app's own minimize request before the window is
        // mapped (so "start minimised" looked broken — the window appeared
        // anyway), and a fresh window process spawned by the tray restore would
        // have minimised itself again, making "show window" look dead. The
        // background process owns this decision: with "Start minimised" it
        // simply never spawns the window at sign-in.
        self.update_levels();

        self.housekeeping(ctx);
        self.shortcuts(ctx);
        if self.view != self.last_view {
            self.last_view = self.view;
            self.page_started = ctx.input(|i| i.time);
        }
        self.sidebar(ctx);
        self.player(ctx);
        self.queue_panel(ctx);
        self.main_panel(ctx);
        self.add_modal(ctx);
        self.fx_window(ctx);
        self.help_window(ctx);
        self.toast_draw(ctx);

        let playing = self.snap.playing && !self.snap.paused;
        let ms = if self.view == View::Now && playing {
            33
        } else if playing {
            200
        } else {
            400
        };
        ctx.request_repaint_after(Duration::from_millis(ms));
    }
}

impl Drop for Rustym {
    fn drop(&mut self) {
        // Only the window is going away. The engine lives in the background process.
        self.cfg.save();
    }
}

const HELP: &str = "Rustym - ad-free YouTube Music player

USAGE: rustym [OPTION]

  (no option)     open the window (or raise the running one)
  --background    start without a window (tray only)
  --show          open / raise the window
  --hide          close the window, keep playing in the background
  --toggle        show if hidden, hide if shown
  --play-pause    toggle playback of the running instance
  --next, --prev  skip tracks in the running instance
  --quit          quit the running instance
  -V, --version   print the version

The control options talk to the running instance, so they work from any shell,
launcher or desktop keybinding on X11 and Wayland alike.";

/// Load the application icon (pink circle + music note) from the bundled PNG.
fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icons/rustym-192.png");
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    use image::GenericImageView;
    let (w, h) = img.dimensions();
    let rgba = img.into_rgba8().into_vec();
    Some(egui::IconData { rgba, width: w, height: h })
}

/// The window process: just the UI, connected to the background process that plays the music.
fn run_gui() -> ! {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([860.0, 520.0])
            .with_title("Rustym")
            .with_app_id("rustym")
            .with_icon(load_app_icon().unwrap_or_default()),
        // With vsync on, Wayland blocks the UI thread in swap_buffers while the window is
        // hidden / on another workspace, which makes some compositors show "Application Not Responding".
        vsync: false,
        ..Default::default()
    };
    let r = eframe::run_native("Rustym", opts, Box::new(|cc| Ok(Box::new(Rustym::new(cc)))));
    // Only the window ends here; the background process keeps the music going.
    stop_viz();
    if let Err(e) = r {
        eprintln!("rustym: {e}");
        log(2, "gui", format!("window error: {e}"));
        std::process::exit(1);
    }
    std::process::exit(0);
}

/// Desktop launchers do not always put ~/.local/bin (pip / yt-dlp release binary) or ~/.deno/bin
/// on PATH, even though a terminal does. Add them so mpv can always find yt-dlp and deno.
fn extend_path() {
    let home = engine::home_dir();
    // Managed copies of yt-dlp / deno win over the distro's, which is often
    // years old and gets 403s from YouTube: first the user-updated ones in
    // ~/.local/bin (Windows: %APPDATA%\rustym\bin), then the copies bundled
    // into the packages at /usr/lib/rustym and the folder of the executable
    // itself (Windows ships libmpv-2.dll and the tools there). Every child
    // process inherits this, including mpv.
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    let managed = engine::managed_bin_dir();
    if managed.is_dir() {
        dirs.push(managed);
    }
    for extra in [home.join(".local/bin"), "/usr/lib/rustym".into()] {
        if extra.is_dir() && !dirs.contains(&extra) {
            dirs.push(extra);
        }
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        if dir.is_dir() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs.extend(std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default());
    for extra in [home.join(".deno/bin"), home.join(".cargo/bin"), "/usr/local/bin".into()] {
        if extra.is_dir() && !dirs.contains(&extra) {
            dirs.push(extra);
        }
    }
    if let Ok(joined) = std::env::join_paths(dirs) {
        std::env::set_var("PATH", joined);
    }
}

// Release builds on Windows have no console. Attach to the calling terminal when
// options are given so `rustym --version`, `--help` and the control commands print.
#[cfg(windows)]
extern "system" {
    fn AttachConsole(process_id: u32) -> i32;
}

fn main() {
    #[cfg(all(windows, not(debug_assertions)))]
    if std::env::args_os().len() > 1 {
        unsafe {
            AttachConsole(u32::MAX);
        }
    }
    extend_path();
    let mut start_hidden = false;
    let mut gui_mode = false;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return;
            }
            "-V" | "--version" => {
                println!("rustym {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--gui" => gui_mode = true, // internal: the window process
            "--background" | "--hidden" => start_hidden = true,
            "--show" | "--toggle" | "--hide" | "--play-pause" | "--next" | "--prev" | "--quit" => {
                let word = a.trim_start_matches("--").replace('-', "");
                if send_instance(&word) {
                    return;
                }
                match a.as_str() {
                    "--show" | "--toggle" => {} // not running: start it normally
                    "--hide" | "--quit" => return,
                    _ => {
                        eprintln!("rustym is not running");
                        std::process::exit(1);
                    }
                }
            }
            other => {
                eprintln!("rustym: unknown option {other} (try --help)");
                std::process::exit(2);
            }
        }
    }
    if gui_mode {
        run_gui();
    }
    // Single instance: a second launch asks the running one to open its window.
    if start_hidden {
        if send_instance("ping") {
            return;
        }
    } else if send_instance("show") {
        return;
    }

    std::panic::set_hook(Box::new(|info| {
        log(2, "panic", format!("{info}"));
        eprintln!("rustym panic: {info}");
    }));
    log(0, "app", format!("Rustym {} starting", env!("CARGO_PKG_VERSION")));

    // Windows runs the UI and engine in one process (no tray/background split).
    #[cfg(target_os = "windows")]
    {
        run_gui();
        return;
    }

    // ----- background process: engine + tray + media keys + control socket; windows are child processes -----
    let cfg = Config::load();
    // "Start minimised": a cold start stays in the background with just the
    // tray icon, so nothing pops up on the desktop at sign-in (the autostart
    // entry runs `rustym --show`, so this must win over --show too). The window
    // process cannot reliably minimise itself on Wayland — compositors ignore
    // an app's own minimize request before the window is mapped — so not
    // opening the window at all is the dependable behaviour. If no tray shows
    // up within 10 s the fallback below still opens a window, so the person is
    // never left with nothing.
    let start_minimised = cfg.start_minimised;
    if start_minimised {
        start_hidden = true;
    }
    let (cmd, shared) = spawn_engine(cfg.volume, Arc::new(|| {}));
    let _ = cmd.send(Cmd::Shuffle(cfg.shuffle));
    let _ = cmd.send(Cmd::SetRepeat(cfg.repeat));
    let _ = cmd.send(Cmd::Autoplay(cfg.autoplay));
    let _ = cmd.send(Cmd::SetFx(cfg.fx.clone()));
    let win = Arc::new(WinCtl::new());
    mpris::spawn(cmd.clone(), shared.clone(), win.clone());
    #[cfg(target_os = "linux")]
    spawn_tray(cmd.clone(), win.clone());
    #[cfg(target_os = "linux")]
    listen_instance(win.clone(), cmd.clone(), shared);

    let started = Instant::now();
    let mut first = true;
    let mut child: Option<std::process::Child> = None;
    loop {
        // The window process ended (window closed)?
        if let Some(c) = child.as_mut() {
            if let Ok(Some(st)) = c.try_wait() {
                child = None;
                win.gui_open.store(false, SeqCst);
                if Config::load().background {
                    log(0, "app", format!("window closed ({st}); running in the background"));
                    warn_no_tray();
                } else {
                    break; // close-to-tray is off: closing the window quits Rustym
                }
            }
        }
        // Hide request (tray / CLI / media-key raise toggle): end the window process, keep running.
        if win.want_hide.swap(false, SeqCst) {
            if let Some(mut c) = child.take() {
                let _ = c.kill();
                let _ = c.wait();
                win.gui_open.store(false, SeqCst);
            }
        }
        let mut open_now = win.want_show.swap(false, SeqCst);
        if first {
            if !start_hidden {
                open_now = true;
            } else if TRAY_UP.load(SeqCst) {
                first = false; // the tray is there to restore the window: stay hidden
            } else if started.elapsed() > Duration::from_secs(10) {
                open_now = true; // no tray showed up: never leave the person with nothing
            }
        }
        if open_now && child.is_none() {
            first = false;
            match spawn_gui() {
                Ok(c) => {
                    child = Some(c);
                    win.gui_open.store(true, SeqCst);
                }
                Err(e) => {
                    eprintln!("rustym: could not start the window process: {e}");
                    log(2, "app", format!("could not start window process: {e}"));
                    if start_hidden && !TRAY_UP.load(SeqCst) {
                        break;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }

    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
    // Quit: the engine stops mpv, removes its sockets and ends the process.
    let _ = cmd.send(Cmd::Quit);
    std::thread::sleep(Duration::from_millis(500));
    cleanup();
    std::process::exit(0);
}
