//! The pages of the player window (2.0, `docs/player-spec.md`): album cards,
//! the album page, song tables, artists, genres, search, Now Playing with the
//! lyrics, and Settings with every function of the 1.x app.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Galley, Layout, Rect, RichText, Sense, Stroke, Ui};
use realhires::i18n::{self, tr_name, tr_text};
use realhires::musiclib::{self, Album, Track};
use realhires::playerstate;
use realhires::settings::Settings;

/// The Settings page's group of the add-ons (2.7, item 6), its last tab.
pub const ADDONS_GROUP: &str = "Add-ons";
/// 2.24 (issue #13 item 8): the player's own group after Add-ons (`profilewin.rs`; kept in
/// profiles.json, not settings.json)
pub const PROFILES_GROUP: &str = "Profiles";

/// 2.28: the tab that holds the quality checker's Scanning, Detection and Fixing groups and
/// Lyrics (the user's ask of 2026-12-10: "scanning, detection fixing, lyrics should fall under
/// same tab").
pub const SCAN_TAB: &str = n_!("Scanning and Lyrics");

/// The tabs of the Settings page, each with the groups of settings.json it shows (2.28: the
/// user asked for Profiles at the top and one tab for scanning, detection, fixing and lyrics).
pub const SETTINGS_TABS: &[(&str, &[&str])] = &[
    (PROFILES_GROUP, &[]),
    ("Library", &["Library"]),
    ("Playback", &["Playback"]),
    ("Appearance", &["Appearance"]),
    ("Scrobbling", &["Scrobbling"]),
    ("Network", &["Network"]),
    (SCAN_TAB, &["Scanning", "Detection", "Fixing", "Lyrics"]),
    ("Saved results", &["Saved results"]),
    ("Display", &["Display"]),
    ("Log", &["Log"]), // APK 1.2: Debug mode
    ("Updates", &["Updates"]),
    (ADDONS_GROUP, &[]),
];

/// The tab of the Settings page that shows `group` (a group of settings.json, or Add-ons or
/// Profiles), for `Player::settings_group`.
pub fn settings_tab_of(group: &str) -> usize {
    SETTINGS_TABS.iter().position(|(name, groups)| *name == group || groups.contains(&group)).unwrap_or(0)
}
use realhires::{n_, tr};

use crate::icons::{self, Icon};
use crate::pagesearch::of_count;
use crate::look::{self, Palette};
use crate::player::{cell_text, cover, fmt_time, LyricsLookup, NpHits, NpTab, Page, Player, ShownLyrics, SongCol};

/// One line of text, cut with "…" to `width`.
pub fn elided(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat::simple(font, color));
    job.wrap = egui::text::TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

/// The buttons of a Settings group: wrapped chips on the desktop, one row under the other on a
/// phone (APK 1.2, the user's screenshot of 2026-12-14: Settings → Library still had the
/// desktop's chips).
pub(crate) fn setting_actions<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    if crate::phone::is_phone(ui.ctx()) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui)
        })
        .inner
    } else {
        ui.horizontal_wrapped(add).inner
    }
}

/// A button of a Settings group: a chip on the desktop, a row as wide as the page with › at its
/// right on a phone (`setting_actions()`).
pub(crate) fn setting_button(ui: &mut Ui, label: impl Into<String>, enabled: bool) -> egui::Response {
    let label = label.into();
    if !crate::phone::is_phone(ui.ctx()) {
        return ui.add_enabled(enabled, egui::Button::new(label));
    }
    let pal = look::current(ui.ctx());
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
    if ui.is_rect_visible(rect) {
        if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
            ui.painter().rect_filled(rect, CornerRadius::same(8), pal.row_hover);
        }
        let color = if enabled { pal.text } else { pal.secondary };
        let galley = elided(ui, &label, look::text(15.0), color, rect.width() - 44.0);
        ui.painter().galley(pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0), galley, color);
        ui.painter().text(rect.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, "›", look::text(20.0), pal.secondary);
        let y = rect.bottom() - 0.5;
        ui.painter().hline(rect.left() + 10.0..=rect.right() - 10.0, y, egui::Stroke::new(1.0, pal.separator));
    }
    resp
}

/// Now Playing's Watch Music Video beside the title (2.6, 1q): the button's size, and the
/// gap between the title and it.
pub const VIDEO_BUTTON: f32 = 26.0;
pub const VIDEO_GAP: f32 = 8.0;

fn page_title(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(RichText::new(text).font(look::title(28.0)).color(pal.text));
    ui.add_space(12.0);
}

/// The picture of the folder card of the songs without a composer (genre) at the end of
/// their page (2.6, 1t): a folder in the accent colour, as the Folders page draws its
/// folders, on the theme's "Missing cover" colour.
pub(crate) fn folder_cover(p: &egui::Painter, rect: Rect, pal: &Palette) {
    p.rect_filled(rect, CornerRadius::same(8), pal.placeholder);
    icons::paint(p, Rect::from_center_size(rect.center(), rect.size() * 0.4), Icon::Folder, pal.accent);
}

/// The smallest width of the wide pill buttons (Play, Shuffle, New Playlist…).
pub(crate) const PILL_MIN_W: f32 = 110.0;

/// A filled accent button with an icon (Play, Shuffle), at least `PILL_MIN_W` wide.
pub(crate) fn pill(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str) -> egui::Response {
    pill_widget(ui, pal, Some(icon), label, true, true, true)
}

/// A rounded button without the minimum width of `pill()` (2.3: the Genres page's
/// Select, Merge…, Rename… and Done): filled with the accent colour, or the LCD grey
/// when `accent` is false; greyed out and not clickable when `enabled` is false.
pub(crate) fn pill_button(ui: &mut Ui, pal: &Palette, icon: Option<Icon>, label: &str, accent: bool, enabled: bool) -> egui::Response {
    pill_widget(ui, pal, icon, label, accent, enabled, false)
}

/// The gap between a pill button's icon (what it draws) and its text.
const PILL_GAP: f32 = 7.0;

/// The width of the Search page's album jackets and artist tiles (2.6), in points.
pub const SEARCH_TILE: f32 = 150.0;

/// 2.6 (1i): how wide the draggable edge between two column headings is, in points.
pub const COLUMN_EDGE: f32 = 9.0;

/// 2.6 (1i): the widths of a song table's columns in `usable` points.  Each column is
/// (its share of the free width, the width the user dragged it to, its smallest width).
/// A width the user set is kept and the other columns share what is left by their shares
/// (when every column has one, the last shares, so the table still fills the width); none
/// is narrower than its smallest width, and when the table is too narrow for the widths
/// set, those shrink (down to their smallest widths) once the sharing ones are at theirs.
pub fn fit_columns(usable: f32, cols: &[(f32, Option<f32>, f32)]) -> Vec<f32> {
    let n = cols.len();
    let mut shares: Vec<bool> = cols.iter().map(|c| c.1.is_none()).collect();
    if n > 0 && !shares.iter().any(|s| *s) {
        shares[n - 1] = true;
    }
    let set = |c: &(f32, Option<f32>, f32)| c.1.unwrap_or(0.0).max(c.2);
    let fixed: f32 = cols.iter().zip(&shares).filter(|(_, s)| !**s).map(|(c, _)| set(c)).sum();
    let left = (usable - fixed).max(0.0);
    // the sharing columns whose share would be below their smallest width get that width,
    // and the others share what is left, until every share is wide enough
    let mut at_min = vec![false; n];
    let (pool, weights) = loop {
        let pinned: f32 = (0..n).filter(|&i| at_min[i]).map(|i| cols[i].2).sum();
        let pool = (left - pinned).max(0.0);
        let weights: f32 = (0..n).filter(|&i| shares[i] && !at_min[i]).map(|i| cols[i].0).sum::<f32>().max(0.001);
        let below: Vec<usize> = (0..n).filter(|&i| shares[i] && !at_min[i] && pool * cols[i].0 / weights < cols[i].2).collect();
        let more = !below.is_empty();
        for i in below {
            at_min[i] = true;
        }
        if !more {
            break (pool, weights);
        }
    };
    let mut out: Vec<f32> = (0..n)
        .map(|i| match (shares[i], at_min[i]) {
            (false, _) => set(&cols[i]),
            (true, true) => cols[i].2,
            (true, false) => pool * cols[i].0 / weights,
        })
        .collect();
    // too narrow even so: the set widths shrink, down to their smallest widths
    let over = out.iter().sum::<f32>() - usable;
    if over > 0.0 {
        let room: f32 = (0..n).filter(|&i| !shares[i]).map(|i| out[i] - cols[i].2).sum();
        if room > 0.0 {
            let k = (over / room).min(1.0);
            for i in (0..n).filter(|&i| !shares[i]) {
                out[i] -= (out[i] - cols[i].2) * k;
            }
        }
    }
    out
}

/// 2.6 (1i): the smallest width of a column, so its heading (with a sort arrow) stays readable.
fn column_min(ui: &Ui, col: SongCol) -> f32 {
    (text_width(ui, &i18n::tr(col.info().0), &look::title(11.5)) + 22.0).max(32.0)
}

/// The one rounded button every page draws (Play, Shuffle, New Playlist…, Select, Done…):
/// `wide` is the Play/Shuffle size (an 18-pixel icon, at least `PILL_MIN_W` wide), else
/// a 14-pixel icon and the width of its content.  What is seen, the icon's ink, the gap
/// and the text's ink, is centred in the button (2.6, 1c: they were drawn from its left
/// edge, so a button wider than its content, as Play and Shuffle are with their short
/// texts, showed them at its left; and the icons' own margins differ).
pub(crate) fn pill_widget(ui: &mut Ui, pal: &Palette, icon: Option<Icon>, label: &str, accent: bool, enabled: bool, wide: bool) -> egui::Response {
    let font = look::title(13.0);
    // the icon's square and the padding on each side: the widths these buttons always had
    let (icon_px, pad) = if wide { (18.0, 11.5) } else { (14.0, 17.0) };
    let iw = if icon.is_some() { icon_px + if wide { 5.0 } else { 6.0 } } else { 0.0 };
    let w = iw + text_width(ui, label, &font) + 2.0 * pad;
    let w = if wide { w.max(PILL_MIN_W) } else { w };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let hovered = enabled && resp.hovered();
    let disabled = pal.disabled;
    let (fill, fg) = if accent {
        (if !enabled { disabled } else if hovered { pal.accent.gamma_multiply(0.85) } else { pal.accent }, pal.on_accent)
    } else {
        (if hovered { pal.hover } else { pal.lcd }, if enabled { pal.text } else { disabled })
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    let galley = ui.ctx().fonts_mut(|f| f.layout_no_wrap(label.to_string(), font, fg));
    let text_ink = if galley.mesh_bounds.is_positive() { galley.mesh_bounds } else { galley.rect };
    let (ink_l, ink_r) = icon.map_or((0.0, 0.0), |i| icons::ink_x(ui.ctx(), i, icon_px));
    let icon_w = if icon.is_some() { ink_r - ink_l + PILL_GAP } else { 0.0 };
    let left = rect.center().x - (icon_w + text_ink.width()) / 2.0;
    if let Some(icon) = icon {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(left - ink_l, rect.center().y), vec2(icon_px, icon_px)), icon, fg);
    }
    // vertically too by the text's ink, not its line box: the Japanese fallback font's line
    // box sits its glyphs 2.5 px high on macOS (found by CI on the Intel runner)
    let text_at = pos2(left + icon_w - text_ink.left(), rect.center().y - text_ink.center().y);
    ui.painter().galley(text_at, galley, fg);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub(crate) fn minutes(tracks: &[&Track]) -> String {
    let total: f64 = tracks.iter().map(|t| t.duration.max(0.0)).sum();
    let m = (total / 60.0).round() as i64;
    let songs = crate::style::count(tracks.len(), n_!("1 song"), n_!("{n} songs"));
    let time = if m >= 60 {
        tr!("{h} hr {m} min", h = m / 60, m = m % 60)
    } else {
        crate::style::count(m as usize, n_!("1 minute"), n_!("{n} minutes"))
    };
    tr!("{a}, {b}", a = songs, b = time)
}

/// 2.32: an album's quality on its page ("Hi-Res Lossless", "Lossless", "MP3 320 kbps", or since
/// 2.50.4 "Fake lossless"): the one most of its songs have (the better one of a tie), in the
/// language in use.
fn album_quality(tracks: &[&Track]) -> String {
    let mut counts: Vec<(String, usize, (i64, i64, bool, i64))> = vec![];
    for t in tracks {
        let q = crate::player::quality_label(t);
        let rank = musiclib::quality_sort(t);
        match counts.iter_mut().find(|c| c.0 == q) {
            Some(c) => {
                c.1 += 1;
                c.2 = c.2.max(rank);
            }
            None => counts.push((q, 1, rank)),
        }
    }
    counts.into_iter().max_by(|a, b| (a.1, a.2).cmp(&(b.1, b.2))).map(|c| c.0).unwrap_or_default()
}

/// What a piece of a link line opens (Now Playing, the LCD).
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Artist(String),
    Album,
}

/// What a link in a song list's cell opens: a genre of the Genre cell (2.6, 1d), and since
/// 2.9.1 (the user's ask) an artist of the Artist cell and the album of the Album cell.
#[derive(Clone, Debug, PartialEq)]
pub enum CellLink {
    Genre(String),
    Artist(String),
    Album,
}

pub(crate) fn text_width(ui: &Ui, text: &str, font: &FontId) -> f32 {
    ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x)
}

/// "Artist, Artist — Album" in pieces: each artist its own link, the album name a link when
/// `album_link`, the separators plain; cut with "…" to fit `width` (the shorter part keeps
/// its room), as the Python app's `artist_line()`.
pub fn artist_line(ui: &Ui, font: FontId, color: Color32, artists: &[String], album: &str, album_link: bool, width: f32) -> Vec<(Arc<Galley>, Option<Link>)> {
    // "Unknown Artist" / "Unknown Album" are shown in the language in use; the links keep the names
    let shown_names: Vec<String> = artists.iter().map(|a| crate::samenames::shown_name(a)).collect();
    let album = tr_name(album);
    let sep = " — ";
    let galley = |t: &str| ui.ctx().fonts_mut(|f| f.layout_no_wrap(t.to_string(), font.clone(), color));
    let joined = shown_names.join(", ");
    let (aw, sw, bw) = (text_width(ui, &joined, &font), text_width(ui, sep, &font), text_width(ui, album, &font));
    let (a_room, b_room) = if aw + sw + bw <= width {
        (aw, bw)
    } else {
        let room = (width - sw).max(0.0);
        if aw <= room / 2.0 {
            (aw, room - aw)
        } else if bw <= room / 2.0 {
            (room - bw, bw)
        } else {
            (room / 2.0, room / 2.0)
        }
    };
    let mut out = artist_pieces(ui, font.clone(), color, artists, a_room);
    out.push((galley(sep), None));
    out.push((elided(ui, album, font, color, b_room + 0.5), album_link.then_some(Link::Album)));
    out
}

/// "Artist, Artist" in pieces, each artist its own link and the commas plain, cut with "…"
/// to fit `a_room` (the artist part of `artist_line()`; 2.6, 1b: also the jacket's back).
pub fn artist_pieces(ui: &Ui, font: FontId, color: Color32, artists: &[String], a_room: f32) -> Vec<(Arc<Galley>, Option<Link>)> {
    let shown_names: Vec<String> = artists.iter().map(|a| crate::samenames::shown_name(a)).collect();
    let galley = |t: &str| ui.ctx().fonts_mut(|f| f.layout_no_wrap(t.to_string(), font.clone(), color));
    // a name with no room left is dropped with its ", ", and the name before it ends with "…"
    // ("June Harbor… — Album", never "June Harbor,  — Album"), as in the Python app
    let mut out: Vec<(Arc<Galley>, Option<Link>)> = vec![];
    let mut used = 0.0;
    let comma = text_width(ui, ", ", &font);
    for (i, (link, name)) in artists.iter().zip(&shown_names).enumerate() {
        let cw = if i > 0 { comma } else { 0.0 };
        let nw = text_width(ui, name, &font);
        if used + cw + nw <= a_room + 0.5 {
            if i > 0 {
                out.push((galley(", "), None));
            }
            out.push((galley(name), Some(Link::Artist(link.clone()))));
            used += cw + nw;
            continue;
        }
        let room = a_room - used - cw;
        if room > 12.0 {
            if i > 0 {
                out.push((galley(", "), None));
            }
            let mut g = elided(ui, name, font.clone(), color, room);
            if i + 1 < artists.len() && shown(&g) == *name {
                // egui's layout fits a name a fraction of a pixel wider than measured: it still
                // ends with "…", since more artists follow
                g = elided(ui, &format!("{name}…"), font.clone(), color, room);
            }
            out.push((g, Some(Link::Artist(link.clone()))));
        } else if i > 0 {
            let last = &shown_names[i - 1];
            let w = out.pop().map_or(0.0, |(g, _)| g.size().x) + (a_room - used);
            out.push((elided(ui, &format!("{last}…"), font.clone(), color, w + 0.5), Some(Link::Artist(artists[i - 1].clone()))));
        }
        break;
    }
    out
}

/// What a galley shows: its glyphs, with the "…" of an elided text (`Galley::text()` is the
/// whole text it was made from).
pub fn shown(g: &Galley) -> String {
    g.rows.iter().flat_map(|r| r.glyphs.iter().map(|gl| gl.chr)).collect()
}

/// Paints link pieces centred at `center` with `painter`; the links get the pointer cursor and
/// an underline on hover.  Returns the rectangles of the links and the link clicked.
pub fn paint_links(ui: &Ui, painter: &egui::Painter, pieces: Vec<(Arc<Galley>, Option<Link>)>, center: egui::Pos2, color: Color32, id: egui::Id) -> (Vec<(Rect, Link)>, Option<Link>) {
    let total: f32 = pieces.iter().map(|(g, _)| g.size().x).sum();
    let mut x = center.x - total / 2.0;
    let mut rects = vec![];
    let mut clicked = None;
    for (i, (g, link)) in pieces.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, center.y - g.size().y / 2.0), g.size());
        x += g.size().x;
        painter.galley(r.min, g, color);
        let Some(link) = link else { continue };
        let resp = ui.interact(r, id.with(i), Sense::click());
        if resp.hovered() {
            link_hover(ui, painter, r, color);
        }
        if resp.clicked() {
            clicked = Some(link.clone());
        }
        rects.push((r, link));
    }
    (rects, clicked)
}

/// A name under the pointer that is a link: underlined in its own colour, with the hand
/// pointer (the look of `paint_links()`; 2.6, 1b: shared with the jacket's back).
pub fn link_hover(ui: &Ui, painter: &egui::Painter, r: Rect, color: Color32) {
    painter.line_segment([pos2(r.left(), r.bottom() - 1.0), pos2(r.right(), r.bottom() - 1.0)], Stroke::new(1.0, color));
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
}

/// A genre field as links in a row (2.6, 1d): each genre of `parts` (`LibView::genre_parts()`)
/// its own link, the field's own separators plain between them, in `font` (None: the body
/// text) and `color`, underlined under the pointer with the hand pointer.  The caller puts it
/// in a horizontal layout.  Returns where each genre was drawn and the genre clicked.
pub fn genre_links(ui: &mut Ui, parts: &[(String, String)], font: Option<FontId>, color: Color32) -> (Vec<(Rect, String)>, Option<String>) {
    let text = |s: &str| {
        let t = RichText::new(s).color(color);
        match &font {
            Some(f) => t.font(f.clone()),
            None => t,
        }
    };
    ui.spacing_mut().item_spacing.x = 0.0;
    let (mut rects, mut clicked) = (vec![], None);
    for (sep, genre) in parts {
        if !sep.is_empty() {
            ui.label(text(sep));
        }
        let r = ui.add(egui::Label::new(text(genre)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.hovered() {
            ui.painter().line_segment([r.rect.left_bottom(), r.rect.right_bottom()], Stroke::new(1.0, color));
        }
        if r.clicked() {
            clicked = Some(genre.clone());
        }
        rects.push((r.rect, genre.clone()));
    }
    (rects, clicked)
}

/// Details' format line: "FLAC · 24-bit/96 kHz · 2,304 kbps" (lossy: "MP3 · 44.1 kHz · 320
/// kbps"); unknown parts are left out (Python `format_line()`).
pub fn format_line(t: &Track) -> String {
    let mut parts = vec![];
    if !t.codec.is_empty() {
        parts.push(t.codec.to_uppercase());
    }
    if t.sample_rate > 0 {
        let khz = crate::eqwin::khz(t.sample_rate);
        if t.is_lossy || t.bits == 0 {
            parts.push(khz);
        } else {
            let bits = if t.is_float { tr!("{n}-bit float", n = t.bits) } else { tr!("{n}-bit", n = t.bits) };
            parts.push(format!("{bits}/{khz}"));
        }
    }
    if t.bit_rate > 0 {
        let k = (t.bit_rate as f64 / 1000.0).round_ties_even() as i64;
        let digits = k.to_string();
        let mut grouped = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(c);
        }
        parts.push(format!("{grouped} kbps"));
    }
    if parts.is_empty() {
        "—".into()
    } else {
        parts.join(" · ")
    }
}

/// Now Playing's Details: (label, value) rows (Python `song_details()`). `verdict` is the
/// saved Quality check (verdict label, summary); `artists` the artists of the artist field.
/// The labels stay English (shown with `i18n::tr()`); the values are as shown.
pub fn song_details(t: &Track, album_tracks: usize, comment: &str, verdict: Option<&(String, String)>, artists: &[String]) -> Vec<(&'static str, String)> {
    let dash = |s: &str| if s.is_empty() { "—".to_string() } else { s.to_string() };
    let track_no = if t.track > 0 && album_tracks >= t.track as usize && album_tracks > 1 {
        tr!("{n} of {total}", n = t.track, total = album_tracks)
    } else if t.track > 0 {
        t.track.to_string()
    } else {
        "—".into()
    };
    let artist = if !artists.is_empty() && !t.artist.is_empty() { artists.join(", ") } else { t.artist.clone() };
    let mut rows = vec![
        (n_!("Title"), t.display_title()),
        (n_!("Artist"), dash(&artist)),
        (n_!("Album"), dash(&t.album)),
        (n_!("Album artist"), dash(&t.album_artist)),
        (n_!("Composer"), dash(&t.composer)),
        (n_!("Genre"), dash(&t.genre_field())),
        (n_!("Year"), dash(&t.year)),
        (n_!("Track"), track_no),
        (n_!("Disc"), if t.disc > 0 { t.disc.to_string() } else { "—".into() }),
        (n_!("Duration"), fmt_time(t.duration)),
        (n_!("Format"), format_line(t)),
        (n_!("File"), t.path.clone()),
    ];
    if !comment.trim().is_empty() {
        rows.push((n_!("Comment"), comment.trim().to_string()));
    }
    match verdict {
        None => rows.push((n_!("Quality check"), tr!("Not checked yet").into())),
        Some((v, why)) => {
            // the verdict's English label and the core's summary, in the language in use
            rows.push((n_!("Quality check"), i18n::tr(v).to_string()));
            if !why.is_empty() {
                rows.push((n_!("Why"), tr_text(why)));
            }
        }
    }
    rows
}

/// A segmented switch (Now Playing's Lyrics | Up Next | Details): a rounded panel in the LCD
/// colour, the chosen segment raised in the page colour (none when `value` is None: 2.6 1j,
/// the lyrics hidden).  Returns the segment clicked, also the chosen one (Lyrics again hides
/// or shows the lyrics).
fn segmented<T: Copy + PartialEq>(ui: &mut Ui, pal: &Palette, options: &[(T, &str)], value: Option<T>) -> Option<T> {
    let font = look::title(13.0);
    // the labels are English, shown in the language in use
    let seg = options.iter().map(|(_, t)| text_width(ui, i18n::tr(t), &font)).fold(0.0, f32::max) + 30.0;
    let (rect, _) = ui.allocate_exact_size(vec2(seg * options.len() as f32 + 4.0, 30.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(9), pal.lcd);
    let mut chosen = None;
    for (i, (key, text)) in options.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left() + 2.0 + i as f32 * seg, rect.top() + 2.0), vec2(seg, 26.0));
        let resp = ui.interact(r, ui.scope_id().with(("segment", i)), Sense::click());
        let on = Some(*key) == value;
        if on {
            ui.painter().rect_filled(r, CornerRadius::same(7), pal.bg);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(7), pal.hover);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, i18n::tr(text), font.clone(), if on { pal.text } else { pal.secondary });
        if resp.clicked() {
            chosen = Some(*key);
        }
    }
    chosen
}

/// Lyrics only (2.3): the lyrics this many pixels larger than the chosen size.
pub const LYRICS_WIDE_EXTRA: i64 = 4;
/// Now Playing's Details: the values' column at most this wide (2.3).
const DETAILS_VALUE_W: f32 = 420.0;

/// A filled pill with white text (the "Back to the current line" button), at `rect`.
fn floating_pill(ui: &mut Ui, pal: &Palette, rect: Rect, label: &str, id: egui::Id) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let fill = if resp.hovered() { pal.accent.gamma_multiply(0.85) } else { pal.accent };
    ui.painter().rect_filled(rect, CornerRadius::same(16), fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, look::title(13.0), Color32::WHITE);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

/// APK 1.2: where `np_lyrics()` marks that the phone's ✕ over the lyrics was tapped.
fn phone_lyrics_close_id() -> egui::Id {
    egui::Id::NULL.with("phone-lyrics-close")
}

/// APK 1.2: whether the ✕ over the phone's full-screen lyrics was tapped since the last call
/// (the player then shows the cover again).
pub(crate) fn phone_lyrics_closed(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(phone_lyrics_close_id())).unwrap_or(false)
}

impl Player {
    pub fn content(&mut self, ui: &mut Ui, pal: &Palette) {
        let page = self.page.clone();
        let needs_songs = !matches!(
            page,
            Page::Settings | Page::NowPlaying | Page::Quality | Page::Library | Page::Stats | Page::StatsDetails
                | Page::MostPlayed | Page::GenrePlays(_) | Page::Playlists | Page::Playlist(_) | Page::RecentlyPlayed
                | Page::Network(_) | Page::Home | Page::Equalizer | Page::Addon(_)
        );
        if self.state.layout.skinhead() {
            self.skinhead_tabs(ui, pal); // 2.11: Library's tabs above their pages (`skinhead.rs`)
        }
        if self.lib.tracks.is_empty() && needs_songs {
            self.empty_library(ui, pal);
            return;
        }
        self.table_playlist = None;
        match page {
            // 2.11: the Mainstream layout's chips other than All (`rail.rs`)
            // APK 1.1: the Mainstream layout's own phone pages (`phonemain.rs`)
            Page::Home if self.main_phone() && crate::phone::is_phone(ui.ctx()) => self.main_home(ui, pal),
            Page::Library if self.main_phone() && crate::phone::is_phone(ui.ctx()) => self.main_library(ui, pal),
            Page::Search if self.main_phone() && crate::phone::is_phone(ui.ctx()) => self.main_search(ui, pal),
            Page::Library if self.state.layout.mainstream() && self.rail.chip != "all" => self.library_chip_page(ui, pal),
            Page::Library => self.library_home(ui, pal),
            Page::Home => self.phone_home(ui, pal), // issue #13 item 9
            Page::Equalizer => crate::eqwin::eq_page(self, ui, pal),
            Page::Recent => {
                let all = self.lib.recent.clone();
                self.album_cards_page(ui, pal, tr!("Recently Added"), "recent", &all);
            }
            Page::Albums => {
                // 2.10: the pinned albums first; 2.35: in the order chosen
                let all = self.albums_in_order();
                self.album_cards_page(ui, pal, tr!("Albums"), "albums", &all);
            }
            Page::Album(key) => self.album_page(ui, pal, &key),
            Page::Addon(id) => self.addon_page(ui, pal, &id), // 2.56 (one without a page: `go` opens its stage)
            Page::Artists => self.group_grid(ui, pal, "artists"),
            Page::AlbumArtists => self.group_grid(ui, pal, "album_artists"),
            Page::Genres => self.group_grid(ui, pal, "genres"),
            Page::Years => self.group_grid(ui, pal, "years"),
            Page::Composers => self.group_grid(ui, pal, "composers"),
            Page::Group(kind, name) => self.group_item_page(ui, pal, kind, &name),
            Page::AllSongs => {
                // sorted once, not every frame: that made scrolling a big library lag
                let sort = Some(self.song_sort);
                let all = self.cached_list("all", sort, |p| {
                    // 2.28: without the audiobooks (they have their own page)
                    let sorted: Vec<String> = p.sorted_songs(p.music_songs()).iter().map(|t| t.path.clone()).collect();
                    p.state.pinned_first("song", &sorted, |s| s.clone()) // 2.10: the pinned songs first
                });
                // 2.6 (1ac): the songs the page's search box keeps (worked out once per text)
                let list = self.filter_songs("all", all.clone());
                let count = self.page_filtering().then(|| of_count(list.len(), all.len(), "song"));
                self.search_title(ui, pal, tr!("All Songs"), count);
                if list.is_empty() {
                    self.nothing_matches(ui, pal);
                    return;
                }
                ui.horizontal(|ui| {
                    if pill(ui, pal, Icon::Play, tr!("Play")).clicked() {
                        self.play_in_order(list.to_vec(), "All Songs");
                    }
                    if pill(ui, pal, Icon::Shuffle, tr!("Shuffle")).clicked() {
                        self.shuffle_list(list.to_vec(), "All Songs");
                    }
                    // Android 1.6.0: the Skin Head layout's Sort on a phone (`phonethemes.rs`)
                    if self.state.layout.skinhead() && crate::phone::is_phone(ui.ctx()) {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.skinhead_song_sort(ui, pal));
                    }
                });
                ui.add_space(10.0);
                self.song_table(ui, pal, &list, "All Songs", true);
            }
            Page::Folders(folder) => self.folders_page(ui, pal, folder),
            Page::Playlists => self.playlists_page(ui, pal),
            Page::Playlist(id) => self.playlist_page(ui, pal, &id),
            Page::Liked | Page::Disliked => {
                let liked = page == Page::Liked;
                // the English name is the queue's (and the table's id); shown translated
                let title = if liked { "Liked Songs" } else { "Disliked Songs" };
                let sort = Some(self.song_sort);
                let id = if liked { "liked" } else { "disliked" };
                let all = self.cached_list(id, sort, |p| {
                    let songs: Vec<&Track> = if liked {
                        p.liked_songs()
                    } else {
                        p.lib.tracks.iter().filter(|t| p.state.is_disliked(&t.path)).collect()
                    };
                    p.sorted_songs(songs).iter().map(|t| t.path.clone()).collect()
                });
                let list = self.filter_songs(id, all.clone()); // 2.6 (1ac)
                let count = self.page_filtering().then(|| of_count(list.len(), all.len(), "song"));
                self.search_title(ui, pal, i18n::tr(title), count);
                if list.is_empty() && !all.is_empty() {
                    self.nothing_matches(ui, pal);
                } else if list.is_empty() {
                    let hint = if liked {
                        tr!("Songs you like appear here. Click the heart next to a song, or in the playback bar while it plays.")
                    } else {
                        tr!("Songs you dislike appear here, and shuffling leaves them out. Dislike a song with the thumbs-down button in the playback bar or from a song's menu.")
                    };
                    ui.label(RichText::new(hint).color(pal.secondary));
                } else {
                    ui.horizontal(|ui| {
                        if pill(ui, pal, Icon::Play, tr!("Play")).clicked() {
                            self.play_in_order(list.to_vec(), title);
                        }
                        if liked && pill(ui, pal, Icon::Shuffle, tr!("Shuffle")).clicked() {
                            self.shuffle_list(list.to_vec(), title);
                        }
                    });
                    ui.add_space(10.0);
                    self.song_table(ui, pal, &list, title, true);
                }
            }
            Page::Audiobooks => self.autolist_page(ui, pal, true), // 2.28
            Page::Instrumental => self.autolist_page(ui, pal, false),
            Page::RecentlyPlayed => self.recently_played_page(ui, pal),
            Page::Stats => self.stats_page(ui, pal),
            Page::StatsDetails => self.stats_details_page(ui, pal),
            Page::MostPlayed => self.most_played_page(ui, pal),
            Page::GenrePlays(genre) => self.genre_plays_page(ui, pal, &genre),
            Page::Search => self.search_page(ui, pal),
            Page::NowPlaying => self.now_playing(ui, pal),
            Page::Settings => self.settings_page(ui, pal),
            Page::Quality => {}
            Page::Tab(name) => self.tab_page(ui, pal, &name),
            Page::Place(key) => self.place_page(ui, pal, &key),
            Page::Moods => self.moods_page(ui, pal),
            Page::Mood(kind, label) => self.mood_page(ui, pal, kind, &label),
            Page::ForYou => self.foryou_page(ui, pal), // 2.5
            Page::Mix(id) => self.mix_page(ui, pal, &id),
            Page::SongMap => self.songmap_page(ui, pal), // 2.9 (item 11)
            Page::Network(key) => self.network_page(ui, pal, &key), // 2.13 (item 10)
        }
    }

    fn empty_library(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(ui.available_height() * 0.3);
        ui.vertical_centered(|ui| {
            icons::paint(ui.painter(), Rect::from_center_size(ui.cursor().center_top() + vec2(0.0, 30.0), vec2(64.0, 64.0)), Icon::Note, pal.secondary);
            ui.add_space(72.0);
            if let Some(s) = self.library_status() {
                ui.label(RichText::new(s).font(look::title(18.0)).color(pal.text));
                return;
            }
            let has_folders = !self.scanner.cfg.library_folders.is_empty();
            let head = if has_folders { tr!("No songs found in your music folders") } else { tr!("Add your music folder in Settings to start") };
            ui.label(RichText::new(head).font(look::title(18.0)).color(pal.text));
            ui.add_space(6.0);
            ui.label(
                RichText::new(tr!(
                    "{app} plays your music and checks whether its hi-res and lossless files are real.",
                    app = realhires::APP_NAME
                ))
                .color(pal.secondary),
            );
            ui.add_space(14.0);
            if pill(ui, pal, Icon::Albums, tr!("Choose a music folder…")).clicked() {
                self.add_library_folder();
            }
        });
    }

    pub fn album_card(&mut self, ui: &mut Ui, pal: &Palette, album: usize, size: f32) {
        // 2.6 (1o): on the Albums page the cards are chosen, merged and dragged onto each other
        // as genres are (`renaming.rs`, `genredrag.rs`)
        let multi = crate::renaming::select_kind(&self.page) == Some("albums");
        // on a phone a finger dragging a card scrolls the page (the user's report of 2026-12-11:
        // scrolling moved albums onto others); merging is in the card's menu (press and hold)
        let draggable = multi && !crate::phone::is_phone(ui.ctx());
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size + 44.0), if draggable { Sense::click_and_drag() } else { Sense::click() });
        if !ui.is_rect_visible(rect) {
            return;
        }
        let a = &self.lib.albums[album];
        let key = a.key.clone();
        let (title, artist) = (a.title.clone(), a.artist.clone());
        let tex = self.covers.get(&key, &self.lib.album_paths[album]);
        let crect = Rect::from_min_size(rect.min, vec2(size, size));
        let drag = if multi { self.genre_card(ui, &resp, crect, "albums", &key, &[album]) } else { Default::default() };
        if drag.target {
            // the dragged albums would be merged into this one: its cover larger, in a ring
            let big = crect.expand(size * (crate::genredrag::GROW - 1.0) / 2.0);
            let painter = crate::genredrag::target_painter(ui, crect);
            cover(&painter, big, tex.as_ref(), &title, 8);
            painter.rect_stroke(big, CornerRadius::same(8), Stroke::new(3.0, pal.accent), egui::StrokeKind::Inside);
        } else {
            cover(ui.painter(), crect, tex.as_ref(), &title, 8);
        }
        if self.album_hidden_here(&key) {
            crate::hidealbums::paint_hidden(ui, crect, pal); // 2.42
        }
        if let Some(c) = self.label_of("album", &key) {
            crate::labels::paint_cover_dot(ui.painter(), crect, c, pal); // 2.3: its colour label
        }
        if self.is_pinned("album", &key) {
            crate::pins::paint_card_pin(ui.painter(), crect); // 2.10: pinned to the top
        }
        let is_sel = multi && self.group_selected.iter().any(|s| *s == key);
        if is_sel {
            let ring = crate::genredrag::target_painter(ui, crect);
            ring.rect_stroke(crect.expand(3.0), CornerRadius::same(10), Stroke::new(3.0, pal.accent), egui::StrokeKind::Inside);
            let c = crect.right_top() + vec2(-20.0, 20.0);
            ui.painter().circle_filled(c, 13.0, pal.accent);
            icons::paint(ui.painter(), Rect::from_center_size(c, vec2(16.0, 16.0)), Icon::Check, Color32::WHITE);
        } else if resp.hovered() && !drag.busy {
            ui.painter().rect_filled(crect, CornerRadius::same(8), Color32::from_black_alpha(40));
            let play = Rect::from_center_size(crect.left_bottom() + vec2(24.0, -24.0), vec2(32.0, 32.0));
            ui.painter().circle_filled(play.center(), 16.0, pal.accent);
            icons::paint(ui.painter(), play.shrink(7.0), Icon::Play, Color32::WHITE);
        }
        // 2.21 (item 19): played on 3 or more days in a row, a flame at the top right
        if !is_sel {
            let streak = self.album_streak(album);
            if streak > 0 {
                let r = crate::streaks::paint_cover_flame(ui.painter(), crect, false);
                crate::streaks::flame_tip(ui, r, ("album", &key), streak);
            }
        }
        let g = elided(ui, tr_name(&title), look::title(13.0), pal.text, size);
        ui.painter().galley(pos2(rect.left(), crect.bottom() + 6.0), g, pal.text);
        let g = elided(ui, tr_name(&artist), look::text(12.0), pal.secondary, size);
        ui.painter().galley(pos2(rect.left(), crect.bottom() + 24.0), g, pal.secondary);
        // issue #13 item 9: on a phone holding the card chooses it, and the ⋮ of the bar over
        // the cards opens the chosen card's menu (`select_head_phone()`), so a card has none
        let phone_multi = multi && crate::phone::is_phone(ui.ctx());
        if phone_multi {
            self.hold_selects(ui, &resp, &key);
        }
        let mac_menu = cfg!(target_os = "macos") && resp.clicked() && ui.input(|i| i.modifiers.ctrl && !i.modifiers.mac_cmd);
        if resp.clicked() && !mac_menu && !drag.busy {
            let quick = resp.interact_pointer_pos().is_some_and(|p| (p - (crect.left_bottom() + vec2(24.0, -24.0))).length() < 17.0);
            // select mode, or Ctrl-click (Cmd-click on macOS): select or unselect the card (1o)
            let toggle = multi && (self.group_select_mode || ui.input(|i| i.modifiers.command));
            if toggle {
                if is_sel {
                    self.group_selected.retain(|s| *s != key);
                } else {
                    self.group_selected.push(key.clone());
                }
            } else if quick {
                let paths: Vec<String> = self.lib.albums[album].tracks.iter().map(|t| t.path.clone()).collect();
                self.play_list(paths, None, &title);
            } else {
                self.group_selected.clear();
                self.open_album_card(&key); // with an add-on's scene when one shows them
            }
        }
        if phone_multi {
            return;
        }
        // APK 1.2: elsewhere a phone's held card pops the album's options out of it (not the
        // desktop's menu, the user's report of 2026-12-14)
        if crate::phone::is_phone(ui.ctx()) {
            self.phone_card_popup(&resp, pal, crate::phonealbum::HeroMenu::Album(key));
            return;
        }
        let menu = egui::Popup::context_menu(&resp);
        let menu = if mac_menu { menu.open_memory(Some(egui::SetOpenCommand::Bool(true))) } else { menu };
        menu.show(|ui| {
            if is_sel && self.group_selected.len() > 1 {
                let k = self.group_selected.len();
                let many = crate::renaming::merge_texts("albums").menu_many;
                if ui.button(crate::renaming::fill(many, &[("n", k.to_string())])).clicked() {
                    let keys = self.group_selected.clone();
                    self.ask_merge_albums(keys);
                    ui.close();
                }
                if ui.button(tr!("Clear selection")).clicked() {
                    self.group_selected.clear();
                    ui.close();
                }
            } else {
                self.album_menu(ui, album);
            }
        });
    }

    /// The right-click menu of an album card (every album grid) and the album
    /// page's "…" menu (2.3): Play, Shuffle, Play Next, Add to Queue, Album
    /// Properties…, Acquire Metadata… (the MusicBrainz window for the album), as
    /// the album page's buttons do, Get lyrics… (2.6, 1r: the Download synced lyrics
    /// window for its songs) and Change Cover… (the album's Cover window).
    pub fn album_menu(&mut self, ui: &mut Ui, album: usize) {
        let Some(a) = self.lib.albums.get(album) else {
            ui.close();
            return;
        };
        let title = a.title.clone();
        let paths: Vec<String> = a.tracks.iter().map(|t| t.path.clone()).collect();
        if ui.button(tr!("Play")).clicked() {
            if let Some(first) = paths.first().cloned() {
                self.play_list(paths.clone(), Some(&first), &title);
            }
            ui.close();
        }
        if ui.button(tr!("Shuffle")).clicked() {
            self.shuffle_list(paths.clone(), &title);
            ui.close();
        }
        if ui.button(tr!("Play Next")).clicked() {
            self.queue_songs(&paths, true);
            ui.close();
        }
        if ui.button(tr!("Add to Queue")).clicked() {
            self.queue_songs(&paths, false);
            ui.close();
        }
        self.hide_album_entry(ui, album); // 2.42
        self.same_name_entries(ui, album); // 2.62
        if self.menu_elsewhere(ui) {
            return; // 2.16
        }
        ui.separator();
        if ui.add_enabled(self.edit_info.is_none(), egui::Button::new(tr!("Album Properties…"))).clicked() {
            let a = self.lib.albums[album].clone();
            self.edit_album_info(&a);
            ui.close();
        }
        if ui.add_enabled(self.mb_win.is_none(), egui::Button::new(tr!("Acquire Metadata…"))).clicked() {
            let a = self.lib.albums[album].clone();
            self.musicbrainz_album(&a);
            ui.close();
        }
        // 2.6 (1o): merge the album into another (`renaming.rs`).  2.28 (the user's ask): no
        // Rename Album… any more, Album Properties… renames the album (its page follows,
        // `Player::remember_album_page()`)
        let key = self.lib.albums[album].key.clone();
        let free = self.tag_job.as_ref().is_none_or(|j| j.done());
        if ui.add_enabled(free, egui::Button::new(tr!("Merge into…"))).clicked() {
            self.ask_merge_albums(vec![key]);
            ui.close();
        }
        // 2.6 (1r): the Download synced lyrics window for every song of the album
        if ui.button(tr!("Get lyrics…")).clicked() {
            self.get_lyrics(paths.clone());
            ui.close();
        }
        // 2.6.1 (1bb): every song of the album without lyrics, marked as instrumental
        if ui.add_enabled(self.instrumental_rx.is_none(), egui::Button::new(tr!("Mark as Instrumental"))).clicked() {
            self.mark_songs_instrumental(paths.clone(), true);
            ui.close();
        }
        if ui.button(tr!("Change Cover…")).clicked() {
            if let Some(first) = paths.first() {
                self.open_cover_window(first);
            }
            ui.close();
        }
        if let Some(first) = paths.first().cloned() {
            self.search_cover_menu(ui, &first); // 2.5: MusicBrainz…, Google Images
        }
        if ui.add_enabled(self.tagtools.is_none(), egui::Button::new(tr!("Tag Tools…"))).clicked() {
            self.tag_tools(paths.clone(), title.clone(), &[]); // 2.5
            ui.close();
        }
        self.replaygain_entry(ui, &paths, &title); // 2.18 (item 5)
        self.convert_entry(ui, &paths, &title); // 2.19 (item 4)
        self.burn_entry(ui, &paths, &title); // 2.27 (item 3b)
        ui.separator();
        let key = self.lib.albums[album].key.clone();
        self.pin_entry(ui, "album", &key); // 2.10
        self.label_menu(ui, "album", &key); // 2.3
        self.addon_menu_of(ui, "albums", &key, &title, &paths); // 2.56
        // 2.6 (1ab): hide the album's songs, or move them to the Recycle Bin / Trash
        ui.separator();
        if ui.button(tr!("Remove from Library")).clicked() {
            self.remove_from_library(&paths);
            ui.close();
        }
        if ui.add_enabled(!self.delete_busy(), egui::Button::new(tr!("Delete Album…"))).clicked() {
            self.ask_delete(&paths, Some(&title));
            ui.close();
        }
    }

    /// Albums and Recently Added: the title with the search box (2.6, 1ac), "3 of 40
    /// albums" while it narrows the page, and the album cards it keeps.
    pub(crate) fn album_cards_page(&mut self, ui: &mut Ui, pal: &Palette, title: &str, id: &str, all: &[usize]) {
        let list = self.filter_albums(id, all);
        if crate::renaming::select_kind(&self.page) == Some("albums") {
            // 2.6 (1o): the Albums page's title row has Select, Rename… and Merge… as Genres' has
            let sub = if self.page_filtering() { of_count(list.len(), all.len(), "album") } else { crate::player::plural(all.len(), "album") };
            self.select_head(ui, pal, "albums", title, sub, list.len());
        } else {
            let count = self.page_filtering().then(|| of_count(list.len(), all.len(), "album"));
            self.search_title(ui, pal, title, count);
        }
        if list.is_empty() && !all.is_empty() {
            self.nothing_matches(ui, pal);
            return;
        }
        self.album_grid(ui, pal, &list);
    }

    pub(crate) fn album_grid(&mut self, ui: &mut Ui, pal: &Palette, albums: &[usize]) {
        let gap = 22.0;
        let width = ui.available_width();
        let cols = ((width + gap) / (180.0 + gap)).floor().max(1.0) as usize;
        let size = ((width + gap) / cols as f32 - gap).min(240.0);
        let rows = albums.len().div_ceil(cols);
        let multi = crate::renaming::select_kind(&self.page) == Some("albums"); // 2.6 (1o)
        if multi {
            self.genre_drag.begin_frame();
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("albums", self.page.title())).show_rows(
            ui,
            size + 44.0 + gap,
            rows,
            |ui, range| {
                for r in range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &a in albums.iter().skip(r * cols).take(cols) {
                            self.album_card(ui, pal, a, size);
                        }
                    });
                    ui.add_space(gap - ui.spacing().item_spacing.y);
                }
                if multi {
                    self.genre_drag_frame(ui, pal); // the ghost, the scrolling near the edges, the drop
                }
            },
        );
    }

    /// 2.61: `album_grid()` as a part of a page that scrolls as a whole (a composer's).
    fn album_rows_in_page(&mut self, ui: &mut Ui, pal: &Palette, albums: &[usize]) {
        let gap = 22.0;
        let width = ui.available_width();
        let cols = ((width + gap) / (180.0 + gap)).floor().max(1.0) as usize;
        let size = ((width + gap) / cols as f32 - gap).min(240.0);
        // (a row's height with the gap under it, less the spacing `rows_in_page()` adds)
        let rh = size + 44.0 + gap - ui.spacing().item_spacing.y;
        rows_in_page(ui, rh, albums.len().div_ceil(cols), &mut |ui, range| {
            for r in range {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &a in albums.iter().skip(r * cols).take(cols) {
                        self.album_card(ui, pal, a, size);
                    }
                });
                ui.add_space(gap - ui.spacing().item_spacing.y);
            }
        });
    }

    fn album_page(&mut self, ui: &mut Ui, pal: &Palette, key: &str) {
        let Some(&idx) = self.lib.album_index.get(key) else {
            // 2.6 (1o): a renamed or merged album's page waits for its files and the library
            if self.tag_job.as_ref().is_some_and(|j| !j.done()) || self.reading_library() {
                return;
            }
            self.go(Page::Albums);
            return;
        };
        if crate::phone::is_phone(ui.ctx()) {
            return self.phone_album_page(ui, pal, idx); // issue #13 item 9
        }
        if self.scene_ui(ui, pal, key, idx) {
            return; // an add-on's scene stands in the page's place (`addonscene.rs`)
        }
        // 2.32: the header stands on the colour of the cover, painted here once its height is known
        let backdrop = ui.painter().add(egui::Shape::Noop);
        // the back link and, at the right, the page's search box (2.6, 1ac)
        let mut back = false;
        self.search_row(ui, pal, |p, ui| {
            back = !p.back.is_empty() && back_link(ui, pal, tr!("Back")).clicked();
        });
        if back {
            self.go_back();
            return;
        }
        let a: Album = self.lib.albums[idx].clone();
        if self.album_sort_for() != key {
            // another album: in track order again
            self.set_album_sort_for(key);
        }
        // the columns the user chose for album pages (# first by default), in track order
        // until a heading is clicked
        let sort = self.album_sort;
        let all = self.cached_list(&format!("album:{key}"), sort, |_| {
            crate::player::sort_tracks(a.tracks.iter().collect(), sort).iter().map(|t| t.path.clone()).collect()
        });
        let list = self.filter_songs(&format!("album:{key}"), all.clone());
        let filtering = self.page_filtering();
        // Play and Shuffle: the album's songs in track order, those the search box keeps
        let paths: Vec<String> = a.tracks.iter().map(|t| t.path.clone()).filter(|p| !filtering || list.contains(p)).collect();
        // 2.32: the album's description from Wikipedia, when it is known
        self.webinfo.clear_rects();
        let about = self.album_about(&a);
        ui.horizontal(|ui| {
            // 2.5: a click opens the Cover window (the page is the album already), a right click
            // the cover's menu (Cover…, Change Cover…, Search Cover Online ▸)
            let (crect, cresp) = ui.allocate_exact_size(vec2(220.0, 220.0), Sense::click());
            let tex = self.covers.get(&a.key, &self.lib.album_paths[idx]);
            cover(ui.painter(), crect, tex.as_ref(), &a.title, 10);
            self.album_cover_rect = Some(crect);
            // 2.21 (item 19): the album's listening streak on its jacket
            let streak = self.album_streak(idx);
            if streak > 0 {
                let r = crate::streaks::paint_cover_flame(ui.painter(), crect, false);
                crate::streaks::flame_tip(ui, r, ("album-page", &a.key), streak);
            }
            if let Some(first) = paths.iter().find(|p| std::path::Path::new(p).is_file()).cloned() {
                if cresp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if cresp.clicked() {
                    self.open_cover_window(&first);
                }
                cresp.context_menu(|ui| self.cover_menu(ui, &first, false));
            }
            ui.add_space(22.0);
            ui.vertical(|ui| {
                // the lines beside the cover in its middle; with a description, from its top
                ui.add_space(if about.is_some() { 10.0 } else { 70.0 });
                ui.label(RichText::new(tr_name(&a.title)).font(look::title(26.0)).color(pal.text));
                // each artist of the field its own link to its page
                let names = self.lib.artists_of_album(&a);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (i, n) in names.iter().enumerate() {
                        if i > 0 {
                            ui.label(RichText::new(", ").font(look::title(18.0)).color(pal.secondary));
                        }
                        // "Unknown Artist" (an album without one) is shown translated
                        let r = ui.add(egui::Label::new(RichText::new(crate::samenames::shown_name(n)).font(look::title(18.0)).color(pal.accent)).sense(Sense::click()));
                        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if r.hovered() {
                            ui.painter().line_segment([r.rect.left_bottom(), r.rect.right_bottom()], Stroke::new(1.0, pal.accent));
                        }
                        if r.clicked() {
                            self.open_artist(n);
                        }
                    }
                });
                let refs: Vec<&Track> = a.tracks.iter().collect();
                // "Pop · 2020 · Hi-Res Lossless · 10 songs, 40 minutes": 2.6 (1d) each genre a link to
                // its page; 2.32 the quality most of its songs have
                let rest: Vec<String> =
                    [a.year.clone(), album_quality(&refs), minutes(&refs)].into_iter().filter(|s| !s.is_empty()).collect();
                let genres = self.lib.genre_parts(&a.genre);
                // wraps where a field of many genres is longer than the page (2.6, 1ah)
                ui.horizontal_wrapped(|ui| {
                    let (_, clicked) = genre_links(ui, &genres, None, pal.secondary);
                    let mut text = rest.join(" · ");
                    if !genres.is_empty() && !text.is_empty() {
                        text = format!(" · {text}");
                    }
                    ui.label(RichText::new(text).color(pal.secondary));
                    if let Some(g) = clicked {
                        self.open_genre(&g);
                    }
                });
                if filtering {
                    ui.label(RichText::new(of_count(list.len(), all.len(), "song")).color(pal.secondary));
                }
                ui.add_space(14.0);
                // wraps on a narrow page instead of running past its edge (2.3)
                ui.horizontal_wrapped(|ui| {
                    if pill(ui, pal, Icon::Play, tr!("Play")).clicked() && !paths.is_empty() {
                        self.play_in_order(paths.clone(), &a.title);
                    }
                    if pill(ui, pal, Icon::Shuffle, tr!("Shuffle")).clicked() && !paths.is_empty() {
                        self.shuffle_list(paths.clone(), &a.title);
                    }
                    ui.add_space(6.0);
                    if ui
                        .add_enabled(self.edit_info.is_none(), egui::Button::new(tr!("Album Properties…")))
                        .on_hover_text(tr!("Change the album, album artist, genre, release date… of all its songs"))
                        .clicked()
                    {
                        self.edit_album_info(&a);
                    }
                    if ui
                        .add_enabled(self.mb_win.is_none(), egui::Button::new(tr!("Acquire Metadata…")))
                        .clicked()
                    {
                        self.musicbrainz_album(&a);
                    }
                    // 2.3: the album's menu (as an album card's right-click menu, with Change Cover…)
                    let r = icons::button(ui, Icon::More, 28.0, false, true, tr!("More"));
                    self.album_more_rect = Some(r.rect);
                    egui::Popup::menu(&r).show(|ui| self.album_menu(ui, idx));
                });
                if let Some(e) = &about {
                    self.about_ui(ui, pal, &a.key, e);
                }
            });
        });
        crate::webinfo::paint_backdrop(ui, pal, backdrop, self.covers.colour(&a.key), ui.cursor().top() + 40.0);
        ui.add_space(18.0);
        if list.is_empty() {
            self.nothing_matches(ui, pal);
            return;
        }
        self.song_table_kind(ui, pal, &list, &a.title, "album", true);
    }

    /// The right-click menu of a song.
    pub fn song_menu(&mut self, ui: &mut Ui, path: &str) {
        self.song_menu_in(ui, path, &[]);
    }

    /// The right-click menu of a song that stands in the list `rows` (2.5: Tag Tools… can
    /// work on the whole list).  On a phone it leaves out the computer's tools (the user's choice
    /// of 2026-12-13: Check its quality, Convert, Burn to CD and the add-ons' commands; Tag Tools
    /// is not in it), and the rarer entries are under More (ReplayGain Scan stays, as the user
    /// asked); a phone's ⋯ of one song is `phone_song_popup()` instead.
    pub fn song_menu_in(&mut self, ui: &mut Ui, path: &str, rows: &[String]) {
        let phone = crate::phone::is_phone(ui.ctx());
        if ui.button(tr!("Play Next")).clicked() {
            self.queue_songs(&[path.to_string()], true);
            ui.close();
        }
        if ui.button(tr!("Add to Queue")).clicked() {
            self.queue_songs(&[path.to_string()], false);
            ui.close();
        }
        if self.foreign(path) {
            // 2.13 (item 10): a song of another computer is played here, never changed
            ui.separator();
            ui.label(RichText::new(tr!("A song of another computer: it plays here, and is changed only there.")).weak());
            return;
        }
        ui.separator();
        let liked = self.state.is_liked(path);
        if ui.button(if liked { tr!("Unlike") } else { tr!("Like") }).clicked() {
            self.toggle_like(path);
            ui.close();
        }
        let disliked = self.state.is_disliked(path);
        if ui.button(if disliked { tr!("Remove dislike") } else { tr!("Dislike") }).clicked() {
            self.toggle_dislike(path);
            ui.close();
        }
        ui.menu_button(tr!("Add to playlist"), |ui| {
            let lists: Vec<(String, String)> = self.state.playlists.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
            for (id, name) in lists {
                if ui.button(name).clicked() {
                    self.add_to_playlist(&id, &[path.to_string()]);
                    ui.close();
                }
            }
            if !self.state.playlists.is_empty() {
                ui.separator();
            }
            if ui.button(tr!("New Playlist…")).clicked() {
                self.ask_name(tr!("New Playlist"), tr!("New Playlist"), crate::player::NameAction::NewPlaylist(vec![path.to_string()]));
                ui.close();
            }
        });
        // 2.16: a song of another computer's library in use is liked and put in playlists (2.58:
        // moods, 2.59: audiobooks) there; its pins, labels and files stay that computer's
        let elsewhere = self.connlib.is_connected();
        if !elsewhere {
            self.pin_entry(ui, "song", path); // 2.10
        }
        if phone {
            self.home_pin_entry(ui, path); // issue #13 item 9: a phone's Home grid
        } else if !elsewhere {
            self.label_menu(ui, "song", path); // 2.3 (none on a phone)
        }
        self.mood_menu(ui, &[path.to_string()]); // 2.6 (1am): Add to Mood, Remove from this mood
        if !elsewhere && !phone {
            self.addon_menu(ui, &[path.to_string()]); // 2.7 (item 6): the add-ons' commands
        }
        if let Some(id) = self.table_playlist.clone() {
            ui.separator();
            if ui.button(tr!("Remove from this playlist")).clicked() {
                self.state.remove_from_playlist(&id, &[path.to_string()]);
                self.save_state();
                ui.close();
            }
            if ui.button(tr!("Move up")).clicked() {
                self.state.move_in_playlist(&id, path, -1);
                self.save_state();
                ui.close();
            }
            if ui.button(tr!("Move down")).clicked() {
                self.state.move_in_playlist(&id, path, 1);
                self.save_state();
                ui.close();
            }
            ui.separator();
        }
        // (on a phone not on that album's own page, which is already open)
        if let Some(key) = self.lib.album_of(path).map(|a| a.key.clone()).filter(|k| !phone || self.page != Page::Album(k.clone())) {
            if ui.button(tr!("Go to the album")).clicked() {
                self.go(Page::Album(key));
                ui.close();
            }
        }
        if elsewhere {
            self.audiobook_item(ui, &[path.to_string()]); // 2.59
            if ui.button(tr!("Properties…")).clicked() {
                self.open_connected_song(path); // 2.59: to read
                ui.close();
            }
            self.menu_elsewhere(ui);
            return;
        }
        let title = self.lib.track(path).map(|t| t.display_title()).unwrap_or_else(|| realhires::paths::file_name(path));
        // 2.6 (1e): Get lyrics…, Paste Lyrics…, Edit Lyrics…, Acquire Metadata…, Change Cover…,
        // Search Cover Online, Tag Tools… and Show in folder are in the tabs of Properties…
        if phone {
            // issue #13 item 9 (the user's choice of 2026-12-13): Properties…, then the rarer
            // entries under More, and none of the computer's tools (Check its quality, Convert,
            // Burn, the add-ons); ReplayGain Scan stays
            if ui.add_enabled(self.edit_info.is_none(), egui::Button::new(tr!("Properties…"))).clicked() {
                self.edit_song_info_in(path, rows);
                ui.close();
            }
            ui.menu_button(tr!("More"), |ui| {
                if ui.button(tr!("Mark as Instrumental")).clicked() {
                    self.mark_instrumental(path);
                    ui.close();
                }
                self.audiobook_item(ui, &[path.to_string()]);
                // (no music video or colour label on a phone, the user's words of 2026-12-14)
                self.replaygain_entry(ui, &[path.to_string()], &title);
            });
        } else {
            // 2.6 (1m): LRCGET's instrumental mark, by hand
            if ui.button(tr!("Mark as Instrumental")).clicked() {
                self.mark_instrumental(path);
                ui.close();
            }
            self.audiobook_item(ui, &[path.to_string()]); // 2.28: Add to / Remove from Audiobooks
            self.music_video_item(ui, path); // 2.6 (1q): a YouTube search in the browser
            if ui.add_enabled(self.edit_info.is_none(), egui::Button::new(tr!("Properties…"))).clicked() {
                self.edit_song_info_in(path, rows); // 2.6 (1as): Previous and Next through `rows`
                ui.close();
            }
            if ui.button(tr!("Check its quality")).clicked() {
                self.check_quality(&[path.to_string()]);
                ui.close();
            }
            // 2.18 (item 5): the song's track gain and peak written into it
            self.replaygain_entry(ui, &[path.to_string()], &title);
            self.convert_entry(ui, &[path.to_string()], &title); // 2.19 (item 4)
            self.burn_entry(ui, &[path.to_string()], &title); // 2.27 (item 3b)
        }
        // 2.6 (1ab): hide the song, or move it to the Recycle Bin / Trash
        let known = self.lib.track(path).is_some();
        let there = std::fs::symlink_metadata(path).is_ok();
        if known || there {
            ui.separator();
        }
        if known && ui.button(tr!("Remove from Library")).clicked() {
            self.remove_from_library(&[path.to_string()]);
            ui.close();
        }
        if there && ui.add_enabled(!self.delete_busy(), egui::Button::new(tr!("Delete Song…"))).clicked() {
            self.ask_delete(&[path.to_string()], None);
            ui.close();
        }
    }

    /// A table of songs (Songs, Liked Songs, a genre, search results) with the columns
    /// the user chose for song lists.
    /// The links of a song list's cell `v` (the text drawn for `col` of `t`), as byte ranges
    /// of `v`: each genre of the Genre cell (2.6, 1d), each artist of the Artist cell and the
    /// whole Album cell (2.9.1, the user's ask: they were plain text).
    fn cell_links(&self, t: &Track, col: SongCol, v: &str) -> Vec<(usize, usize, CellLink)> {
        match col {
            SongCol::Genre => musiclib::genre_spans(v, &self.lib.known_genres)
                .into_iter()
                .map(|(a, b)| (a, b, CellLink::Genre(v[a..b].to_string())))
                .collect(),
            SongCol::Artist => {
                let field = t.display_artist();
                if v != field {
                    // a name shown in the language in use ("Unknown Artist")
                    return vec![(0, v.len(), CellLink::Artist(field))];
                }
                let mut out = vec![];
                let mut at = 0;
                for (n, page) in self.lib.artist_pages_of(t) {
                    if let Some(i) = v[at..].find(n.as_str()) {
                        out.push((at + i, at + i + n.len(), CellLink::Artist(page)));
                        at += i + n.len();
                    }
                }
                out
            }
            SongCol::Album if !v.is_empty() && self.lib.album_of(&t.path).is_some() => vec![(0, v.len(), CellLink::Album)],
            _ => vec![],
        }
    }

    pub fn song_table(&mut self, ui: &mut Ui, pal: &Palette, list: &[String], name: &str, sortable: bool) {
        self.song_table_kind(ui, pal, list, name, "songs", sortable);
    }

    /// A table with the columns the user chose for this kind of list ("songs",
    /// "folders", "album"); a right click on its headings chooses them.
    pub fn song_table_kind(&mut self, ui: &mut Ui, pal: &Palette, list: &[String], name: &str, kind: &'static str, sortable: bool) {
        let cols: Vec<SongCol> = self.state.columns_of(kind).iter().filter_map(|c| SongCol::from_name(c)).collect();
        self.table(ui, pal, list, name, cols, Some(kind), sortable, None);
    }

    /// Recently Played: its own columns, with "Played" instead of Genre.
    pub fn song_table_ex(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        list: &[String],
        name: &str,
        sortable: bool,
        played: Option<&HashMap<String, f64>>,
    ) {
        let cols = vec![SongCol::Like, SongCol::Title, SongCol::Artist, SongCol::Album, SongCol::Played, SongCol::Time, SongCol::Quality];
        self.table(ui, pal, list, name, cols, None, sortable && played.is_none(), played);
    }

    /// A subfolder's row in the Folders page's list (2.4): the folder icon, its name and
    /// its number of songs; a click opens it (the path is returned).
    pub(crate) fn folder_row(&mut self, ui: &mut Ui, pal: &Palette, row: &(String, String, usize), i: usize, w: f32) -> Option<String> {
        let (path, name, n) = row;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, self.song_row_h()), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(5), pal.row_hover);
        } else if i % 2 == 1 {
            ui.painter().rect_filled(rect, CornerRadius::same(5), pal.zebra);
        }
        let p = ui.painter_at(rect);
        icons::paint(&p, Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 18.0)), Icon::Folder, pal.accent);
        // 2.13 (item 10): a folder of another computer whose number of songs is not known
        let count = if *n == crate::netpage::NO_COUNT { String::new() } else { crate::player::plural(*n, "song") };
        let c = p.text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, count, look::text(12.5), pal.secondary);
        let g = elided(ui, name, look::text(13.0), pal.text, (c.left() - rect.left() - 52.0).max(20.0));
        p.galley(pos2(rect.left() + 38.0, rect.center().y - g.size().y / 2.0), g, pal.text);
        resp.clicked().then(|| path.clone())
    }

    /// 2.6 (1i): the edge right of each heading but the last: the pointer turns into a
    /// left-right arrow on it, dragging it makes the column to its left wider or narrower
    /// (not below `column_min()`), and a double-click fits the column to the widest text it
    /// shows in the list.  The width is kept per kind of list in player.json (saved when
    /// the drag ends); the heading's menu's Reset columns forgets it.
    #[allow(clippy::too_many_arguments)]
    fn column_edges(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        kind: &'static str,
        name: &str,
        list: &[String],
        hrect: Rect,
        shown: &[SongCol],
        xs: &[f32],
        ws: &[f32],
        mins: &[f32],
    ) {
        for i in 0..shown.len().saturating_sub(1) {
            let col = shown[i];
            let x = hrect.left() + xs[i] + ws[i];
            let edge = Rect::from_center_size(pos2(x, hrect.center().y), vec2(COLUMN_EDGE, hrect.height()));
            if let Some(h) = self.col_heads.get_mut(i) {
                h.2 = Some(edge);
            }
            let resp = ui.interact(edge, ui.id().with(("song-edge", name, i)), Sense::click_and_drag());
            let dragging = self.col_drag.is_some_and(|d| d.0 == kind && d.1 == col);
            if resp.hovered() || dragging {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                ui.painter().line_segment([pos2(x, hrect.top() + 4.0), pos2(x, hrect.bottom() - 4.0)], Stroke::new(1.5, pal.secondary));
            }
            if resp.drag_started() {
                self.col_drag = Some((kind, col, ws[i]));
            }
            if resp.dragged() {
                if let Some((_, _, start)) = self.col_drag.filter(|d| d.0 == kind && d.1 == col) {
                    let dx = ui.input(|inp| inp.pointer.press_origin().zip(inp.pointer.latest_pos()).map(|(a, b)| b.x - a.x));
                    let width = (start + dx.unwrap_or(0.0)).max(mins[i]);
                    self.state.set_column_width(kind, col.name(), Some(width as f64));
                }
            }
            if resp.drag_stopped() {
                self.col_drag = None;
                self.save_state();
            }
            if resp.double_clicked() {
                let width = self.widest_cell(ui, list, col).max(mins[i]);
                self.state.set_column_width(kind, col.name(), Some(width as f64));
                self.save_state();
            }
        }
    }

    /// 2.6 (1i): the width that shows the widest text of a column in `list` whole (the
    /// rows draw it 4 points in, with 6 at its right), with the colour label's dot before
    /// a title that has one.
    fn widest_cell(&mut self, ui: &Ui, list: &[String], col: SongCol) -> f32 {
        let font = if col == SongCol::Title { look::text(13.0) } else { look::text(12.5) };
        let mut widest: f32 = 0.0;
        for path in list {
            let Some(t) = self.lib.track(path) else { continue };
            let text = cell_text(t, col);
            if text.is_empty() {
                continue;
            }
            let mut w = text_width(ui, &text, &font);
            if col == SongCol::Title && self.label_of("song", path).is_some() {
                w += crate::labels::DOT + 6.0;
            }
            if col == SongCol::Title && self.is_pinned("song", path) {
                w += crate::pins::ROW_PIN + 4.0; // 2.10
            }
            if col == SongCol::Title && self.state.layout.skinhead() {
                w += self.song_row_h() - 6.0 + 8.0; // 2.11: the cover before the title
            }
            widest = widest.max(w);
        }
        (widest + 12.0).ceil()
    }

    /// The heading's menu: a check item per column (Title stays) and Reset columns.
    fn columns_menu(&mut self, ui: &mut Ui, kind: &'static str) {
        let shown = self.state.columns_of(kind);
        let mut changed = false;
        for name in realhires::playerstate::SONG_COLUMNS {
            let Some(col) = SongCol::from_name(name) else { continue };
            let mut on = shown.iter().any(|c| c == name);
            let r = ui.add_enabled(name != "title", egui::Checkbox::new(&mut on, i18n::tr(col.info().1)));
            if r.changed() {
                self.state.toggle_column(kind, name);
                changed = true;
            }
        }
        ui.separator();
        if ui.button(tr!("Reset columns")).clicked() {
            self.state.reset_columns(kind);
            changed = true;
            ui.close();
        }
        if changed {
            self.save_state();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn table(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        list: &[String],
        name: &str,
        cols: Vec<SongCol>,
        kind: Option<&'static str>,
        sortable: bool,
        played: Option<&HashMap<String, f64>>,
    ) {
        // 2.4: the Folders page's subfolders, rows of the same list above the songs
        let folders = std::mem::take(&mut self.table_folders);
        let in_page = std::mem::take(&mut self.table_in_page);
        // issue #13 item 9: a phone's list (`phone.rs`): a row a finger can hit per song
        if crate::phone::is_phone(ui.ctx()) {
            self.phone_song_rows(ui, pal, list, name, &folders, played);
            return;
        }
        let w = ui.available_width();
        let rh = self.song_row_h(); // 2.5: comfortable or compact rows (the layout)
        let heart = cols.contains(&SongCol::Like);
        let heart_w = if heart { 30.0 } else { 6.0 };
        let shown: Vec<SongCol> = cols.iter().copied().filter(|c| *c != SongCol::Like).collect();
        let usable = w - heart_w;
        // 2.6 (1i): a width the user dragged a column to is kept, the others share the rest
        let mins: Vec<f32> = shown.iter().map(|c| column_min(ui, *c)).collect();
        let specs: Vec<(f32, Option<f32>, f32)> = shown
            .iter()
            .zip(&mins)
            .map(|(c, m)| (c.info().2, kind.and_then(|k| self.state.column_width(k, c.name())).map(|w| w as f32), *m))
            .collect();
        let ws = fit_columns(usable, &specs);
        let mut xs = vec![];
        let mut x = heart_w;
        for cw in &ws {
            xs.push(x);
            x += cw;
        }
        let sort = kind.map(|k| self.sort_of(k)).unwrap_or(Some(self.song_sort));
        let thumbs = self.state.layout.skinhead(); // 2.11: a cover before each title
        if list.is_empty() && !folders.is_empty() {
            // only subfolders: no headings
            let mut open = None;
            egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("songs", name)).show_rows(ui, rh, folders.len(), |ui, range| {
                for i in range {
                    if let Some(p) = self.folder_row(ui, pal, &folders[i], i, w) {
                        open = Some(p);
                    }
                }
            });
            if let Some(p) = open {
                self.open_folder_row(p);
            }
            return;
        }
        // header
        let (hrect, hresp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
        let mut menu_open = false;
        self.col_heads.clear();
        for (i, col) in shown.iter().enumerate() {
            let r = Rect::from_min_size(pos2(hrect.left() + xs[i], hrect.top()), vec2(ws[i], 26.0));
            self.col_heads.push((*col, r, None));
            let can_sort = sortable && *col != SongCol::Played;
            let resp = ui.interact(r, ui.id().with(("song-head", name, i)), if can_sort { Sense::click() } else { Sense::hover() });
            let mut text = i18n::tr(col.info().0).to_string();
            if can_sort && sort.is_some_and(|(c, _)| c == *col) {
                text += if sort.is_some_and(|(_, rev)| rev) { "  ▼" } else { "  ▲" };
            }
            let color = if resp.hovered() && can_sort { pal.text } else { pal.secondary };
            let right = col.info().3;
            let (px, align) = if right { (r.right() - 6.0, Align2::RIGHT_CENTER) } else { (r.left() + 4.0, Align2::LEFT_CENTER) };
            ui.painter().text(pos2(px, r.center().y), align, text, look::title(11.5), color);
            if resp.clicked() && can_sort {
                match kind {
                    Some(k) => self.set_sort(k, *col),
                    None => {
                        self.song_sort = if self.song_sort.0 == *col { (*col, !self.song_sort.1) } else { (*col, false) };
                    }
                }
            }
            if let Some(k) = kind {
                resp.context_menu(|ui| {
                    menu_open = true;
                    self.columns_menu(ui, k);
                });
            }
        }
        if let Some(k) = kind {
            hresp.context_menu(|ui| {
                menu_open = true;
                self.columns_menu(ui, k);
            });
            self.column_edges(ui, pal, k, name, list, hrect, &shown, &xs, &ws, &mins);
        }
        let _ = menu_open;
        ui.painter().line_segment([hrect.left_bottom(), hrect.right_bottom()], Stroke::new(0.5, pal.separator));
        let now = self.now.as_ref().map(|n| n.path.clone());
        let mut play = None;
        let mut like = None;
        let qcol = shown.iter().position(|c| *c == SongCol::Quality);
        let mcols: Vec<usize> = shown.iter().enumerate().filter(|(_, c)| matches!(c, SongCol::Bpm | SongCol::Mood)).map(|(i, _)| i).collect();
        let nf = folders.len();
        let mut open = None;
        let mut open_link: Option<(String, CellLink)> = None;
        let total = nf + list.len();
        let mut rows = |ui: &mut Ui, range: std::ops::Range<usize>| {
            self.rows_on_screen = songs_on_screen(&range, nf, total);
            for i in range {
                if i < nf {
                    if let Some(p) = self.folder_row(ui, pal, &folders[i], i, w) {
                        open = Some(p);
                    }
                    continue;
                }
                let zebra = i % 2 == 1;
                let i = i - nf;
                let path = &list[i];
                let streak = self.song_streak(path); // 2.21 (item 19): a flame after the title
                let mut flame: Option<Rect> = None;
                let Some(t) = self.lib.track(path) else {
                    // a playlist song whose file is gone
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, rh), Sense::click());
                    let p = ui.painter_at(rect);
                    let g = elided(ui, &realhires::paths::file_name(path), look::text(13.0), pal.secondary.gamma_multiply(0.7), usable * 0.5);
                    p.galley(pos2(rect.left() + heart_w + 4.0, rect.center().y - g.size().y / 2.0), g, pal.secondary);
                    p.text(pos2(rect.left() + heart_w + usable * 0.55, rect.center().y), Align2::LEFT_CENTER, tr!("Not in the library"), look::text(12.0), pal.secondary.gamma_multiply(0.7));
                    let p2 = path.clone();
                    resp.context_menu(|ui| self.song_menu(ui, &p2));
                    continue;
                };
                let (rect, resp) = ui.allocate_exact_size(vec2(w, rh), Sense::click());
                let selected = self.song_chosen(path); // 2.6 (1k): one or several chosen
                let playing = now.as_deref() == Some(path.as_str());
                if selected {
                    ui.painter().rect_filled(rect, CornerRadius::same(5), pal.selection);
                } else if zebra {
                    ui.painter().rect_filled(rect, CornerRadius::same(5), pal.zebra);
                }
                let p = ui.painter_at(rect);
                let mut link_hit: Option<(Rect, CellLink)> = None;
                let heart_rect = Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), vec2(16.0, 16.0));
                let liked = self.state.is_liked(path);
                let label = self.label_of("song", path); // 2.3: a dot before the title
                let pinned = self.is_pinned("song", path); // 2.10: a pin before the title
                if heart && (liked || resp.hovered()) {
                    icons::paint(&p, heart_rect, if liked { Icon::HeartFilled } else { Icon::Heart }, pal.accent);
                }
                for (k, col) in shown.iter().enumerate() {
                    let v = match col {
                        SongCol::Played => played_label(played.and_then(|m| m.get(path).copied()).unwrap_or(0.0)),
                        SongCol::Num if playing => {
                            icons::paint(&p, Rect::from_center_size(pos2(rect.left() + xs[k] + ws[k] - 12.0, rect.center().y), vec2(15.0, 15.0)), Icon::Speaker, pal.accent);
                            continue;
                        }
                        c => cell_text(t, *c),
                    };
                    let first = *col == SongCol::Title;
                    let color = if first && playing {
                        pal.accent
                    } else if first {
                        pal.text
                    } else if *col == SongCol::Quality {
                        pal.quality_of(t) // 2.3: the Quality column in the quality's colour
                    } else {
                        pal.secondary
                    };
                    let font = if first { look::text(13.0) } else { look::text(12.5) };
                    let (mut left, mut room) = (rect.left() + xs[k] + 4.0, ws[k] - 10.0);
                    if let (true, Some(c)) = (first, label) {
                        crate::labels::paint_dot(&p, pos2(left + crate::labels::DOT / 2.0, rect.center().y), c, None);
                        left += crate::labels::DOT + 6.0;
                        room -= crate::labels::DOT + 6.0;
                    }
                    if first && pinned {
                        crate::pins::paint_row_pin(&p, pos2(left + crate::pins::ROW_PIN / 2.0, rect.center().y), crate::pins::ROW_PIN, pal.secondary);
                        left += crate::pins::ROW_PIN + 4.0;
                        room -= crate::pins::ROW_PIN + 4.0;
                    }
                    if first && thumbs {
                        // 2.11: the Skin Head layout's songs show their album's cover first
                        let side = rh - 6.0;
                        let r = Rect::from_min_size(pos2(left, rect.center().y - side / 2.0), vec2(side, side));
                        let album = self.lib.album_index.get(&t.song().album_key()).copied();
                        let tex = album.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
                        cover(&p, r, tex.as_ref(), &v, 3);
                        left += side + 8.0;
                        room -= side + 8.0;
                    }
                    if first && streak > 0 {
                        room -= crate::streaks::ROW_FLAME;
                    }
                    let g = elided(ui, &v, font.clone(), color, room.max(10.0));
                    let x = if col.info().3 { rect.left() + xs[k] + ws[k] - 6.0 - g.size().x } else { left };
                    let (gw, gh, gy) = (g.size().x, g.size().y, rect.center().y - g.size().y / 2.0);
                    p.galley(pos2(x, gy), g, color);
                    if first && streak > 0 {
                        flame = Some(crate::streaks::paint_row_flame(&p, x + gw + 3.0, rect.center().y));
                    }
                    if resp.hovered() && matches!(col, SongCol::Genre | SongCol::Artist | SongCol::Album) {
                        // 2.6 (1d): each genre of the cell a link; 2.9.1: each artist of the
                        // Artist cell and the Album cell too (worked out under the pointer only)
                        for (a, b, link) in self.cell_links(t, *col, &v) {
                            let x0 = x + text_width(ui, &v[..a], &font);
                            let x1 = (x + text_width(ui, &v[..b], &font)).min(x + gw);
                            let r = Rect::from_min_max(pos2(x0, gy), pos2(x1, gy + gh));
                            if x1 > x0 + 1.0 && ui.rect_contains_pointer(r) {
                                link_hover(ui, &p, r, color);
                                link_hit = Some((r, link));
                            }
                        }
                    }
                }
                let mut resp = resp;
                if let Some(q) = qcol {
                    let cell = Rect::from_min_size(pos2(rect.left() + xs[q], rect.top()), vec2(ws[q], rect.height()));
                    if ui.rect_contains_pointer(cell) {
                        // the Quality cell's tooltip: the resolution ("24-bit/96 kHz", "MP3 · 320 kbps · 44.1 kHz")
                        resp = resp.on_hover_text_at_pointer(tr_text(&musiclib::quality_detail(t)));
                    }
                }
                if flame.is_some_and(|r| ui.rect_contains_pointer(r.expand(2.0))) {
                    resp = resp.on_hover_text_at_pointer(crate::streaks::tip(streak));
                }
                for &m in &mcols {
                    // 2.4: the BPM and Mood cells' tooltip: everything the analysis found, as an estimate
                    let cell = Rect::from_min_size(pos2(rect.left() + xs[m], rect.top()), vec2(ws[m], rect.height()));
                    if ui.rect_contains_pointer(cell) {
                        resp = resp.on_hover_text_at_pointer(crate::moodpages::mood_tip(path));
                    }
                }
                if resp.clicked() {
                    if heart && resp.interact_pointer_pos().is_some_and(|q| heart_rect.expand(5.0).contains(q)) {
                        like = Some(path.clone());
                    } else if let Some((_, l)) = link_hit.take().filter(|(r, _)| resp.interact_pointer_pos().is_some_and(|q| r.contains(q))) {
                        open_link = Some((path.clone(), l));
                    } else {
                        // 2.6 (1k): Ctrl/Cmd-click adds or takes away, Shift-click a range
                        let (add, range) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                        self.click_song(path, list, add, range);
                    }
                }
                if resp.double_clicked() {
                    play = Some(path.clone());
                }
                if resp.secondary_clicked() && !self.selected_songs.contains(path.as_str()) {
                    self.click_song(path, list, false, false); // a right click on another song chooses it alone
                }
                let p2 = path.clone();
                resp.context_menu(|ui| {
                    // 2.6 (1k): one of several chosen songs: the menu acts on all of them
                    if self.selected_songs.len() > 1 && self.selected_songs.contains(p2.as_str()) {
                        let chosen = self.chosen_in(list);
                        self.songs_menu(ui, &chosen, list);
                    } else {
                        self.song_menu_in(ui, &p2, list);
                    }
                });
            }
        };
        if in_page {
            rows_in_page(ui, rh, total, &mut rows);
        } else {
            egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("songs", name)).show_rows(ui, rh, total, rows);
        }
        if let Some(p) = open {
            self.open_folder_row(p);
        }
        if let Some((path, link)) = open_link {
            match link {
                CellLink::Genre(g) => self.open_genre(&g),
                CellLink::Artist(a) => self.open_artist(&a),
                CellLink::Album => self.open_album_of(&path),
            }
            return;
        }
        if let Some(p) = like {
            self.toggle_like(&p);
        }
        if let Some(p) = play {
            self.play_list(list.to_vec(), Some(&p), name);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !ui.ctx().egui_wants_keyboard_input() {
            if let Some(p) = self.selected_song.clone().filter(|p| list.contains(p)) {
                self.play_list(list.to_vec(), Some(&p), name);
            }
        }
        // 2.6 (1ab): the Delete key (on macOS also the key labelled delete, Backspace) asks to
        // delete the song chosen
        let delete = ui.input(|i| {
            i.key_pressed(egui::Key::Delete) || (cfg!(target_os = "macos") && i.key_pressed(egui::Key::Backspace))
        });
        if delete && !ui.ctx().egui_wants_keyboard_input() && self.confirm.is_none() {
            // 2.6 (1k): every chosen song
            let chosen = self.chosen_in(list);
            if !chosen.is_empty() {
                self.ask_delete(&chosen, None);
            }
        }
        // 2.6 (1k): Ctrl/Cmd+A chooses the whole list
        if !ui.ctx().egui_wants_keyboard_input() && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
            self.choose_all_songs(list);
        }
    }

    // ------------------------------------------------------ grouping pages ---

    /// Artists, Album Artists, Genres, Years and Composers: a card each, like the albums
    /// (its picture, `group_picture()`, the name, "N albums · M songs"); a
    /// click opens its page.  On Genres (2.3) the title row has Select: in select mode a
    /// click selects a card, and the row shows "N selected", Merge… (two or more),
    /// Rename… (one) and Done; Ctrl-click (Cmd-click on macOS) selects without it.
    pub(crate) fn group_grid(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str) {
        let (_, title, noun) = crate::player::GROUPINGS.iter().copied().find(|g| g.0 == kind).unwrap_or(crate::player::GROUPINGS[0]);
        let total = self.lib.groups(kind).len();
        // 2.6 (1ac): the cards the page's search box keeps (all while it is empty)
        let shown = self.filter_groups(kind);
        let filtering = self.page_filtering();
        let n = shown.len();
        // 2.6 (1o): composers, artists and album artists are chosen and merged as genres are
        let multi = crate::renaming::SELECT_KINDS.contains(&kind);
        let sub = if filtering { of_count(n, total, noun) } else { crate::player::plural(n, noun) };
        self.select_head(ui, pal, kind, i18n::tr(title), sub, n);
        self.group_cards.clear();
        if n == 0 && total > 0 {
            self.nothing_matches(ui, pal);
            return;
        }
        let gap = 22.0;
        let width = ui.available_width();
        let cols = ((width + gap) / (180.0 + gap)).floor().max(1.0) as usize;
        let size = ((width + gap) / cols as f32 - gap).min(240.0);
        let rows = n.div_ceil(cols);
        if multi {
            self.genre_drag.begin_frame();
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("groups", kind)).show_rows(ui, size + 44.0 + gap, rows, |ui, range| {
            for r in range {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &i in shown.iter().skip(r * cols).take(cols) {
                        self.group_card(ui, pal, kind, i, size);
                    }
                });
                ui.add_space(gap - ui.spacing().item_spacing.y);
            }
            if multi {
                self.genre_drag_frame(ui, pal); // 2.5: the ghost, the scrolling near the edges, the drop
            }
        });
    }

    /// Up to four album covers, 2 x 2 (fewer repeat), or the one cover there is. On a phone
    /// (issue #13 item 9, the user's word of 2026-12-13: "Make sure for genre year etc uses
    /// collage of jackets") two covers stand side by side and three as one big and two small,
    /// each cover once.
    pub(crate) fn group_mosaic(&mut self, p: &egui::Painter, rect: Rect, albums: &[usize], name: &str) {
        let shown: Vec<usize> = albums.iter().take(4).copied().collect();
        if shown.len() <= 1 {
            let tex = shown.first().and_then(|&a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
            cover(p, rect, tex.as_ref(), name, 8);
            return;
        }
        if shown.len() < 4 && crate::phone::is_phone(p.ctx()) {
            let (w, h) = (rect.width() / 2.0, rect.height() / 2.0);
            let tall = Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0)); // the middle of a cover
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let left = Rect::from_min_size(rect.min, vec2(w, rect.height()));
            let tiles: Vec<(Rect, Rect, CornerRadius)> = if shown.len() == 2 {
                let right = Rect::from_min_size(rect.min + vec2(w, 0.0), vec2(w, rect.height()));
                vec![
                    (left, tall, CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }),
                    (right, tall, CornerRadius { nw: 0, sw: 0, ne: 8, se: 8 }),
                ]
            } else {
                vec![
                    (left, tall, CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }),
                    (Rect::from_min_size(rect.min + vec2(w, 0.0), vec2(w, h)), whole, CornerRadius { ne: 8, ..Default::default() }),
                    (Rect::from_min_size(rect.min + vec2(w, h), vec2(w, h)), whole, CornerRadius { se: 8, ..Default::default() }),
                ]
            };
            for (&a, (r, uv, radius)) in shown.iter().zip(tiles) {
                match self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]) {
                    Some(t) => {
                        p.add(egui::epaint::RectShape::filled(r, radius, Color32::WHITE).with_texture(t.id(), uv));
                    }
                    None => {
                        p.rect_filled(r, radius, look::current(p.ctx()).placeholder);
                    }
                }
            }
            return;
        }
        let half = rect.width() / 2.0;
        for q in 0..4 {
            let a = shown[q % shown.len()];
            let r = Rect::from_min_size(rect.min + vec2((q % 2) as f32 * half, (q / 2) as f32 * half), vec2(half, half));
            let tex = self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]);
            let radius = CornerRadius {
                nw: if q == 0 { 8 } else { 0 },
                ne: if q == 1 { 8 } else { 0 },
                sw: if q == 2 { 8 } else { 0 },
                se: if q == 3 { 8 } else { 0 },
            };
            match tex {
                Some(t) => {
                    p.add(egui::epaint::RectShape::filled(r, radius, Color32::WHITE).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
                }
                None => {
                    p.rect_filled(r, radius, look::current(p.ctx()).placeholder);
                }
            }
        }
    }

    /// The picture of a group's card.  2.61 (the user's asks of 2026-12-27): an artist, album
    /// artist or composer has its photo (`webinfo.rs person_picture()`), or, where there is none
    /// or album covers were chosen, its covers, as the genres and years have: up to four of
    /// them, or in a `round` picture (the Skin Head layout, a phone) one.
    fn group_picture(&mut self, p: &egui::Painter, rect: Rect, kind: &'static str, name: &str, albums: &[usize], round: bool) {
        use crate::webinfo::Picture;
        let radius = if round { (rect.width() / 2.0).min(255.0) as u8 } else { 8 };
        if crate::webinfo::is_person(kind, name) {
            match self.person_picture(kind, name, albums) {
                Picture::Chosen(tex, _) | Picture::Photo { tex, .. } => return cover(p, rect, Some(&tex), name, radius),
                Picture::Wait => return cover(p, rect, None, name, radius),
                Picture::Covers => {}
            }
        }
        if !round {
            return self.group_mosaic(p, rect, albums, name);
        }
        // (a phone's: the cover of the latest album, as on the artist's own page)
        let one = if crate::phone::is_phone(p.ctx()) { self.latest_album(albums) } else { albums.first().copied() };
        let tex = one.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
        cover(p, rect, tex.as_ref(), name, radius);
    }

    fn group_card(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, i: usize, size: f32) {
        // 2.5: a genre's card can be dragged onto another (`genredrag.rs`); 2.6 (1o): so can the
        // cards of the other pages whose cards are chosen (not where they are shown elsewhere)
        let multi = crate::renaming::select_kind(&self.page) == Some(kind);
        // on a phone a finger dragging a card scrolls the page, as on Albums (`album_card()`)
        let sense = if multi && !crate::phone::is_phone(ui.ctx()) { Sense::click_and_drag() } else { Sense::click() };
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size + 44.0), sense);
        if !ui.is_rect_visible(rect) {
            return;
        }
        let name = self.lib.groups(kind)[i].name.clone();
        let songs = self.lib.groups(kind)[i].tracks.len();
        let albums = self.lib.group_albums.get(kind).and_then(|v| v.get(i)).cloned().unwrap_or_default();
        // 2.6 (1t): the songs without a composer (genre), last on the page, are a folder
        let folder = crate::player::is_folder_group(kind, &name);
        self.group_cards.push((name.clone(), rect.intersect(ui.clip_rect()), folder));
        let crect = Rect::from_min_size(rect.min, vec2(size, size));
        // issue #13 item 9: a phone's artists are round too (2.61: and the composers)
        let phone = crate::phone::is_phone(ui.ctx());
        let round = (self.state.layout.skinhead() || phone) && crate::webinfo::is_person(kind, &name);
        let radius = if round { (size / 2.0).min(255.0) as u8 } else { 8 };
        let drag = if multi { self.genre_card(ui, &resp, crect, kind, &name, &albums) } else { Default::default() };
        if drag.target {
            // the dragged genres would be merged into this one: its cover 6 % larger, in a ring
            // (`genredrag::target_painter()`: past the grid's edges, which leave room for it)
            let big = crect.expand(size * (crate::genredrag::GROW - 1.0) / 2.0);
            let painter = crate::genredrag::target_painter(ui, crect);
            self.group_picture(&painter, big, kind, &name, &albums, false);
            painter.rect_stroke(big, CornerRadius::same(8), Stroke::new(3.0, pal.accent), egui::StrokeKind::Inside);
        } else if folder {
            folder_cover(ui.painter(), crect, pal);
        } else {
            self.group_picture(ui.painter(), crect, kind, &name, &albums, round);
        }
        if let Some(c) = label_kind(kind).and_then(|k| self.label_of(k, &name)) {
            crate::labels::paint_cover_dot(ui.painter(), crect, c, pal); // 2.3: its colour label
        }
        if self.is_pinned(crate::pins::pin_kind(kind), &name) {
            crate::pins::paint_card_pin(ui.painter(), crect); // 2.10: pinned to the top
        }
        let is_sel = multi && self.group_selected.iter().any(|s| *s == name);
        if is_sel {
            // (the ring may reach past the grid's edges, as the drag target's, 2.5)
            let ring = crate::genredrag::target_painter(ui, crect);
            ring.rect_stroke(crect.expand(3.0), CornerRadius::same(10), Stroke::new(3.0, pal.accent), egui::StrokeKind::Inside);
            let c = crect.right_top() + vec2(-20.0, 20.0);
            ui.painter().circle_filled(c, 13.0, pal.accent);
            icons::paint(ui.painter(), Rect::from_center_size(c, vec2(16.0, 16.0)), Icon::Check, Color32::WHITE);
        } else if resp.hovered() && !drag.busy {
            ui.painter().rect_filled(crect, CornerRadius::same(radius), Color32::from_black_alpha(30));
        }
        // 2.21 (item 19): an artist played on 3 or more days in a row, a flame at the top right
        if !is_sel && !folder {
            let streak = self.group_streak(kind, i);
            if streak > 0 {
                let r = crate::streaks::paint_cover_flame(ui.painter(), crect, round);
                crate::streaks::flame_tip(ui, r, (kind, &name), streak);
            }
        }
        // 2.9 (item 11): a genre with no exact match on the genre map gets a warning sign at
        // the top right (left of the selection's check), which explains itself on hover;
        // 2.9.1: the setting `genre_map_warning` hides it
        if kind == "genres" && !folder && self.scanner.cfg.genre_map_warning && !realhires::genremap::on_map(&name) {
            let c = crect.right_top() + vec2(if is_sel { -48.0 } else { -18.0 }, 18.0);
            crate::icons::paint_warning(ui.painter(), c, 22.0, pal.bg);
            let hit = Rect::from_center_size(c, vec2(26.0, 26.0));
            let tip = ui.interact(hit, ui.id().with(("genre-off-map", &name)), Sense::hover());
            let placed = realhires::genremap::map().find(&name).is_some_and(|g| g.auto);
            tip.on_hover_text(if placed {
                tr!("No exact match on the genre map, so the Song Map places this genre by how its songs sound. Rename it to a name the map has, or on the Song Map page count it as a genre of the map (right-click that genre, then Properties) or add it at another place.")
            } else {
                tr!("No exact match on the genre map. Rename this genre to a name the map has, or on the Song Map page count it as a genre of the map (right-click that genre, then Properties) or add it to the map.")
            });
        }
        // "Unknown Year" and the like in the language in use; the folder "Songs without a
        // composer" (genre) with only its number of songs (2.6, 1t)
        // (centred under a round cover)
        let at = |w: f32| if round { rect.center().x - w / 2.0 } else { rect.left() };
        let room = size;
        let g = elided(ui, &crate::player::group_label(kind, &name), look::title(13.0), pal.text, room);
        ui.painter().galley(pos2(at(g.size().x), crect.bottom() + 6.0), g, pal.text);
        let sub = if folder {
            crate::player::plural(songs, "song")
        } else {
            format!("{} · {}", crate::player::plural(albums.len(), "album"), crate::player::plural(songs, "song"))
        };
        let g = elided(ui, &sub, look::text(12.0), pal.secondary, room);
        ui.painter().galley(pos2(at(g.size().x), crect.bottom() + 24.0), g, pal.secondary);
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        // issue #13 item 9: on a phone holding the card chooses it, and the ⋮ of the bar over
        // the cards opens the chosen card's menu (`select_head_phone()`), so a card has none
        let phone_multi = multi && phone;
        if phone_multi {
            self.hold_selects(ui, &resp, &name);
        }
        // macOS: Ctrl-click is a right-click there (Cmd-click selects)
        let mac_menu = cfg!(target_os = "macos") && resp.clicked() && ui.input(|i| i.modifiers.ctrl && !i.modifiers.mac_cmd);
        if resp.clicked() && !mac_menu && !drag.busy {
            // select mode, or Ctrl-click (Cmd-click on macOS): select or unselect the card
            let toggle = multi && (self.group_select_mode || ui.input(|i| i.modifiers.command));
            if toggle {
                if is_sel {
                    self.group_selected.retain(|s| *s != name);
                } else {
                    self.group_selected.push(name.clone());
                }
            } else {
                self.group_selected.clear();
                self.go(Page::Group(kind, name.clone()));
            }
        }
        if phone_multi {
            return;
        }
        if crate::phone::is_phone(ui.ctx()) {
            self.phone_card_popup(&resp, pal, crate::phonealbum::HeroMenu::Group(kind, name));
            return;
        }
        let menu = egui::Popup::context_menu(&resp);
        let menu = if mac_menu { menu.open_memory(Some(egui::SetOpenCommand::Bool(true))) } else { menu };
        menu.show(|ui| {
            if is_sel && self.group_selected.len() > 1 {
                let k = self.group_selected.len();
                let many = crate::renaming::merge_texts(kind).menu_many;
                if ui.button(crate::renaming::fill(many, &[("n", k.to_string())])).clicked() {
                    let names = self.group_selected.clone();
                    self.ask_merge_groups(kind, names);
                    ui.close();
                }
                if ui.button(tr!("Clear selection")).clicked() {
                    self.group_selected.clear();
                    ui.close();
                }
            } else {
                self.group_menu(ui, kind, &name, false);
            }
        });
    }

    /// The menu of a genre, year, composer or artist: Open, Play, Shuffle, and for genres,
    /// composers and years Rename… (genres also Merge into…).
    pub fn group_menu(&mut self, ui: &mut Ui, kind: &'static str, name: &str, here: bool) {
        let songs = |p: &Player| -> Vec<String> {
            p.lib.find_group(kind, name).map(|i| p.lib.groups(kind)[i].tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_default()
        };
        if !here && ui.button(tr!("Open")).clicked() {
            self.go(Page::Group(kind, name.to_string()));
            ui.close();
        }
        if ui.button(tr!("Play")).clicked() {
            let list = songs(self);
            if !list.is_empty() {
                self.play_list(list.clone(), Some(&list[0]), name);
            }
            ui.close();
        }
        if ui.button(tr!("Shuffle")).clicked() {
            let list = songs(self);
            if !list.is_empty() {
                self.shuffle_list(list, name);
            }
            ui.close();
        }
        if crate::webinfo::is_person(kind, name) {
            ui.menu_button(tr!("Picture"), |ui| self.picture_menu(ui, kind, name)); // 2.61
        }
        if self.menu_elsewhere(ui) {
            return; // 2.16
        }
        // 2.6 (1o): artists and album artists are renamed too, and all but years merged
        if matches!(kind, "genres" | "composers" | "years" | "artists" | "album_artists") {
            ui.separator();
            let menu = crate::player::rename_texts(kind).menu;
            if ui.add_enabled(self.tag_job.is_none(), egui::Button::new(i18n::tr(menu))).clicked() {
                self.ask_rename_group(kind, name);
                ui.close();
            }
            if kind != "years" && ui.add_enabled(self.tag_job.is_none(), egui::Button::new(tr!("Merge into…"))).clicked() {
                self.ask_merge_groups(kind, vec![name.to_string()]);
                ui.close();
            }
        }
        // 2.9 (item 11): the Properties of the map genre this genre counts as (each, when
        // it counts as several)
        if kind == "genres" && !crate::player::is_folder_group(kind, name) {
            let map = realhires::genremap::map();
            for i in map.positions_of(name).into_iter() {
                let g = map.genres[i].name.clone();
                if ui.button(tr!("Genre Map Properties of “{name}”…", name = g)).clicked() {
                    self.open_map_genre_properties(&g);
                    ui.close();
                }
            }
        }
        ui.separator();
        let list = songs(self);
        self.addon_menu_of(ui, kind, name, &tr_name(name), &list); // 2.56
        if ui.add_enabled(self.tagtools.is_none(), egui::Button::new(tr!("Tag Tools…"))).clicked() {
            // 2.5: the group's songs, in album order
            let mut tracks = self.lib.find_group(kind, name).map(|i| self.lib.groups(kind)[i].tracks.clone()).unwrap_or_default();
            musiclib::album_sorted(&mut tracks);
            self.tag_tools(tracks.into_iter().map(|t| t.path).collect(), name.to_string(), &[]);
            ui.close();
        }
        // 2.18 (item 5): the group's songs, in album order
        if ui.add_enabled(self.rg_scan.is_none(), egui::Button::new(tr!("ReplayGain Scan…"))).clicked() {
            let mut tracks = self.lib.find_group(kind, name).map(|i| self.lib.groups(kind)[i].tracks.clone()).unwrap_or_default();
            musiclib::album_sorted(&mut tracks);
            let paths: Vec<String> = tracks.into_iter().map(|t| t.path).collect();
            self.replaygain_scan(&paths, name.to_string());
            ui.close();
        }
        // 2.19 (item 4): the group's songs, in album order
        if ui.add_enabled(self.convert_win.is_none(), egui::Button::new(tr!("Convert…"))).clicked() {
            let mut tracks = self.lib.find_group(kind, name).map(|i| self.lib.groups(kind)[i].tracks.clone()).unwrap_or_default();
            musiclib::album_sorted(&mut tracks);
            let paths: Vec<String> = tracks.into_iter().map(|t| t.path).collect();
            self.convert_songs(&paths, name.to_string());
            ui.close();
        }
        // 2.27 (item 3b): the group's songs, in album order
        if ui.add_enabled(self.burn_win.is_none(), egui::Button::new(tr!("Burn to CD…"))).clicked() {
            let mut tracks = self.lib.find_group(kind, name).map(|i| self.lib.groups(kind)[i].tracks.clone()).unwrap_or_default();
            musiclib::album_sorted(&mut tracks);
            let paths: Vec<String> = tracks.into_iter().map(|t| t.path).collect();
            let ctx = ui.ctx().clone();
            self.burn_songs(&ctx, &paths, name.to_string());
            ui.close();
        }
        if let Some(k) = label_kind(kind) {
            ui.separator();
            self.pin_entry(ui, k, name); // 2.10
            self.label_menu(ui, k, name); // 2.3
        }
    }

    /// One artist, album artist, genre, year or composer: its albums (artists), its songs
    /// (genres, years) or both (composers, 2.61), Play, Shuffle and "…" (its menu).
    fn group_item_page(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, name: &str) {
        // issue #13 item 9: a phone's artist page has the cover of the artist's latest album at its top
        // (Android 1.18.0: and a composer's)
        if crate::phone::is_phone(ui.ctx()) && crate::webinfo::is_person(kind, name) {
            if let Some(gi) = self.lib.find_group(kind, name) {
                return self.phone_artist_page(ui, pal, kind, gi);
            }
        }
        // 2.32: an artist page's header stands on the colour of its picture (as an album page's)
        let backdrop = ui.painter().add(egui::Shape::Noop);
        self.webinfo.clear_rects();
        // the back link and, at the right, the page's search box (2.6, 1ac)
        let mut back = false;
        self.search_row(ui, pal, |_, ui| back = back_link(ui, pal, tr!("Back")).clicked());
        if back {
            self.go_back();
            return;
        }
        // the word before the page's counts, and the page of a group with no songs left
        // (the Python app's `GROUP_TEXTS`)
        let (word, gone) = match kind {
            "artists" => (n_!("Artist"), ""),
            "album_artists" => (n_!("Album artist"), ""),
            "genres" => (n_!("Genre"), n_!("No songs have this genre any more.")),
            "years" => (n_!("Year"), n_!("No songs have this year any more.")),
            _ => (n_!("Composer"), n_!("No songs have this composer any more.")),
        };
        let Some(gi) = self.lib.find_group(kind, name) else {
            page_title(ui, pal, &crate::player::group_label(kind, name));
            ui.label(RichText::new(i18n::tr(gone)).color(pal.secondary));
            return;
        };
        let gname = self.lib.groups(kind)[gi].name.clone();
        let albums = self.lib.group_albums.get(kind).and_then(|v| v.get(gi)).cloned().unwrap_or_default();
        let songs = self.lib.groups(kind)[gi].tracks.len();
        let cards = matches!(kind, "artists" | "album_artists");
        // 2.61 (the user's ask of 2026-12-27, "Composer page should also be like artist page"): a
        // composer's page has an artist page's head and album cards, and its songs under them
        // (an album often has songs of several composers)
        let both = kind == "composers" && crate::webinfo::is_person(kind, &gname);
        let id = format!("group:{kind}:{gname}");
        let sort = Some(self.song_sort);
        let all = self.cached_list(&id, if cards { None } else { sort }, |p| {
            let g = &p.lib.groups(kind)[gi];
            if cards {
                // album order, as the albums are shown
                let mut v: Vec<&Track> = g.tracks.iter().collect();
                v.sort_by_cached_key(|t| (p.lib.album_index.get(&t.song().album_key()).copied().unwrap_or(usize::MAX), t.disc, t.track));
                v.iter().map(|t| t.path.clone()).collect()
            } else {
                crate::player::sort_tracks(g.tracks.iter().collect(), sort).iter().map(|t| t.path.clone()).collect()
            }
        });
        // 2.6 (1ac): an artist's album cards by title, a genre's (year's, composer's) songs
        // as a song list; Play and Shuffle play what is shown
        let filtering = self.page_filtering();
        let shown_albums = match () {
            _ if cards => self.filter_albums(&id, &albums),
            _ if both => self.filter_albums(&format!("{id}:albums"), &albums),
            _ => albums.clone(),
        };
        let list = if cards { all.clone() } else { self.filter_songs(&id, all.clone()) };
        // what Play and Shuffle play (worked out on the click): an artist's songs on the albums shown
        let play = |p: &Player| -> Vec<String> {
            if !(cards && filtering) {
                return list.to_vec();
            }
            let keep: std::collections::HashSet<usize> = shown_albums.iter().copied().collect();
            list.iter()
                .filter(|x| p.lib.track(x).and_then(|t| p.lib.album_index.get(&t.song().album_key())).is_some_and(|a| keep.contains(a)))
                .cloned()
                .collect()
        };
        // 2.6 (1t): the songs without a composer (genre) are titled as their folder card, and
        // their counts need no "Composer ·" before them
        let folder = crate::player::is_folder_group(kind, &gname);
        // "Playing from Songs without a composer" (the English label, shown translated)
        let qname: &str = if folder { crate::player::folder_label(kind).unwrap_or(&gname) } else { &gname };
        let word = i18n::tr(word);
        let sub = if folder && filtering {
            of_count(list.len(), songs, "song")
        } else if folder {
            crate::player::plural(songs, "song")
        } else if cards && filtering {
            format!("{word} · {}", of_count(shown_albums.len(), albums.len(), "album"))
        } else if cards || (both && !filtering) {
            let counts =
                tr!("{a}, {b}", a = crate::player::plural(albums.len(), "album"), b = crate::player::plural(songs, "song"));
            format!("{word} · {counts}")
        } else if filtering {
            format!("{word} · {}", of_count(list.len(), songs, "song"))
        } else {
            format!("{word} · {}", crate::player::plural(songs, "song"))
        };
        let title_text = crate::player::group_label(kind, &gname);
        if both {
            let colour = self.artist_header(ui, pal, kind, &gname, &albums, &title_text, &sub, qname, &play);
            crate::webinfo::paint_backdrop(ui, pal, backdrop, colour, ui.cursor().top() + 40.0);
            ui.add_space(18.0);
            if shown_albums.is_empty() && list.is_empty() {
                return self.nothing_matches(ui, pal);
            }
            // (one page scrolling as a whole, as the Search page: only what is in view is drawn)
            egui::ScrollArea::vertical().id_salt(("composer", &gname)).auto_shrink([false, false]).show(ui, |ui| {
                if !shown_albums.is_empty() {
                    ui.label(RichText::new(tr!("Albums")).font(look::title(17.0)).color(pal.text));
                    ui.add_space(6.0);
                    self.album_rows_in_page(ui, pal, &shown_albums);
                }
                if !list.is_empty() {
                    ui.label(RichText::new(tr!("Songs")).font(look::title(17.0)).color(pal.text));
                    ui.add_space(4.0);
                    self.table_in_page = true;
                    self.song_table(ui, pal, &list, qname, true);
                    ui.add_space(12.0);
                }
            });
            return;
        }
        if cards {
            // 2.32: the artist's photo (else its latest album's cover) at the left, then the name,
            // the counts, Play and Shuffle, as on an album page
            let colour = self.artist_header(ui, pal, kind, &gname, &albums, &title_text, &sub, qname, &play);
            crate::webinfo::paint_backdrop(ui, pal, backdrop, colour, ui.cursor().top() + 40.0);
            ui.add_space(18.0);
            // 2.42: the albums hidden from this page, after the others while they are shown
            let hidden = self.hidden_albums_shown(kind, gi);
            let mut grid = shown_albums;
            grid.extend(self.filter_albums(&format!("{id}:hidden"), &hidden));
            if grid.is_empty() && !filtering {
                ui.label(RichText::new(tr!("Every album is hidden from this page.")).color(pal.secondary));
            } else if grid.is_empty() {
                self.nothing_matches(ui, pal);
            } else {
                self.album_grid(ui, pal, &grid);
            }
            return;
        }
        // 2.6 (1ag): the title ends before Play, Shuffle and "…" (as wide as they were drawn
        // last frame), cut with "…" and shown whole on hover, so a long name (a genre field of
        // several genres) never runs under them
        let buttons_id = egui::Id::unique(("group-item-buttons", kind));
        let buttons_w: f32 = ui.ctx().data(|d| d.get_temp(buttons_id)).unwrap_or(2.0 * PILL_MIN_W + 60.0);
        ui.horizontal(|ui| {
            let left_w = (ui.available_width() - buttons_w - 16.0).max(80.0);
            ui.vertical(|ui| {
                ui.set_max_width(left_w);
                let title = ui.add(egui::Label::new(RichText::new(title_text).font(look::title(28.0)).color(pal.text)).truncate());
                self.group_title_rect = Some(title.rect);
                ui.add(egui::Label::new(RichText::new(sub).color(pal.secondary)).truncate());
            });
            let right = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if matches!(kind, "genres" | "composers" | "years") {
                    if crate::phone::is_phone(ui.ctx()) {
                        // APK 1.2: the options pop out of ⋯ as on an album's or artist's page
                        let r = icons::button(ui, Icon::More, 40.0, false, true, tr!("More"));
                        self.phone_more_popup(&r, pal, crate::phonealbum::HeroMenu::Group(kind, gname.clone()), false);
                    } else {
                        ui.menu_button("…", |ui| self.group_menu(ui, kind, &gname, true));
                    }
                }
                if pill(ui, pal, Icon::Shuffle, tr!("Shuffle")).clicked() {
                    let songs = play(self);
                    if !songs.is_empty() {
                        self.shuffle_list(songs, qname);
                    }
                }
                let play_btn = pill(ui, pal, Icon::Play, tr!("Play"));
                self.group_play_rect = Some(play_btn.rect);
                if play_btn.clicked() {
                    let songs = play(self);
                    self.play_in_order(songs, qname);
                }
                ui.min_rect().width()
            });
            ui.ctx().data_mut(|d| d.insert_temp(buttons_id, right.inner));
        });
        ui.add_space(12.0);
        if list.is_empty() {
            self.nothing_matches(ui, pal);
        } else {
            self.song_table(ui, pal, &list, qname, true);
        }
    }
    /// The Search page (2.6, 2): the artists, albums, genres and (2.6.1, 1ba) composers whose names hold every word
    /// typed (case, accents and punctuation ignored: `textmatch`), each opening its page,
    /// then the songs whose title, artist, album, album artist, genre or composer do, as one
    /// list.  Worked out once per words, library and language (`search_hits()`).
    pub(crate) fn search_page(&mut self, ui: &mut Ui, pal: &Palette) {
        // 2.30 (issue #13 1bq): the whole page scrolls (Artists, Albums, Genres, Composers
        // and Songs together); the songs' table has no scrolling list of its own here
        let before = (self.page.clone(), self.now.as_ref().map(|n| n.path.clone()));
        egui::ScrollArea::vertical().id_salt("search-page").auto_shrink([false, false]).show(ui, |ui| self.search_results(ui, pal));
        if crate::phone::is_phone(ui.ctx()) {
            self.note_search_opened(before); // APK 1.2: among the recent searches (`phonerecent.rs`)
        }
    }

    fn search_results(&mut self, ui: &mut Ui, pal: &Palette) {
        // a phone's Search tab before anything is typed: a card for every page, or the recent
        // searches while the box has the keyboard (APK 1.2: `phonebrowse.rs`, `phonerecent.rs`)
        if self.search_query.trim().is_empty() && crate::phone::is_phone(ui.ctx()) {
            self.phone_search_idle(ui, pal);
            return;
        }
        page_title(ui, pal, &tr!("Results for “{query}”", query = self.search_query));
        let hits = self.search_hits();
        self.search_memo.links.clear();
        if hits.artists.is_empty() && hits.albums.is_empty() && hits.genres.is_empty() && hits.composers.is_empty() && hits.songs.is_empty() {
            ui.label(RichText::new(tr!("Nothing in the library matches.")).color(pal.secondary));
            return;
        }
        if !hits.artists.is_empty() {
            self.search_artists(ui, pal, &hits.artists);
        }
        if !hits.albums.is_empty() {
            ui.label(RichText::new(tr!("Albums")).font(look::title(17.0)).color(pal.text));
            ui.add_space(6.0);
            let id = ui.scope_id().with("search-albums");
            let row = crate::phone::row(ui, id, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;
                    for a in &hits.albums {
                        self.album_card(ui, pal, *a, SEARCH_TILE);
                    }
                });
            });
            // APK 1.2: a finger moving the row sideways moves the row, not the page
            self.phone.no_swipe.push(row.inner_rect);
            ui.add_space(14.0);
        }
        if !hits.genres.is_empty() {
            self.search_links(ui, pal, "genres", &hits.genres);
        }
        if !hits.composers.is_empty() {
            self.search_links(ui, pal, "composers", &hits.composers); // 2.6.1 (1ba)
        }
        if !hits.songs.is_empty() {
            ui.label(RichText::new(tr!("Songs")).font(look::title(17.0)).color(pal.text));
            ui.add_space(4.0);
            // the queue's (and the table's) name; `shown_queue_name()` shows it translated
            let name = format!("Search: {}", self.search_query);
            self.table_in_page = true;
            self.song_table(ui, pal, &hits.songs, &name, false);
            ui.add_space(12.0);
        }
    }

    /// The Search page's Artists (2.6, issue #13): a tile each in one row, as large as the
    /// Albums row's jackets and drawn as the Artists page's cards are (`group_card()`: the
    /// artist's picture, the name, "N albums · M songs"); a click opens the artist's page, a right-click gives
    /// the artist's menu.  Each tile is also kept in `search_memo.links`.
    fn search_artists(&mut self, ui: &mut Ui, pal: &Palette, items: &[usize]) {
        ui.label(RichText::new(tr!("Artists")).font(look::title(17.0)).color(pal.text));
        ui.add_space(6.0);
        self.group_cards.clear();
        let id = ui.scope_id().with(("search-groups", "artists"));
        let row = crate::phone::row(ui, id, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                for &i in items {
                    if i < self.lib.groups("artists").len() {
                        self.group_card(ui, pal, "artists", i, SEARCH_TILE);
                    }
                }
            });
        });
        self.phone.no_swipe.push(row.inner_rect); // APK 1.2: the row moves, not the page
        let tiles = std::mem::take(&mut self.group_cards);
        self.search_memo.links.extend(tiles.into_iter().map(|(name, rect, _)| ("artists", name, rect)));
        ui.add_space(14.0);
    }

    /// The Search page's Genres (2.6, 2) and Composers (2.6.1, 1ba): a heading, then in one row
    /// each name as a button that opens its page, as the Genres and Composers pages' cards do
    /// (a right-click gives their menu), with its number of songs.
    fn search_links(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, items: &[usize]) {
        let heading = match kind {
            "genres" => tr!("Genres"),
            "composers" => tr!("Composers"),
            _ => tr!("Artists"),
        };
        ui.label(RichText::new(heading).font(look::title(17.0)).color(pal.text));
        ui.add_space(6.0);
        let id = ui.scope_id().with(("search-groups", kind));
        let row = crate::phone::row(ui, id, |ui| {
            ui.horizontal(|ui| {
                for &i in items {
                    let Some(g) = self.lib.groups(kind).get(i) else { continue };
                    let (name, songs) = (g.name.clone(), g.tracks.len());
                    let resp = pill_button(ui, pal, None, &crate::player::group_label(kind, &name), false, true);
                    self.search_memo.links.push((kind, name.clone(), resp.rect.intersect(ui.clip_rect())));
                    ui.label(RichText::new(crate::player::plural(songs, "song")).color(pal.secondary));
                    ui.add_space(12.0);
                    if resp.clicked() {
                        if kind == "genres" {
                            self.open_genre(&name);
                        } else {
                            self.go(Page::Group(kind, name.clone()));
                        }
                    }
                    if crate::phone::is_phone(ui.ctx()) {
                        self.phone_card_popup(&resp, pal, crate::phonealbum::HeroMenu::Group(kind, name));
                    } else {
                        egui::Popup::context_menu(&resp).show(|ui| self.group_menu(ui, kind, &name, false));
                    }
                }
            });
        });
        self.phone.no_swipe.push(row.inner_rect); // APK 1.2: the row moves, not the page
        ui.add_space(14.0);
    }

    // --------------------------------------------------------- now playing ---

    /// Now Playing (2.1): the cover with the title and "Artist — Album" as one block in the
    /// middle of the left half (the album name opens the album, each artist name that artist,
    /// the cover the Cover window); on the right a switch Lyrics | Up Next | Details.  With
    /// the lyrics hidden (the Lyrics button on this page) only the block, in the middle.
    /// 2.3: a back link at the top left; an instrumental song's Lyrics is the block in the
    /// middle with "Instrumental"; Lyrics only fills the page with the lyrics; a sideways
    /// drag or scroll turns the left half to the album's songs (`np_left()`).
    fn now_playing(&mut self, ui: &mut Ui, pal: &Palette) {
        use crate::player::NpMode;
        self.np_hits = NpHits::default();
        let area = ui.available_rect_before_wrap();
        // 2.5: the cover on the right (the layout): the halves change places, and the back link is
        // at the top left of the cover's half, clear of the switch above the lyrics
        let cover_right = self.cover_right() && self.np_mode() == NpMode::Halves;
        // the way back (2.3): "‹ All Songs" at the top left, when there is a page to go back to
        if let Some(label) = self.back_label() {
            let font = look::title(14.0);
            let galley = ui.painter().layout_no_wrap(label.clone(), font, pal.accent);
            let corner = if cover_right { pos2(area.center().x + 10.0, area.top()) } else { area.left_top() };
            let rect = Rect::from_min_size(corner, vec2(24.0 + galley.size().x + 6.0, 28.0));
            let resp = ui.interact(rect, ui.scope_id().with("np-back"), Sense::click());
            icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), vec2(18.0, 18.0)), Icon::Back, pal.accent);
            let text_pos = pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0);
            let text_w = galley.size().x;
            ui.painter().galley(text_pos, galley, pal.accent);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                let y = rect.center().y + 9.0;
                ui.painter().line_segment([pos2(text_pos.x, y), pos2(text_pos.x + text_w, y)], Stroke::new(1.0, pal.accent));
            }
            self.np_hits.back_page = Some((rect, label));
            if resp.clicked() {
                self.go_back();
                return;
            }
        }
        // 2.11 (issue #13 item 16): the full-screen player, at the top right
        let fs_rect = Rect::from_min_size(pos2(area.right() - 30.0, area.top()), vec2(28.0, 28.0));
        let fs = crate::fullscreen::icon_at(ui, fs_rect, Icon::FullScreen, false, true, tr!("Full screen"), "np-full-screen");
        self.fs_buttons.now_playing = Some(fs.rect);
        if fs.clicked() {
            self.toggle_full_screen();
        }
        // 2.41: the mini player, left of it
        let mini_rect = fs_rect.translate(vec2(-32.0, 0.0));
        self.mini.now_playing = Some(mini_rect);
        self.mini_button_at(ui, mini_rect, "np-mini-player");
        let Some(path) = self.now.as_ref().map(|n| n.path.clone()) else {
            ui.add_space(ui.available_height() * 0.35);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(tr!("Nothing is playing")).font(look::title(20.0)).color(pal.text));
                ui.label(RichText::new(tr!("Pick an album or a song, or press Play.")).color(pal.secondary));
            });
            return;
        };
        let track = self.lib.track(&path).cloned().unwrap_or_else(|| Track { path: path.clone(), ..Default::default() });
        let lyrics = self.lyrics_of_now();
        let mode = self.np_mode();
        let left = match mode {
            NpMode::Wide => None,
            NpMode::Halves if cover_right => Some(Rect::from_min_max(pos2(area.center().x, area.top()), area.max)),
            NpMode::Halves => Some(Rect::from_min_max(area.min, pos2(area.center().x, area.bottom()))),
            _ => Some(area),
        };
        if matches!(mode, NpMode::Instrumental | NpMode::NoLyrics | NpMode::Centred) {
            // the switch stays above the block, so Up Next and Details are at hand (2.6, 1j:
            // also with the lyrics hidden, then with no segment chosen)
            let top = Rect::from_min_max(area.min, pos2(area.right(), area.top() + 40.0));
            let value = self.np_switch_value();
            ui.scope_builder(egui::UiBuilder::new().max_rect(top), |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(4.0);
                    if let Some(tab) = segmented(ui, pal, &NpTab::ALL, value) {
                        self.set_np_tab(tab);
                    }
                });
            });
        }
        if let Some(left) = left {
            if self.np_left(ui, pal, left, &path, &track, mode) {
                return; // it opened another page
            }
        }
        if !matches!(mode, NpMode::Halves | NpMode::Wide) {
            return; // the lyrics are hidden, the song is instrumental or has no lyrics: the block only
        }
        let rrect = if mode == NpMode::Wide {
            area
        } else if cover_right {
            Rect::from_min_max(area.min, pos2(area.center().x - 10.0, area.bottom()))
        } else {
            Rect::from_min_max(pos2(area.center().x + 10.0, area.top()), area.max)
        };
        ui.scope_builder(egui::UiBuilder::new().max_rect(rrect), |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                if let Some(tab) = segmented(ui, pal, &NpTab::ALL, Some(self.np_tab)) {
                    self.set_np_tab(tab);
                }
                ui.add_space(8.0);
            });
            match self.np_tab {
                NpTab::Lyrics => self.np_lyrics(ui, pal, &path, lyrics, mode == NpMode::Wide, false),
                NpTab::UpNext => self.np_up_next(ui, pal),
                NpTab::Details => self.np_details(ui, pal, &track),
            }
        });
    }

    /// Now Playing's left half (or the whole page when the block is in the middle): the
    /// cover block, whose cover turns over to the album's songs (`np_songs`, 2.3; 2.5: the
    /// back of the jacket, `jacket.rs`), with two dots under it that switch between them.
    /// Returns true when a link opened another page.
    fn np_left(&mut self, ui: &mut Ui, pal: &Palette, left: Rect, path: &str, track: &Track, mode: crate::player::NpMode) -> bool {
        let album = self.lib.album_of(path).cloned();
        // 2.5: the album's songs are the back of the jacket, which `np_block()` draws in the
        // cover's own square (`np_jacket()`: the swipe, the turn, the keys)
        let opened = self.np_block(ui, pal, left, path, track, album.as_ref(), mode);
        if opened {
            return true;
        }
        if album.is_some() && !self.video_in_cover(path) {
            // the dots: the cover, the album's songs
            let y = left.bottom() - 14.0;
            for (k, songs) in [false, true].into_iter().enumerate() {
                let c = pos2(left.center().x + (k as f32 - 0.5) * 18.0, y);
                let r = Rect::from_center_size(c, vec2(18.0, 20.0));
                let resp = ui.interact(r, ui.scope_id().with(("np-dot", k)), Sense::click());
                let on = self.np_songs == songs;
                ui.painter().circle_filled(c, 4.0, if on { pal.text } else { pal.secondary.gamma_multiply(0.45) });
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    self.set_np_side(songs);
                }
                self.np_hits.dots.push(r);
            }
        }
        false
    }

    /// The cover with the title and "Artist — Album" under it (and "Instrumental", or for a
    /// song without lyrics "Looking for lyrics…" while they are looked up: 2.6 1v, 1s), one
    /// block in the middle of `left`.  2.11.1: no Get lyrics button here, since the lyrics
    /// half is closed (the user's report of 2026-12-09); the Lyrics button opens the half,
    /// which has it (1al).  2.12.0: no "No lyrics found" either ("no need to display no
    /// lyrics found", 2026-12-09).  Returns true when a link opened another page.
    #[allow(clippy::too_many_arguments)]
    fn np_block(&mut self, ui: &mut Ui, pal: &Palette, left: Rect, path: &str, track: &Track, album: Option<&Album>, mode: crate::player::NpMode) -> bool {
        use crate::player::NpMode;
        let instrumental = mode == NpMode::Instrumental;
        let nolyrics = mode == NpMode::NoLyrics;
        let has_album = album.is_some();
        let key = track.song().album_key();
        let paths: Vec<String> = album.map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.to_string()]);
        let tex = self.covers.get_large(&key, &paths);
        // 2.6 (1s): a song without lyrics says while they are looked up, and when LRCLIB had none
        let lookup = if nolyrics { self.lyrics_lookup(path) } else { LyricsLookup::None };
        // the block: the cover, the title and "Artist — Album" (80 px, and "Instrumental"), in the middle of `left`
        let looking = lookup == LyricsLookup::Looking;
        let text_h = 80.0 + if instrumental || looking { 26.0 } else { 0.0 };
        // below the switch (2.6: also with the lyrics hidden or none)
        let top = if matches!(mode, NpMode::Instrumental | NpMode::NoLyrics | NpMode::Centred) { 44.0 } else { 0.0 };
        let room = Rect::from_min_max(pos2(left.left(), left.top() + top), left.max);
        let size = (room.width() - 80.0).min(room.height() - 80.0 - text_h).clamp(120.0, 480.0);
        let crect = Rect::from_min_size(pos2(room.center().x - size / 2.0, room.center().y - (size + text_h) / 2.0), vec2(size, size));
        // 2.54: the song's music video in the cover's place, larger than a cover and as wide as
        // the half allows, with the title and the artist under it as always
        let in_cover = self.video_in_cover(path);
        let crect = if in_cover {
            let around = Rect::from_min_max(room.min + vec2(8.0, 4.0), room.max - vec2(8.0, 20.0 + text_h));
            self.video_in_place(ui, pal, around)
        } else {
            crect
        };
        // 2.5: the cover, its back or the turn; a click on the cover opens the album (the Cover
        // window is on its right-click menu)
        self.np_hits.cover = Some(crect);
        let action = if in_cover { crate::jacket::Action::Nothing } else { self.np_jacket(ui, pal, crect, left, tex.as_ref(), path, album, &track.display_album()) };
        match action {
            crate::jacket::Action::OpenAlbum => {
                self.open_album_of(path);
                return true;
            }
            // 2.6 (1b): an artist's name on the jacket's back
            crate::jacket::Action::OpenArtist(name) => {
                self.open_artist(&name);
                return true;
            }
            crate::jacket::Action::Nothing => {}
        }
        // 2.21 (item 19): the playing song's listening streak, at the top right of its cover
        if !in_cover && self.jacket.shows == "cover" && self.jacket.painted == Some(crect) {
            let streak = self.song_streak(path);
            if streak > 0 {
                let r = crate::streaks::paint_cover_flame(ui.painter(), crect, false);
                crate::streaks::flame_tip(ui, r, ("now-playing", path), streak);
            }
        }
        // the title, centred under the cover, and Watch Music Video right beside it (2.6, 1q); a
        // long title moves left so that the two stay within the block's width
        let room = left.width() - 60.0;
        let title = elided(ui, &track.display_title(), look::title(20.0), pal.text, room - VIDEO_BUTTON - VIDEO_GAP);
        let title_y = crect.bottom() + 30.0;
        let title_w = title.size().x;
        let right = left.center().x + room / 2.0;
        let title_x = (left.center().x - title_w / 2.0).min(right - VIDEO_GAP - VIDEO_BUTTON - title_w);
        ui.painter().galley(pos2(title_x, title_y - title.size().y / 2.0), title, pal.text);
        let video = Rect::from_center_size(pos2(title_x + title_w + VIDEO_GAP + VIDEO_BUTTON / 2.0, title_y), vec2(VIDEO_BUTTON, VIDEO_BUTTON));
        let can = self.can_watch_video(path);
        // greyed out without a title, its tooltip then saying why
        let tip = if can { tr!("Watch Music Video").to_string() } else { format!("{}\n{}", tr!("Watch Music Video"), crate::musicvideo::no_title()) };
        // 2.30 (issue #13 item 31): a right-click gives the song's own video address
        // (2.57: or a video file)
        let tip = if can { format!("{tip}\n{}", tr!("Right-click: this song's own video")) } else { tip };
        // 2.54: on while the video is in the cover's place; another click brings the cover back
        let tip = if in_cover { tr!("Back to the Cover").to_string() } else { tip };
        let watch = ui.scope_builder(egui::UiBuilder::new().max_rect(video), |ui| icons::button(ui, Icon::Video, VIDEO_BUTTON, in_cover, can, &tip)).inner;
        self.np_hits.video = Some((watch.rect, can));
        if watch.clicked() {
            if in_cover {
                self.close_video();
            } else {
                self.watch_music_video(path);
            }
        }
        // (greyed out, it takes no clicks: the song menus have the same entries)
        watch.context_menu(|ui| self.own_video_items(ui, path));
        let artists = self.lib.artists_of(track);
        let pieces = artist_line(ui, look::text(14.0), pal.secondary, &artists, &track.display_album(), has_album, left.width() - 60.0);
        let (rects, clicked) = paint_links(ui, ui.painter(), pieces, pos2(left.center().x, crect.bottom() + 58.0), pal.secondary, ui.scope_id().with("np-links"));
        self.np_hits.links = rects;
        if instrumental {
            let r = ui.painter().text(pos2(left.center().x, crect.bottom() + 86.0), Align2::CENTER_CENTER, tr!("Instrumental"), look::text(14.0), pal.secondary);
            self.np_hits.instrumental = Some(r);
        }
        if nolyrics && looking {
            // 2.6 (1s): while the song is looked up (or waits for it) "Looking for lyrics…", as a
            // line under the artist; 2.11.1: Get lyrics itself is in the lyrics half only, which
            // the Lyrics button opens; 2.12.0: nothing once LRCLIB had none (the lyrics half
            // says so, "LRCLIB has no lyrics for this song.")
            ui.painter().text(pos2(left.center().x, crect.bottom() + 86.0), Align2::CENTER_CENTER, tr!("Looking for lyrics…"), look::text(14.0), pal.secondary);
        }
        match clicked {
            Some(Link::Artist(name)) => {
                self.open_artist(&name);
                true
            }
            Some(Link::Album) => {
                self.open_album_of(path);
                true
            }
            None => false,
        }
    }

    /// Now Playing's Lyrics: the label, A− / A+ and Lyrics only, then the lyrics (synced ones
    /// follow the song unless the user scrolled the current line away; then "Back to the
    /// current line").  `wide` (Lyrics only, 2.3): centred across the page, 4 px larger.
    /// The lyrics of Now Playing (`wide`: Lyrics only, centred and a step larger), and 2.11's
    /// full-screen player's (`full`: centred, without the Lyrics only button).
    pub(crate) fn np_lyrics(&mut self, ui: &mut Ui, pal: &Palette, path: &str, lyrics: Option<ShownLyrics>, wide: bool, full: bool) {
        let Some(lyrics) = lyrics else {
            // 2.6 (1al): the lyrics half of a song without lyrics, opened with the Lyrics
            // button: a line and Get lyrics in its centre; while LRCLIB is asked the button
            // says so, found lyrics take its place, and when none were found the line says so
            // and the button stays for another try
            let (line, looking) = match self.lyrics_lookup(path) {
                LyricsLookup::Looking => (tr!("No lyrics for this song.").to_string(), true),
                LyricsLookup::NotFound => (tr!("LRCLIB has no lyrics for this song.").to_string(), false),
                LyricsLookup::Other(message) => (message, false),
                LyricsLookup::None => (tr!("No lyrics for this song.").to_string(), false),
            };
            ui.add_space(((ui.available_height() - 66.0) / 2.0).max(0.0));
            ui.vertical_centered(|ui| {
                ui.add(egui::Label::new(RichText::new(line).color(pal.secondary)).wrap());
                ui.add_space(12.0);
                let label = if looking { tr!("Looking for lyrics…") } else { tr!("Get lyrics") };
                let r = pill_widget(ui, pal, Some(Icon::Lyrics), label, true, !looking, true);
                self.np_hits.get_lyrics = Some(r.rect);
                if r.clicked() && !looking {
                    self.get_lyrics(vec![path.to_string()]);
                }
            });
            return;
        };
        let size = self.state.lyrics_size.clamp(playerstate::LYRICS_SIZE_MIN, playerstate::LYRICS_SIZE_MAX);
        // APK 1.2 (issue #96, the user's ask of 2026-12-14: "Remove 'Synced lyrics .lrc file' text
        // and move the increase/decrease font size to where it was. And where increase/decrease
        // font size should be X button so user can go back to jacket display"): the phone's
        // full-screen player (not the Mainstream layout's lyrics page, which has its ⌄) shows
        // A− and A+ on the left and ✕ on the right, back to the cover (`phone_lyrics_closed()`)
        if full && crate::phone::is_phone(ui.ctx()) && !self.main_phone() {
            ui.horizontal(|ui| {
                let small = |t: &str| egui::Button::new(RichText::new(t).font(look::title(13.0))).fill(pal.lcd).corner_radius(8).min_size(vec2(44.0, 30.0));
                let smaller = ui.add_enabled(size > playerstate::LYRICS_SIZE_MIN, small("A−")).on_hover_text(tr!("Smaller lyrics"));
                let bigger = ui.add_enabled(size < playerstate::LYRICS_SIZE_MAX, small("A+")).on_hover_text(tr!("Larger lyrics"));
                self.np_hits.size_buttons = vec![smaller.rect, bigger.rect];
                if bigger.clicked() {
                    self.lyrics_size_step(1);
                }
                if smaller.clicked() {
                    self.lyrics_size_step(-1);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close = icons::button(ui, Icon::Close, 26.0, false, true, tr!("Back to the cover"));
                    self.np_hits.lyrics_close = Some(close.rect);
                    if close.clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(phone_lyrics_close_id(), true));
                    }
                });
            });
        } else {
        // 2.41.0: only the buttons; "Synced lyrics  .lrc file" stood at the left of them until
        // the user asked to remove it (Properties' Lyrics tab still says where lyrics come from)
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                // Lyrics only (2.3): the cover goes and the lyrics fill the page; on while they do
                // (2.34: in the full-screen player too, when its middle holds the jacket and the
                // lyrics side by side; a narrower one shows the lyrics alone anyway)
                if !full || self.full_screen.as_ref().is_some_and(|f| f.side_room) {
                    let expand = icons::button(ui, Icon::Expand, 26.0, self.lyrics_wide, true, tr!("Lyrics only"));
                    self.np_hits.wide_button = Some(expand.rect);
                    if expand.clicked() {
                        self.toggle_lyrics_wide();
                    }
                    ui.add_space(4.0);
                }
                let small = |t: &str| egui::Button::new(RichText::new(t).font(look::title(13.0))).fill(pal.lcd).corner_radius(8).min_size(vec2(44.0, 26.0));
                let bigger = ui.add_enabled(size < playerstate::LYRICS_SIZE_MAX, small("A+")).on_hover_text(tr!("Larger lyrics"));
                let smaller = ui.add_enabled(size > playerstate::LYRICS_SIZE_MIN, small("A−")).on_hover_text(tr!("Smaller lyrics"));
                self.np_hits.size_buttons = vec![smaller.rect, bigger.rect];
                if bigger.clicked() {
                    self.lyrics_size_step(1);
                }
                if smaller.clicked() {
                    self.lyrics_size_step(-1);
                }
            });
        });
        }
        ui.add_space(4.0);
        let lrect = ui.available_rect_before_wrap();
        self.np_hits.lyrics_rect = Some(lrect);
        // (the full-screen player's lyrics are a step larger beside the jacket too)
        let extra = if wide || full { LYRICS_WIDE_EXTRA } else { 0 };
        let font = look::title((size + extra) as f32);
        let plain_font = look::title((playerstate::plain_lyrics_size(size) + extra) as f32);
        let halign = if wide { Align::Center } else { Align::Min };
        let pos_ms = (self.engine.position().unwrap_or(0.0) * 1000.0) as u32;
        let mut seek_to = None;
        let user_scrolled = ui.rect_contains_pointer(lrect) && ui.input(|i| i.smooth_scroll_delta.y != 0.0);
        let back = std::mem::take(&mut self.lyrics_back);
        let mut cur_in_view = None;
        let mut cur_line = None;
        // 2.6 (1j): the current line is kept level with the cover's centre beside it (the middle
        // of the page with Lyrics only), never closer than a line to the top or bottom; the first
        // line starts there, so the lines sit lower before the song reaches them
        let synced = matches!(lyrics, ShownLyrics::Synced(_));
        let h = lrect.height();
        let line_h = ui.painter().layout_no_wrap("Ag".to_string(), font.clone(), pal.text).size().y;
        let mid = match self.np_hits.cover {
            Some(c) if !wide => c.center().y - lrect.top(),
            _ if wide => h / 2.0,
            _ => h / 3.0,
        }
        .clamp(line_h, (h - line_h).max(line_h));
        self.np_hits.lyrics_mid = Some(lrect.top() + mid);
        // the cover moved (the window was resized): the current line follows its centre
        let mid_id = ui.scope_id().with("lyrics-mid");
        let before = ui.ctx().data(|d| d.get_temp::<f32>(mid_id));
        if before.is_some_and(|b| (b - mid).abs() > 1.0) && !self.lyrics_away {
            self.lyrics_line = None;
        }
        ui.ctx().data_mut(|d| d.insert_temp(mid_id, mid));
        // Align::Center puts a rect's centre in the middle of the view: shifted by this, the
        // line's centre lands at `mid`
        let shift = vec2(0.0, h / 2.0 - mid);
        // 2.6 (1ai): a new song's lyrics start at the top (egui would keep the last song's
        // offset, the scroll area's id being the same); scrolling within a song is kept.
        // 2.31 (1bu, the user's report of 2026-12-13: the lyrics stayed where the last song's
        // were): each view (Now Playing's, the full-screen player's) keeps which play it showed
        // last, so one that was not drawn while the song changed starts at the top too (one
        // mark for both had the other keep its offset), a song played again (Repeat One, played
        // again from a list) is a new play, and the scroll area's whole state is reset, since
        // a scroll still moving towards the last song's line (the 0.35 s glide of a new line,
        // or a flick still coasting) carried on past an offset set to 0
        let area_id = ui.make_persistent_id(egui::IdSalt::new("lyrics"));
        let play = (path.to_string(), self.now.as_ref().filter(|n| n.path == path).map(|n| n.token));
        let play_id = area_id.with("np-lyrics-play");
        let new_play = ui.ctx().data(|d| d.get_temp::<(String, Option<u64>)>(play_id)).as_ref() != Some(&play);
        if new_play {
            ui.ctx().data_mut(|d| d.insert_temp(play_id, play));
            egui::scroll_area::State::default().store(ui.ctx(), area_id);
            self.lyrics_away = false;
            self.lyrics_check = false;
            self.lyrics_line = None;
        }
        let area = egui::ScrollArea::vertical().id_salt("lyrics").auto_shrink([false, false]);
        // (Android 1.4.0, the user's report of 2026-12-16, "Weird square outline artifact for
        // lyrics": egui's own fades at the top and bottom of a scrolling area are painted in the
        // page's colour, which the full-screen player's backdrop in the picture's colours is not,
        // so they showed as darker boxes around the lines: off, as on the jacket's back)
        let fade = std::mem::replace(&mut ui.spacing_mut().scroll.fade.strength, 0.0);
        area.show(ui, |ui| {
            // Lyrics only: each line centred on the page
            ui.with_layout(Layout::top_down(halign), |ui| {
                ui.add_space(if synced { (mid - line_h / 2.0).max(6.0) } else { 6.0 });
                match &lyrics {
                    ShownLyrics::Synced(lines) => {
                        let cur = lines.iter().rposition(|(ms, _)| *ms <= pos_ms);
                        let seen = cur.unwrap_or(0); // before the first line: the first one
                        // 2.31 (1bu): the line followed is the first one before the song reaches
                        // it, so a jump back to the start (Previous, a seek to 0, or the last
                        // song's position read for a frame after a change) scrolls up again
                        cur_line = Some(seen);
                        for (i, (ms, text)) in lines.iter().enumerate() {
                            let is_cur = Some(i) == cur;
                            let color = if is_cur { pal.text } else { pal.secondary.gamma_multiply(0.75) };
                            let shown = if text.trim().is_empty() { "…".to_string() } else { text.clone() };
                            let resp = ui.add(egui::Label::new(RichText::new(shown).font(font.clone()).color(color)).wrap().sense(Sense::click()));
                            ui.add_space(10.0);
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                seek_to = Some(*ms as f64 / 1000.0);
                            }
                            if i == seen {
                                cur_in_view = Some(ui.clip_rect().contains_rect(resp.rect));
                                if back {
                                    ui.scroll_to_rect_animation(resp.rect.translate(shift), Some(Align::Center), egui::style::ScrollAnimation::none());
                                }
                            }
                            if i == seen && !back && !self.lyrics_away && self.lyrics_line != Some(i) {
                                ui.scroll_to_rect_animation(resp.rect.translate(shift), Some(Align::Center), egui::style::ScrollAnimation::duration(0.35));
                            }
                        }
                    }
                    ShownLyrics::Plain(text) => {
                        ui.add(egui::Label::new(RichText::new(text).font(plain_font.clone()).color(pal.text)).wrap());
                    }
                    ShownLyrics::Instrumental => {
                        ui.label(RichText::new(tr!("This song is instrumental.")).font(plain_font.clone()).color(pal.secondary));
                    }
                }
                ui.add_space(if synced { (h - mid).max(0.0) } else { h * 0.5 });
            });
        });
        ui.spacing_mut().scroll.fade.strength = fade;
        if matches!(lyrics, ShownLyrics::Synced(_)) {
            if seek_to.is_some() || back {
                self.lyrics_away = false; // follow the line clicked, or the current one again
                if seek_to.is_some() {
                    self.lyrics_line = None;
                }
            } else if user_scrolled || self.lyrics_check {
                // the user scrolls: following stops while the current line is out of view (checked
                // once more after the last scroll, since a scroll shows a frame later)
                if let Some(v) = cur_in_view {
                    self.lyrics_away = !v;
                }
                self.lyrics_check = user_scrolled;
                ui.ctx().request_repaint();
            } else if self.lyrics_away && cur_in_view == Some(true) {
                self.lyrics_away = false; // the current line came back into view
            }
            if !self.lyrics_away && seek_to.is_none() {
                self.lyrics_line = cur_line;
            }
            if self.lyrics_away {
                let label = tr!("Back to the current line");
                let w = text_width(ui, label, &look::title(13.0)) + 36.0;
                let r = Rect::from_center_size(pos2(lrect.center().x, lrect.bottom() - 34.0), vec2(w, 32.0));
                self.np_hits.back = Some(r);
                if floating_pill(ui, pal, r, label, ui.scope_id().with("lyrics-back")) {
                    self.lyrics_back = true;
                    self.lyrics_away = false;
                    ui.ctx().request_repaint();
                }
            }
        }
        if let Some(s) = seek_to {
            self.seek(s);
        }
    }

    /// Now Playing's Up Next: the queue, as in the Up Next panel (double-click plays a song).
    fn np_up_next(&mut self, ui: &mut Ui, pal: &Palette) {
        let any = self.queue.as_ref().is_some_and(|q| q.upcoming_count() > 0);
        ui.horizontal(|ui| {
            ui.add_space(20.0);
            if !self.queue_name.is_empty() {
                let from = tr!("Playing from {name}", name = crate::player::shown_queue_name(&self.queue_name));
                ui.label(RichText::new(from).color(pal.secondary));
            }
            // 2.6 (1h): Clear, asking first, over the rows' right edge
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                if crate::upnext::clear_button(ui, "now-playing", any) {
                    self.ask_clear_up_next();
                }
            });
        });
        ui.add_space(6.0);
        let upcoming = self.queue.as_ref().map(|q| q.up_next(50)).unwrap_or_default();
        self.np_hits.up_next = upcoming.clone();
        if upcoming.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                ui.label(RichText::new(tr!("Nothing comes after this song.")).color(pal.secondary));
            });
            return;
        }
        // 2.3: dragged to another place, or removed with a right click (crate::upnext)
        let rows: Vec<(String, String, Option<Color32>)> = upcoming
            .iter()
            .map(|path| {
                let t = self.lib.track(path);
                let title = t.map(|t| t.display_title()).unwrap_or_else(|| path.clone());
                (title, t.map(|t| tr_name(&t.display_artist()).to_string()).unwrap_or_default(), self.label_of("song", path))
            })
            .collect();
        let titled: Vec<bool> = upcoming.iter().map(|p| self.can_watch_video(p)).collect();
        let action = egui::ScrollArea::vertical()
            .id_salt("np-up-next")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::upnext::rows(ui, pal, "now-playing", rows.len(), 44.0, 12.0, &titled, |p, rect, i| {
                    let (title, artist, label) = &rows[i];
                    let dx = if let Some(c) = label {
                        crate::labels::paint_dot(p, rect.left_top() + vec2(20.0 + crate::labels::DOT / 2.0, 13.0), *c, None);
                        crate::labels::DOT + 6.0
                    } else {
                        0.0
                    };
                    p.text(rect.left_top() + vec2(20.0 + dx, 5.0), Align2::LEFT_TOP, title, look::title(13.0), pal.text);
                    p.text(rect.left_top() + vec2(20.0, 24.0), Align2::LEFT_TOP, artist, look::text(11.5), pal.secondary);
                })
            })
            .inner;
        self.up_next_action(action);
    }

    /// Now Playing's Details: the song's description, as one block centred in the right half
    /// (2.3; a long value such as the file's path wraps within it, and a block taller than the
    /// page starts at the top and scrolls); its artists are links.
    fn np_details(&mut self, ui: &mut Ui, pal: &Palette, track: &Track) {
        let (comment, verdict) = self.details_extra(&track.path);
        let n_album = self.lib.album_of(&track.path).map(|a| a.tracks.len()).unwrap_or(0);
        let artists = if track.artist.is_empty() { vec![] } else { musiclib::split_artists(&track.artist, &self.lib.known) };
        let pages = realhires::samename::page_names(artists.clone(), track); // 2.62
        let mut rows = song_details(track, n_album, &comment, verdict.as_ref(), &artists);
        rows.extend(crate::moodpages::detail_rows(self.moods.map.get(&track.path))); // 2.4: the estimated mood, tempo and key
        let genres = self.lib.genre_parts(&track.genre_field()); // 2.6 (1d): each genre a link
        let mut open_genre = None;
        // the labels are English (`song_details()`), shown in the language in use
        self.np_hits.details = rows.iter().map(|(k, v)| format!("{}: {v}", i18n::tr(k))).collect();
        let mut open = None;
        let label_w = rows.iter().map(|(k, _)| text_width(ui, i18n::tr(k), &look::text(13.0))).fold(0.0, f32::max) + 18.0;
        let view_h = ui.available_height();
        self.np_hits.details_view = Some(ui.available_rect_before_wrap());
        // the block's height in the last frame (it is known once drawn), to centre it
        let height_id = ui.scope_id().with("np-details-height");
        let last_h: f32 = ui.ctx().data(|d| d.get_temp(height_id)).unwrap_or(0.0);
        let mut block = Rect::NOTHING;
        egui::ScrollArea::vertical().id_salt("np-details").auto_shrink([false, false]).show(ui, |ui| {
            // the values' column: as wide as the longest value, at most DETAILS_VALUE_W (a long path wraps)
            let widest = rows.iter().flat_map(|(_, v)| v.lines()).map(|l| text_width(ui, l, &look::text(13.0))).fold(80.0, f32::max);
            let value_w = widest.min(DETAILS_VALUE_W).min(ui.available_width() - label_w - 44.0).max(80.0);
            let indent = ((ui.available_width() - label_w - ui.spacing().item_spacing.x - value_w) / 2.0).max(20.0);
            ui.add_space(if last_h > 0.0 && last_h + 24.0 < view_h { (view_h - last_h) / 2.0 } else { 4.0 });
            let top = ui.cursor().top();
            for (i, (k, v)) in rows.iter().enumerate() {
                if i > 0 {
                    ui.add_space(7.0);
                }
                let row = ui.horizontal_top(|ui| {
                    ui.add_space(indent);
                    ui.vertical(|ui| {
                        ui.set_width(label_w);
                        ui.label(RichText::new(i18n::tr(k)).font(look::text(13.0)).color(pal.secondary));
                    });
                    ui.vertical(|ui| {
                        ui.set_width(value_w);
                        if *k == "Artist" && !artists.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for (i, name) in artists.iter().enumerate() {
                                    if i > 0 {
                                        ui.label(RichText::new(", ").font(look::text(13.0)).color(pal.text));
                                    }
                                    let r = ui.add(egui::Link::new(RichText::new(name).font(look::text(13.0)).color(pal.text)));
                                    self.np_hits.detail_links.push((r.rect, pages[i].clone()));
                                    if r.clicked() {
                                        open = Some(pages[i].clone());
                                    }
                                }
                            });
                        } else if *k == "Genre" && !genres.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                let (rects, clicked) = genre_links(ui, &genres, Some(look::text(13.0)), pal.text);
                                self.np_hits.genre_links.extend(rects);
                                open_genre = clicked.or(open_genre.take());
                            });
                        } else {
                            ui.add(egui::Label::new(RichText::new(v).font(look::text(13.0)).color(pal.text)).wrap());
                        }
                    });
                });
                block = block.union(Rect::from_min_max(pos2(row.response.rect.left() + indent, top), row.response.rect.max));
                if *k == "Format" {
                    // 2.5: hovering the format shows the quality tooltip (bit rate, sample rate)
                    let r = row.response.rect;
                    crate::leaderboard::format_row_tip(ui, Rect::from_min_max(pos2(r.left() + indent, r.top()), r.max), track);
                }
            }
            ui.add_space(8.0);
        });
        if (block.height() - last_h).abs() > 0.5 && block.is_positive() {
            ui.ctx().data_mut(|d| d.insert_temp(height_id, block.height()));
            ui.ctx().request_repaint(); // centred in the next frame
        }
        self.np_hits.details_block = block.is_positive().then_some(block);
        if let Some(name) = open {
            self.open_artist(&name);
        }
        if let Some(genre) = open_genre {
            self.open_genre(&genre);
        }
    }

    // ------------------------------------------------------------ settings ---

    fn settings_page(&mut self, ui: &mut Ui, pal: &Palette) {
        if crate::phone::is_phone(ui.ctx()) {
            self.settings_page_phone(ui, pal);
            return;
        }
        page_title(ui, pal, tr!("Settings"));
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(180.0, height), Layout::top_down(Align::Min), |ui| {
                // 2.7 (item 6): the player's own group Add-ons after the shared ones; 2.28: the
                // tabs of `SETTINGS_TABS`, Profiles first
                for (i, (g, _)) in SETTINGS_TABS.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(170.0, 30.0), Sense::click());
                    let sel = self.settings_group == i;
                    if sel {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.accent);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
                    }
                    let color = if sel { pal.on_accent } else { pal.text };
                    let label = elided(ui, i18n::tr(g), look::text(13.0), color, rect.width() - 14.0);
                    ui.painter().galley(pos2(rect.left() + 10.0, rect.center().y - label.size().y / 2.0), label, color);
                    if resp.clicked() {
                        self.settings_group = i;
                    }
                }
                ui.add_space(12.0);
                self.settings_about_buttons(ui);
            });
            ui.add_space(18.0);
            ui.vertical(|ui| self.settings_tab_ui(ui, pal));
        });
    }

    /// Issue #13 item 9: Settings on a phone. The tabs as rows a finger can hit, with the About
    /// buttons under them; a tab opens over the whole width, and Back returns to the list
    /// (`Phone::settings_tab`).
    fn settings_page_phone(&mut self, ui: &mut Ui, pal: &Palette) {
        if self.phone.settings_tab {
            self.settings_tab_ui(ui, pal);
            return;
        }
        page_title(ui, pal, tr!("Settings"));
        self.phone.setting_rows.clear();
        egui::ScrollArea::vertical().id_salt("settings-phone-tabs").auto_shrink([false, false]).show(ui, |ui| {
            // the profile in use and Switch Profile… (the user's ask of 2026-12-13: "Make sure
            // to be able to switch accounts")
            self.phone_profile_header(ui, pal);
            for (i, (g, _)) in SETTINGS_TABS.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                if resp.hovered() || resp.is_pointer_button_down_on() {
                    ui.painter().rect_filled(rect, CornerRadius::same(8), pal.row_hover);
                }
                let label = elided(ui, i18n::tr(g), look::text(16.0), pal.text, rect.width() - 50.0);
                ui.painter().galley(pos2(rect.left() + 10.0, rect.center().y - label.size().y / 2.0), label, pal.text);
                ui.painter().text(rect.right_center() - vec2(14.0, 0.0), Align2::RIGHT_CENTER, "›", look::text(20.0), pal.secondary);
                self.phone.setting_rows.push((g.to_string(), rect));
                if resp.clicked() {
                    self.settings_group = i;
                    self.phone.settings_tab = true;
                }
            }
            ui.add_space(14.0);
            self.settings_about_buttons(ui);
        });
    }

    /// The About box, Show Log… and Copy Diagnostic Information, under the Settings tabs.
    fn settings_about_buttons(&mut self, ui: &mut Ui) {
        // under the group list: the About box (2.1: there is no Help menu), Show Log… and
        // Copy Diagnostic Information (2.6, 12: `logwin.rs`); Check for Updates… is on the
        // Updates page only (2.9: the user asked to remove the second one, which was here)
        self.about_buttons.clear();
        let r = crate::style::flat_button(ui, &tr!("About {app}", app = realhires::APP_NAME), true);
        self.about_buttons.push(("About", r.rect));
        if r.clicked() {
            self.scanner.show_about();
        }
        let r = crate::style::flat_button(ui, tr!("Show Log…"), true);
        self.about_buttons.push(("Show Log…", r.rect));
        if r.clicked() {
            self.show_log();
        }
        let copied = self.diag_copied.is_some_and(|t| t.elapsed() < crate::logwin::COPIED);
        let label = if copied { tr!("Copied") } else { tr!("Copy Diagnostic Information") };
        let r = crate::style::flat_button(ui, label, true);
        self.about_buttons.push(("Copy Diagnostic Information", r.rect));
        if r.clicked() {
            self.copy_diagnostics(ui.ctx());
        }
        if copied {
            ui.ctx().request_repaint_after(crate::logwin::COPIED);
        }
    }

    /// The Settings tab chosen (`settings_group`): its title and its settings.
    fn settings_tab_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let (tab, groups) = SETTINGS_TABS.get(self.settings_group).copied().unwrap_or(SETTINGS_TABS[0]);
        ui.label(RichText::new(i18n::tr(tab)).font(look::title(20.0)).color(pal.text));
        ui.add_space(8.0);
        let view = egui::ScrollArea::vertical().id_salt("settings-page").auto_shrink([false, false]).show(ui, |ui| {
            look::clear_of_scroll_bar(ui); // 2.13: the theme tiles ran under the floating bar
            if tab == ADDONS_GROUP {
                self.addons_settings_ui(ui, pal); // 2.7 (item 6): no settings of settings.json
                return;
            }
            if tab == PROFILES_GROUP {
                self.profiles_settings(ui, pal); // 2.24 (item 8): profiles.json
                return;
            }
            for (k, group) in groups.iter().copied().enumerate() {
                if groups.len() > 1 {
                    // 2.28: a tab of several groups names each of them
                    if k > 0 {
                        ui.add_space(18.0);
                    }
                    ui.label(RichText::new(i18n::tr(group)).font(look::title(16.0)).color(pal.text));
                    ui.add_space(6.0);
                }
                self.settings_group_ui(ui, pal, group);
            }
            ui.add_space(16.0);
            if setting_actions(ui, |ui| setting_button(ui, tr!("Restore the defaults of this group"), true)).clicked() {
                let defaults = Settings::default();
                let draft = self.settings_draft();
                for info in Settings::field_info().into_iter().filter(|i| groups.contains(&i.group)) {
                    if let Some(v) = defaults.get(info.name) {
                        let _ = draft.set(info.name, v);
                    }
                }
                self.settings_changed();
                if groups.contains(&"Playback") && (!self.state.shuffle_keep.is_empty() || self.state.shuffle_gap != 0) {
                    self.state.shuffle_keep.clear(); // 2.6.1 (1ar): shuffle's options too
                    self.set_shuffle_gap(0);
                }
            }
            if crate::phone::is_phone(ui.ctx()) {
                ui.add_space(28.0); // the last row clear of the page's foot (APK 1.2)
            }
        });
        self.settings_view = view.inner_rect;
    }

    /// One group of settings.json on the Settings page: its buttons, its rows and what the
    /// player adds to it.
    fn settings_group_ui(&mut self, ui: &mut Ui, pal: &Palette, group: &str) {
        self.settings_actions(ui, pal, group);
        let mut draft = self.settings_draft().clone();
        let before = draft.clone();
        let mut error = None;
        // 2.6.1 (1ar): shuffle's options are the last rows of Playback (kept in player.json)
        let (mut keep, mut gap) = (self.state.shuffle_keep.clone(), self.state.shuffle_gap);
        // issue #13 item 9: on a phone each setting's control goes under its name, since two
        // columns do not fit its width
        let phone = crate::phone::is_phone(ui.ctx());
        let choices = &self.scanner.choices;
        // (Android 1.3.0: the setting a stage of Playback info opened, scrolled to and lit up,
        // `phoneinfo::goes()`)
        let focus = self.phone.setting_focus.filter(|_| phone);
        let mut focus_now = focus;
        let mut rows = |ui: &mut Ui| {
            // (the phone app checks no desktop updates, so it has no switch for that)
            // (Android 1.3.0: Download from the internet, `netpolicy.rs`, and the tilting cover,
            // `phonetilt.rs`, only on a phone)
            for info in Settings::field_info().into_iter().filter(|i| {
                i.group == group
                    && (phone || !realhires::settings::PHONE_ONLY.contains(&i.name))
                    && !(cfg!(target_os = "android") && realhires::settings::COMPUTER_ONLY.contains(&i.name))
            }) {
                let lit = focus.filter(|(name, _)| *name == info.name);
                let under = lit.map(|_| (ui.painter().add(egui::Shape::Noop), ui.cursor().top()));
                if let Some(e) = crate::dialogs::setting_row(ui, &info, &mut draft, choices) {
                    error = Some(e);
                }
                if let (Some((_, since)), Some((shape, top))) = (lit, under) {
                    let r = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.min_rect().bottom()).expand2(vec2(6.0, 5.0));
                    let now = ui.input(|i| i.time);
                    if since.is_none() {
                        ui.scroll_to_rect(r, Some(Align::Center));
                    }
                    let age = since.map_or(0.0, |t| now - t);
                    let left = (1.0 - age / crate::phoneinfo::LIT_S).clamp(0.0, 1.0) as f32;
                    ui.painter().set(shape, egui::Shape::rect_filled(r, CornerRadius::same(10), pal.accent.gamma_multiply(0.22 * left)));
                    focus_now = (left > 0.0).then_some((info.name, Some(since.unwrap_or(now))));
                    ui.ctx().request_repaint();
                }
                if phone {
                    ui.add_space(10.0);
                }
            }
            if group == "Playback" {
                crate::player::shuffle_setting_rows(ui, &mut keep, &mut gap);
            }
        };
        if phone {
            ui.vertical(|ui| {
                // tick boxes and other controls a finger can hit
                let sp = ui.spacing_mut();
                sp.icon_width = 24.0;
                sp.icon_width_inner = 14.0;
                sp.interact_size.y = 36.0;
                rows(ui)
            });
        } else {
            egui::Grid::new(("settings-grid", group)).num_columns(2).spacing([16.0, 10.0]).show(ui, rows);
        }
        if focus.is_some() {
            self.phone.setting_focus = focus_now;
        }
        if keep != self.state.shuffle_keep || gap != self.state.shuffle_gap {
            self.state.shuffle_keep = realhires::playqueue::clean_keep(&keep);
            self.set_shuffle_gap(gap);
        }
        if let Some(e) = error {
            ui.label(RichText::new(tr_text(&e)).color(pal.accent));
        }
        if draft != before {
            *self.settings_draft() = draft;
            self.settings_changed();
        }
        if group == "Playback" {
            self.places_settings_ui(ui, pal); // 2.4: what is sent, the lookup, Forget play locations…
        }
        if group == "Scrobbling" {
            self.discord_settings(ui, pal); // whether Discord shows what plays
            self.scrobbling_settings(ui, pal); // 2.8 (item 18): the services, Add a Service…
        }
        if group == "Appearance" {
            if !self.font_used.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(tr!("Font in use: {font}.", font = self.font_used)).color(pal.secondary));
            }
            self.layout_settings_ui(ui, pal); // 2.5: Settings → Appearance → Layout
            self.customize_ui(ui, pal); // 2.20 (item 17): colours and panels in one place
            self.logo_settings_ui(ui, pal); // 2.41: a picture of the user's own as the app's logo
            ui.add_space(14.0);
            ui.label(RichText::new(tr!("Themes")).font(look::title(15.0)).color(pal.text));
            ui.add_space(4.0);
            self.theme_switcher(ui, pal); // 2.12: every theme to click, the default, the previous one
            ui.add_space(10.0);
            self.theme_editor(ui, pal);
        }
    }

    /// The buttons above a settings group: what the 1.x app did from its menus.
    /// A folder row of a song table opened: a folder of the library, or (2.13) a folder of
    /// another computer on the Network page.
    pub(crate) fn open_folder_row(&mut self, key: String) {
        if key.starts_with(crate::netpage::NET_PREFIX) {
            self.go(Page::Network(key));
        } else {
            self.go(Page::Folders(Some(key)));
        }
    }

    fn settings_actions(&mut self, ui: &mut Ui, pal: &Palette, group: &str) {
        let mut any = true;
        match group {
            "Network" => self.network_settings(ui, pal), // 2.13 (item 10)
            "Library" => {
                let phone = crate::phone::is_phone(ui.ctx());
                setting_actions(ui, |ui| {
                    let busy = self.library_status().is_some();
                    if setting_button(ui, tr!("Update the library now"), !busy).clicked() {
                        self.update_library();
                    }
                    if setting_button(ui, tr!("Scan library"), true)
                        .on_hover_text(tr!("Check the library folders for fake hi-res and fake lossless files in the quality checker"))
                        .clicked()
                    {
                        self.check_library();
                    }
                    if setting_button(ui, tr!("Download lyrics for the whole library…"), true).clicked() {
                        self.lyrics_for_library();
                    }
                    if setting_button(ui, tr!("Look up the library on MusicBrainz now"), !self.musicbrainz_busy()).clicked() {
                        self.lookup_library(true);
                    }
                    if setting_button(ui, tr!("Open the quality checker"), true).clicked() {
                        self.go(Page::Quality);
                    }
                    // 2.26 (item 3): the CD ripper (not on a phone, which has no CD drive)
                    if !phone && ui.add_enabled(self.rip_win.is_none(), egui::Button::new(tr!("Rip an Audio CD…"))).clicked() {
                        self.open_rip(ui.ctx());
                    }
                    if setting_button(ui, tr!("Clear the play history…"), true).clicked() {
                        self.confirm = Some(crate::player::ConfirmAction::ClearHistory);
                    }
                    // 2.3: custom tabs (files put into a folder: the desktop's, APK 1.2)
                    if !phone {
                        if ui.button(tr!("Import tab…")).clicked() {
                            self.import_tab_dialog();
                        }
                        if ui
                            .button(tr!("Open tabs folder"))
                            .on_hover_text(realhires::smarttabs::tabs_folder().to_string_lossy())
                            .clicked()
                        {
                            self.open_tabs_folder();
                        }
                    }
                });
                if !phone {
                    ui.label(
                        RichText::new(tr!("Tab files (.json) put into the tabs folder appear in the sidebar and on the Library page."))
                            .color(pal.secondary),
                    );
                    let problems = self.tab_problems_text();
                    if !problems.is_empty() {
                        ui.label(RichText::new(problems).color(crate::style::error_color(pal)));
                    }
                }
                self.hidden_settings_ui(ui, pal); // 2.6 (1ab): the songs taken out with Remove from Library
                self.library_data_settings(ui, pal); // 2.8 (item 13): Export/Import My Data, data from another computer
                let n = self.lib.tracks.len();
                let text = match self.status_line() {
                    Some(s) => s,
                    None => tr!(
                        "{songs} in {albums}.",
                        songs = crate::style::count(n, n_!("1 song"), n_!("{n} songs")),
                        albums = crate::style::count(self.lib.albums.len(), n_!("1 album"), n_!("{n} albums"))
                    ),
                };
                ui.label(RichText::new(text).color(pal.secondary));
            }
            "Playback" => {
                // (wrapped: a row wider than a phone's screen widens the whole page, and the
                // texts under it then run off the screen's edge)
                setting_actions(ui, |ui| {
                    if setting_button(ui, tr!("Equalizer…"), true).clicked() {
                        self.eq_open = true;
                    }
                    if setting_button(ui, tr!("DSP Manager…"), true).clicked() {
                        self.open_dsp(); // 2.5: the DSP chain
                    }
                    if setting_button(ui, tr!("List the output devices again"), true).clicked() {
                        self.fill_choices();
                    }
                    // 2.18 (item 5): the ReplayGain Scan window for every song of the library
                    if setting_button(ui, tr!("ReplayGain Scan of the Whole Library…"), self.rg_scan.is_none()).clicked() {
                        self.replaygain_scan_library();
                    }
                });
            }
            "Lyrics" => {
                setting_actions(ui, |ui| {
                    if setting_button(ui, tr!("Download lyrics for the whole library…"), true).clicked() {
                        self.lyrics_for_library();
                    }
                });
            }
            "Saved results" => {
                match &self.scanner.store {
                    Some(st) => {
                        let s = st.stats();
                        ui.label(RichText::new(tr!(
                            "{results} saved for {files} in {path} ({mb} MB, of which graphs {graphs} MB).",
                            results = crate::style::count(s.results as usize, n_!("1 result"), n_!("{n} results")),
                            files = crate::style::count(s.files as usize, n_!("1 file"), n_!("{n} files")),
                            path = s.path.display(),
                            mb = realhires::pyfmt::f(s.disk_bytes as f64 / 1e6, 1),
                            graphs = realhires::pyfmt::f(s.graph_bytes as f64 / 1e6, 1)
                        )).color(pal.secondary));
                    }
                    None => {
                        ui.label(RichText::new(tr!("Saving results is turned off, or the saved results cannot be opened.")).color(pal.secondary));
                    }
                }
                if setting_actions(ui, |ui| setting_button(ui, tr!("Delete all saved results…"), true)).clicked() {
                    self.scanner.forget_saved_ask();
                }
            }
            "Detection" | "Scanning" | "Display" | "Fixing" => {
                setting_actions(ui, |ui| {
                    if setting_button(ui, tr!("Open the quality checker"), true).clicked() {
                        self.go(Page::Quality);
                    }
                });
            }
            "Updates" if cfg!(target_os = "android") => {
                // the phone app (APK 1.1): its own version and releases, installed by Android's
                // installer (`updatewin`, `androidupdate`)
                ui.label(RichText::new(tr!("You have version {version}.", version = crate::APP_VERSION)).color(pal.text));
                setting_actions(ui, |ui| {
                    if setting_button(ui, tr!("Check for Updates…"), !self.updates.checking()).clicked() {
                        self.check_updates_now();
                    }
                    if setting_button(ui, tr!("Open the Release Page"), true).clicked() {
                        let _ = crate::web::open_url(&format!("{}/releases", realhires::PROJECT_URL));
                    }
                });
                ui.label(
                    RichText::new(tr!("Android installs an update over this copy after you confirm it; your library, playlists, settings and other data are kept."))
                        .color(pal.secondary),
                );
            }
            "Updates" => {
                // 2.8 (item 15): the version in use and Check for Updates…
                ui.label(RichText::new(tr!("You have version {version}.", version = crate::APP_VERSION)).color(pal.text));
                if ui.add_enabled(!self.updates.checking(), egui::Button::new(tr!("Check for Updates…"))).clicked() {
                    self.check_updates_now();
                }
                ui.label(
                    RichText::new(tr!("An update replaces this copy of the app where it is; your library, playlists, settings and other data are kept."))
                        .color(pal.secondary),
                );
            }
            _ => any = false,
        }
        if any {
            ui.add_space(12.0);
        }
    }
}

impl Player {
    /// Settings → Appearance: the themes folder, and make, edit and export themes.
    fn theme_editor(&mut self, ui: &mut Ui, pal: &Palette) {
        use realhires::themes;
        if self.file_themes_read.elapsed() > std::time::Duration::from_secs(2) {
            self.reload_file_themes();
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
        let chosen = self.settings_draft().theme.clone();
        let dark_now = ui.ctx().global_style().visuals.dark_mode;
        let all = self.all_themes();
        let current = themes::resolve(&chosen, dark_now, &all);
        let custom = self.custom_themes.iter().position(|t| t.name == chosen);
        let file = self.theme_file(&chosen).map(|p| p.to_path_buf());
        ui.label(RichText::new(tr!("Theme files (.json) put into the themes folder appear in this menu.")).color(pal.secondary));
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("Open themes folder")).on_hover_text(themes::folder(None).to_string_lossy()).clicked() {
                let dir = themes::folder(None);
                match std::fs::create_dir_all(&dir) {
                    Ok(()) => crate::style::open_with_default_app(&dir.to_string_lossy()),
                    Err(e) => {
                        self.scanner.info =
                            Some((tr!("Themes folder").into(), tr!("The themes folder could not be made: {e}.", e = e)))
                    }
                }
            }
            let clicked = ui.button(tr!("Import theme…")).clicked();
            if let Some(path) = crate::folderbrowse::file(ui.ctx(), clicked, "theme-import", tr!("Import theme…"), &["json"], || {
                crate::filepick::FileDialog::new().add_filter(tr!("Universal Music Player theme"), &["json"]).pick_file()
            }) {
                self.import_theme_path(&path);
            }
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("New theme…")).on_hover_text(tr!("A copy of the theme in use, to change as you like")).clicked() {
                let name = themes::copy_name(&current.name, &all);
                let _ = self.apply_name(crate::player::NameAction::NewTheme(current.name.clone()), &name);
            }
            if ui.button(tr!("Export…")).clicked() {
                if let Some(path) = crate::filepick::FileDialog::new()
                    .add_filter(tr!("Universal Music Player theme"), &["json"])
                    .set_file_name(format!("{}.json", current.name))
                    .save_file()
                {
                    if let Err(e) = std::fs::write(&path, themes::export_theme(&current)) {
                        self.scanner.info = Some((tr!("Export theme").into(), tr!("The theme could not be saved: {e}.", e = e)));
                    }
                }
            }
            if let Some(i) = custom {
                if ui.button(tr!("Rename…")).clicked() {
                    let n = self.custom_themes[i].name.clone();
                    self.ask_name(tr!("Rename Theme"), &n.clone(), crate::player::NameAction::RenameTheme(n));
                }
                if ui.button(tr!("Delete…")).clicked() {
                    self.confirm = Some(crate::player::ConfirmAction::DeleteTheme(self.custom_themes[i].name.clone()));
                }
            }
        });
        if let Some(f) = file {
            ui.add_space(6.0);
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ui.label(
                RichText::new(tr!(
                    "“{theme}” comes from the file {file} in the themes folder. Change that file, or make a copy you can \
                     change here with New theme…",
                    theme = chosen,
                    file = name
                ))
                .color(pal.secondary),
            );
            return;
        }
        ui.add_space(6.0);
        let Some(i) = custom else {
            ui.label(
                RichText::new(tr!(
                    "“{theme}” is a built-in theme and cannot be changed; “New theme…” makes a copy you can edit.",
                    theme = if chosen == themes::SYSTEM {
                        tr!("{theme} ({current})", theme = i18n::tr(&chosen), current = i18n::tr(&current.name))
                    } else {
                        i18n::tr(&chosen).to_string()
                    }
                ))
                .color(pal.secondary),
            );
            return;
        };
        let mut t = self.custom_themes[i].clone();
        let before = t.clone();
        egui::Grid::new("theme-colours").num_columns(4).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.label(tr!("Dark theme"));
            ui.checkbox(&mut t.dark, "");
            ui.end_row();
            for (k, key) in themes::COLOR_KEYS.iter().enumerate() {
                ui.label(i18n::tr(themes::color_label(key)));
                let mut c = look::parse_hex(&t.colors[k]);
                if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
                    t.colors[k] = look::to_hex(c);
                }
                if k % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        // 2.3: every other colour the app draws; unset, a colour follows the eight above
        // (its button shows the derived colour) until it is changed, and Reset makes it
        // follow them again
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("More colours")).font(look::title(13.0)).color(pal.text));
        ui.label(
            RichText::new(tr!(
                "Unless the theme sets them, these follow the colours above. Reset makes a colour follow them again."
            ))
            .color(pal.secondary),
        );
        ui.add_space(4.0);
        // two colours a row where the page is wide enough, else one (the 1024-pixel screens)
        let per_row = if ui.available_width() >= 660.0 { 2 } else { 1 };
        egui::Grid::new("theme-more-colours").num_columns(3 * per_row).spacing([10.0, 8.0]).show(ui, |ui| {
            for (k, key) in themes::EXTRA_COLOR_KEYS.iter().enumerate() {
                ui.label(i18n::tr(themes::extra_color_label(key)));
                let set = t.extra_color(key).is_some();
                let mut c = look::parse_hex(&t.any_color(key));
                let r = egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque);
                if r.changed() {
                    t.set_extra(key, Some(&look::to_hex(c)));
                }
                if set {
                    if ui.small_button(tr!("Reset")).clicked() {
                        t.set_extra(key, None);
                    }
                } else {
                    ui.label(RichText::new(tr!("automatic")).small().color(pal.secondary));
                }
                if k % per_row == per_row - 1 {
                    ui.end_row();
                }
            }
        });
        if t != before {
            self.custom_themes[i] = t;
            self.themes_changed();
        }
    }
}

/// The colour-label kind of a grouping page's cards (2.3: `playerstate::LABEL_KINDS`).
pub fn label_kind(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "artists" => "artist",
        "album_artists" => "album_artist",
        "genres" => "genre",
        "years" => "year",
        "composers" => "composer",
        _ => return None,
    })
}

fn back_link(ui: &mut Ui, pal: &Palette, label: &str) -> egui::Response {
    let font = look::text(13.0);
    let w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), pal.accent).size().x) + 22.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
    icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(16.0, 16.0)), Icon::Back, pal.accent);
    ui.painter().text(pos2(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, label, font, pal.accent);
    ui.add_space(6.0);
    resp
}

/// "Today 14:05", "Yesterday 09:12" or "24 Nov 2026".
pub fn played_label(ts: f64) -> String {
    if ts <= 0.0 {
        return String::new();
    }
    let now = realhires::stats::local_parts(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0));
    let t = realhires::stats::local_parts(ts);
    let day = |p: &realhires::stats::LocalParts| chrono::NaiveDate::from_ymd_opt(p.year, p.month, p.day);
    let secs = ts.floor() as i64;
    let minute = chrono::DateTime::from_timestamp(secs, 0).map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default();
    match (day(&now), day(&t)) {
        (Some(a), Some(b)) if a == b => tr!("Today {time}", time = minute),
        // "Yesterday" as the Python app shows it, with the time after it
        (Some(a), Some(b)) if a.pred_opt() == Some(b) => format!("{} {minute}", tr!("Yesterday")),
        _ => tr_text(&realhires::stats::day_label(&format!("{:04}-{:02}-{:02}", t.year, t.month, t.day))),
    }
}

/// 2.40: the songs of a list on the screen, of the rows `ScrollArea::show_rows()` draws (`folders`
/// rows come before the songs; the last row it draws lies under the edge, but at the end).
pub(crate) fn songs_on_screen(range: &std::ops::Range<usize>, folders: usize, total: usize) -> std::ops::Range<usize> {
    let end = if range.end < total { range.end.saturating_sub(1) } else { range.end };
    range.start.saturating_sub(folders)..end.saturating_sub(folders)
}

/// 2.30 (issue #13 1bq): the rows of a list that is part of a page scrolling as a whole: the
/// room of every row is taken, and only the rows inside the page's view are drawn (`add` is
/// given their range, as `ScrollArea::show_rows()` gives it).
fn rows_in_page(ui: &mut Ui, rh: f32, total: usize, add: &mut dyn FnMut(&mut Ui, std::ops::Range<usize>)) {
    let pitch = rh + ui.spacing().item_spacing.y;
    let top = ui.cursor().top();
    let clip = ui.clip_rect();
    let first = (((clip.top() - top) / pitch).floor().max(0.0) as usize).min(total);
    let last = ((((clip.bottom() - top) / pitch).ceil().max(0.0) as usize) + 1).clamp(first, total);
    if first > 0 {
        ui.add_space(first as f32 * pitch);
    }
    add(ui, first..last);
    if last < total {
        ui.add_space((total - last) as f32 * pitch - ui.spacing().item_spacing.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.28: every group of settings.json is on exactly one tab of the Settings page, and no
    /// tab names a group that does not exist (a new group would otherwise be on no tab).
    #[test]
    fn every_settings_group_is_on_exactly_one_tab_228() {
        let groups: std::collections::BTreeSet<&str> = realhires::settings::Settings::field_info().iter().map(|f| f.group).collect();
        for g in &groups {
            let tabs: Vec<&str> = SETTINGS_TABS.iter().filter(|(_, gs)| gs.contains(g)).map(|(n, _)| *n).collect();
            assert_eq!(tabs.len(), 1, "{g} is on the tabs {tabs:?}");
        }
        for (name, gs) in SETTINGS_TABS {
            for g in *gs {
                assert!(groups.contains(g), "the tab {name} names {g}, which is no group of settings.json");
            }
        }
        assert_eq!(SETTINGS_TABS[0].0, PROFILES_GROUP, "Profiles at the top");
        assert_eq!(settings_tab_of("Detection"), settings_tab_of("Lyrics"), "one tab for scanning, detection, fixing and lyrics");
    }

    /// The LCD's "Artist, Artist — Album" at every width, as the Python app's
    /// `test_artist_line_cuts_names_without_a_dangling_comma`: each name a link, cut with "…",
    /// and a name with no room left goes with its ", " ("June Harbor,  — Northern Lig…" before).
    #[test]
    fn artist_line_cuts_names_without_a_dangling_comma() {
        let ctx = egui::Context::default();
        let names = vec!["June Harbor".to_string(), "Aurora Fields".to_string()];
        let mut seen = std::collections::BTreeSet::new();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))), ..Default::default() };
        ctx.run_ui(input, |ui| {
            let font = FontId::proportional(12.0);
            let mut width = 400.0;
            while width > 40.0 {
                let pieces = artist_line(ui, font.clone(), Color32::WHITE, &names, "Northern Lights", true, width);
                let line: String = pieces.iter().map(|(g, _)| shown(g)).collect();
                let links: Vec<String> = pieces.iter().filter_map(|(_, l)| match l { Some(Link::Artist(n)) => Some(n.clone()), _ => None }).collect();
                assert_eq!(links, names[..links.len()].to_vec(), "{width}: {line}");
                assert!(!line.contains(",  —") && !line.starts_with(", "), "{width}: {line}");
                assert_eq!(pieces.last().map(|p| p.1.clone()), Some(Some(Link::Album)), "{width}: {line}");
                if links.len() == 1 {
                    assert!(shown(&pieces[0].0).ends_with('…'), "{width}: {line}"); // more artists follow
                }
                if width >= 300.0 {
                    assert_eq!(line, "June Harbor, Aurora Fields — Northern Lights");
                }
                seen.insert(links.len());
                width -= 3.0;
            }
        })
        .drop_without_applying_deltas();
        assert!(seen.contains(&1) && seen.contains(&2), "{seen:?}");
    }

}
