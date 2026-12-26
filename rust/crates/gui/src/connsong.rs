//! 2.59 / Android 1.12.0: the rest of a song's menu while another computer's library is in use
//! (`connlib.rs`), the user's report of 2026-12-26 on the phone's ⋯ ("limited options for ..."),
//! as far as it leaves the files of that computer alone ("No need to edit meta data from phone"):
//!
//! * Properties…: what is known about the song, to read (`ConnSong`): a page on a phone, a window
//!   on a computer.
//! * Add to Audiobooks, Remove from Audiobooks: saved there, for every profile, as a mood is
//!   (`Change::Audiobook`); a computer of an older version does not know it, and this one says so.
//! * Pin to Home: a phone keeps what it pinned of each computer with its pairing
//!   (`remote::Home`), apart from the pins of its own songs.

use egui::{pos2, vec2, Rect, RichText, Ui};
use realhires::i18n;
use realhires::remote::Home;
use realhires::stats::thousands;
use realhires::{n_, netshare, tr};

use crate::look::{self, Palette};
use crate::phone::PhonePage;
use crate::player::Player;

/// The version from which on a computer tells its audiobooks and takes changes of them.
pub(crate) const AUDIOBOOKS_SINCE: &str = "2.59.0";
/// The most the column of the facts' names takes.
const NAMES_W: f32 = 150.0;

impl Player {
    /// Properties… of a song of the computer whose library is in use.
    pub(crate) fn open_connected_song(&mut self, path: &str) {
        self.connlib.song = Some(path.to_string());
    }

    /// The facts Properties shows: (label, value), the labels English.
    pub(crate) fn connected_song_facts(&self, path: &str) -> Vec<(&'static str, String)> {
        let Some(t) = self.lib.track(path) else { return vec![] };
        let in_album = self.lib.album_of(path).map_or(0, |a| a.tracks.len());
        let artists = if t.artist.is_empty() { vec![] } else { realhires::musiclib::split_artists(&t.artist, &self.lib.known) };
        // (its address here is not worth reading, and its verdict stays on that computer)
        let mut rows = crate::pages::song_details(t, in_album, "", None, &artists);
        rows.retain(|(k, _)| *k != "File" && *k != "Quality check");
        if t.size > 0 {
            rows.push((n_!("Size"), realhires::fix::fmt_bytes(t.size as f64)));
        }
        let added = realhires::musiclib::added_of(t);
        if added > 0 {
            rows.push((n_!("Date added"), crate::proptabs::day_text(added as f64 / 1e9)));
        }
        let (plays, last) = self.history.as_ref().map(|h| h.song_plays(path)).unwrap_or((0, None));
        rows.push((n_!("Play count"), thousands(plays)));
        rows.push((n_!("Last played"), crate::proptabs::played_text(last)));
        rows.extend(crate::moodpages::detail_rows(self.moods.map.get(path)));
        rows
    }

    /// Whether the audiobooks cannot be changed here, because the computer whose library is in
    /// use has an older version; says so.
    pub(crate) fn audiobooks_elsewhere(&mut self) -> bool {
        let Some(c) = self.connlib.connected.as_ref().filter(|c| !c.tells_audiobooks) else { return false };
        let text = tr!("The audiobooks of {name} can be changed here once it has version {version} or newer.", name = netshare::short_name(&c.name), version = AUDIOBOOKS_SINCE);
        self.show_note(text.to_string(), String::new());
        true
    }

    /// What is pinned to Home, and was taken off it, of the library in use, kept with the pairing
    /// of its computer.
    pub(crate) fn keep_connected_home(&mut self) {
        let Some(c) = &self.connlib.connected else { return };
        let home = Home::of(&self.state).by_code();
        if let Some(l) = self.state.remote_links.iter_mut().find(|l| l.location == c.location) {
            l.home = home;
        }
    }

    /// The songs of the library in use have new addresses, or others are there: Home's pins
    /// follow them.
    pub(crate) fn connected_home_follows(&mut self) {
        Home::of(&self.state).by_address(&self.lib.tracks).put_into(&mut self.state);
    }

    fn connected_song_page(&mut self, ui: &mut Ui, pal: &Palette, path: &str) {
        let Some(t) = self.lib.track(path).cloned() else { return };
        let album = self.lib.album_of(path).map(|a| (a.key.clone(), a.tracks.iter().map(|t| t.path.clone()).collect::<Vec<_>>()));
        let picture = album.and_then(|(key, paths)| self.covers.get(&key, &paths));
        self.sheet_head(ui, pal, picture, false, &t.display_title(), i18n::tr_name(&t.display_artist()), i18n::tr_name(&t.album));
        ui.add_space(6.0);
        let phone = crate::phone::is_phone(ui.ctx());
        let font = look::text(if phone { 15.0 } else { 13.0 });
        let rows = self.connected_song_facts(path);
        let names = rows.iter().map(|(k, _)| crate::pages::text_width(ui, i18n::tr(k), &font)).fold(0.0, f32::max).min(NAMES_W) + 14.0;
        let values = (ui.available_width() - names).max(80.0);
        for (k, v) in rows {
            // (each half wraps for itself)
            let (top, left) = (ui.cursor().top(), ui.cursor().left());
            let half = |ui: &mut Ui, x: f32, w: f32, text: &str, color| {
                let r = Rect::from_min_size(pos2(left + x, top), vec2(w, f32::INFINITY));
                let label = egui::Label::new(RichText::new(text).font(font.clone()).color(color)).wrap();
                ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| ui.add(label)).inner.rect.bottom()
            };
            let name = half(ui, 0.0, names - 14.0, i18n::tr(k), pal.secondary);
            let value = half(ui, names, values, &v, pal.text);
            ui.advance_cursor_after_rect(Rect::from_min_max(pos2(left, top), pos2(left, name.max(value))));
            ui.add_space(if phone { 6.0 } else { 3.0 });
        }
        self.menu_elsewhere(ui);
        ui.add_space(8.0);
    }
}

/// Properties of a song of the computer whose library is in use; whether it is open.
pub fn connected_song_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let known = |p: &Player, path: &String| p.connlib.is_connected() && p.lib.track(path).is_some();
    let Some(path) = p.connlib.song.take().filter(|path| known(p, path)) else { return false };
    let title = tr!("Properties");
    let mut open = true;
    egui::Window::new(title)
        .id(egui::Id::new("connected-song"))
        .collapsible(false)
        .resizable(false)
        .default_width(440.0)
        .max_width(440.0)
        .max_height((ctx.content_rect().height() - 120.0).max(200.0))
        .vscroll(true)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .phone_page(ctx, &mut open, title)
        .show(ctx, |ui| p.connected_song_page(ui, pal, &path));
    if !crate::phone::is_phone(ctx) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        open = false;
    }
    if open && p.connlib.song.is_none() {
        p.connlib.song = Some(path);
    }
    open
}
