//! 2.6 (1e): the parts of the Properties window that the player draws (`editinfo.rs`
//! draws its frame, the tabs and Song info's fields): the song's own equalizer under the
//! fields, and the Cover, File and Lyrics tabs (`docs/player-spec.md` → "1e. Properties
//! with tabs").
//!
//! * Song info: **Equalizer**, the player's equalizer (the default), Off, or any preset,
//!   built-in or the user's own, for this song (`PlayerState::song_eq`, kept in player.json
//!   by path); chosen songs or an album set it for all of them.  It takes effect at once: the
//!   audio engine gets every song's choice (`Player::sync_song_eq()`), and the song playing
//!   restarts where it is when its choice changes.
//! * Cover: the Cover window's content (`CoverWin::tab()`: the picture, its size and format,
//!   Change cover…, Search Cover Online, Save image as…, Convert…, Remove cover), for the song
//!   (and its album) or for every chosen song.
//! * File: the path (a link that shows the file in its folder) and Show in folder, the
//!   format, bit rate, sample rate, bit depth, channels and size, the date added, last played
//!   and play count, the ReplayGain tags, the mood, Proprietor, Distributor and Copyright
//!   (`tagformat::rights()`, read with ffprobe in a thread), and the Quality check's
//!   verdict, reason and After fix outlook with Check Quality.  Several songs: a list.
//! * Lyrics: the lyrics as Now Playing shows them, where they come from and whether they are
//!   synced (read in a thread, again whenever lyrics are saved), with Get lyrics…, Paste
//!   Lyrics…, Edit Lyrics… and Mark as Instrumental.  Several songs: a list, and Get lyrics…
//!   for all of them.
//!
//! What the tabs read is kept in `PropView`, made again for other songs (Previous, Next).

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};

use egui::{RichText, Ui};
use realhires::i18n::{self, tr_text};
use realhires::lyrics::Status;
use realhires::replaygain::TagGain;
use realhires::stats::thousands;
use realhires::verdict::FileResult;
use realhires::{eq, n_, tr};

use crate::coverwin::CoverWin;
use crate::editinfo::PropTab;
use crate::look::Palette;
use crate::player::Player;

/// The most songs the File and Lyrics tabs list for several songs.
pub const LIST_MAX: usize = 200;
/// The menu text of a song without an equalizer of its own (translated where shown).
pub const PLAYERS_EQ: &str = n_!("The player's equalizer");
/// The menu text when chosen songs have different equalizers.
pub const SEVERAL_EQ: &str = n_!("Several choices");

/// What the File tab reads from the song's tags (ffprobe, in a thread).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagFacts {
    /// Proprietor, Distributor and Copyright (`tagformat::rights()`)
    pub rights: (String, String, String),
    pub gain: TagGain,
}

/// A song's lyrics as the Lyrics tab shows them: (path, `lyrics::read_lyrics_file()`).
pub type LyricsRow = (String, Option<(Status, String, String)>);

/// What the tabs of the open Properties window read, for its songs.
pub struct PropView {
    pub paths: Vec<String>,
    /// the Cover tab (made when it is first shown)
    pub cover: Option<CoverWin>,
    pub tags: Option<TagFacts>,
    tags_rx: Option<Receiver<TagFacts>>,
    /// the saved Quality check of each song shown (None: not checked)
    quality: HashMap<String, Option<FileResult>>,
    /// (play count, last played) of the one song
    plays: Option<(i64, Option<f64>)>,
    /// the lyrics read for the songs, with the `lyrics_gen` they were read at
    pub lyrics: Option<(u64, Vec<LyricsRow>)>,
    lyrics_rx: Option<(u64, Receiver<Vec<LyricsRow>>)>,
    /// where the tabs' buttons were drawn last, by their English text (for the tests)
    pub buttons: Vec<(&'static str, egui::Rect)>,
}

impl PropView {
    pub fn new(paths: &[String]) -> PropView {
        PropView {
            paths: paths.to_vec(),
            cover: None,
            tags: None,
            tags_rx: None,
            quality: HashMap::new(),
            plays: None,
            lyrics: None,
            lyrics_rx: None,
            buttons: vec![],
        }
    }

    /// Whether the Cover tab is changing covers (Properties then stays until it is done).
    pub fn busy(&self) -> bool {
        self.cover.as_ref().is_some_and(|c| c.busy)
    }

    /// Whether the Cover tab's cover search (MusicBrainz…) is open: Esc and Enter are its.
    pub fn searching(&self) -> bool {
        self.cover.as_ref().is_some_and(|c| c.search.is_some())
    }
}

/// A tab's button in the player's look, remembered for the tests by its English text.
fn button(ui: &mut Ui, hits: &mut Vec<(&'static str, egui::Rect)>, english: &'static str, enabled: bool) -> bool {
    let r = crate::style::flat_button(ui, i18n::tr(english), enabled);
    hits.push((english, r.rect));
    r.clicked()
}

/// A date of the File tab ("24 Nov 2026"), from Unix seconds.
fn day_text(secs: f64) -> String {
    let p = realhires::stats::local_parts(secs);
    tr_text(&realhires::stats::day_label(&format!("{:04}-{:02}-{:02}", p.year, p.month, p.day)))
}

/// "−6.20 dB, peak 0.988" (or "—").
fn gain_text(gain: Option<f64>, peak: Option<f64>) -> String {
    match (gain, peak) {
        (None, None) => "—".into(),
        (g, p) => {
            let mut parts = vec![];
            if let Some(g) = g {
                parts.push(format!("{} dB", format!("{g:+.2}").replace('-', "−")));
            }
            if let Some(p) = p {
                parts.push(tr!("peak {value}", value = format!("{p:.3}")));
            }
            parts.join(", ")
        }
    }
}

/// The song's own equalizer choices of the Song info menu: (key, text): the player's, Off,
/// the built-in presets and the user's own (`PlayerState::song_eq`'s keys; "" the player's).
pub fn song_eq_choices(state: &realhires::playerstate::PlayerState) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), i18n::tr(PLAYERS_EQ).to_string()), ("off".to_string(), tr!("Off").to_string())];
    out.extend(eq::PRESETS.iter().map(|(n, _)| (format!("builtin:{n}"), i18n::tr(n).to_string())));
    out.extend(state.eq_presets.iter().map(|p| (format!("mine:{}", p.name), p.name.clone())));
    out
}

impl Player {
    /// Draw a tab of the Properties window for `paths` (`album`: Album Properties…).
    pub fn prop_tab(&mut self, ui: &mut Ui, pal: &Palette, tab: PropTab, paths: &[String], heading: &str, subheading: &str, album: bool) {
        if self.prop_view.as_ref().is_none_or(|v| v.paths != paths) {
            self.prop_view = Some(PropView::new(paths));
        }
        if let Some(v) = self.prop_view.as_mut() {
            v.buttons.clear();
        }
        match tab {
            PropTab::Info => self.prop_eq_row(ui, pal, paths),
            PropTab::Cover => self.prop_cover(ui, pal, paths, heading, subheading, album),
            PropTab::File => self.prop_file(ui, pal, paths),
            PropTab::Lyrics => self.prop_lyrics(ui, pal, paths),
        }
    }

    /// The Properties window closed: its view goes, unless the Cover tab still changes
    /// covers (it is then polled until it is done, `poll_prop_view()`).
    pub fn prop_closed(&mut self) {
        if !self.prop_view.as_ref().is_some_and(PropView::busy) {
            self.prop_view = None;
        }
    }

    /// While Properties is closed: a cover change it started is finished (the library reads
    /// the songs, the covers are made again), then its view goes.
    pub fn poll_prop_view(&mut self) {
        let Some(v) = self.prop_view.as_mut() else { return };
        let Some(c) = v.cover.as_mut() else {
            self.prop_view = None;
            return;
        };
        let changed = c.poll_changed();
        let busy = c.busy;
        if changed {
            self.update_library();
        }
        if !busy {
            self.prop_view = None;
        }
    }

    /// 2.6 (1e): the songs' own equalizers to the audio engine, whenever they (or the
    /// user's presets) changed since it got them.
    pub fn sync_song_eq(&mut self) {
        let sent = &self.song_eq_sent;
        let silenced = self.state.songs_own_silenced();
        if sent.0 != self.state.song_eq || sent.1 != self.state.eq_presets || sent.2 != silenced {
            self.song_eq_sent = (self.state.song_eq.clone(), self.state.eq_presets.clone(), silenced);
            self.engine.set_song_eq(self.state.song_eq_states());
        }
    }

    /// The song playing's own equalizer ("off", "builtin:…", "mine:…"), or "" (none playing,
    /// or the player's equalizer).
    pub fn playing_song_eq(&self) -> String {
        self.now.as_ref().map(|n| self.state.song_eq_heard(&n.path).to_string()).unwrap_or_default()
    }

    /// Song info's Equalizer row: the songs' own choice, applied at once.
    fn prop_eq_row(&mut self, ui: &mut Ui, pal: &Palette, paths: &[String]) {
        let choices = song_eq_choices(&self.state);
        let first = self.state.song_eq_of(&paths[0]).to_string();
        let same = paths.iter().all(|p| self.state.song_eq_of(p) == first);
        let shown = if !same {
            i18n::tr(SEVERAL_EQ).to_string()
        } else {
            choices.iter().find(|(k, _)| *k == first).map(|(_, t)| t.clone()).unwrap_or_else(|| i18n::tr(PLAYERS_EQ).to_string())
        };
        let mut chosen = None;
        let mine = self.state.eq_presets.len();
        ui.horizontal(|ui| {
            ui.label(tr!("Equalizer"));
            egui::ComboBox::from_id_salt("properties-song-eq").selected_text(shown).width(230.0).height(380.0).show_ui(ui, |ui| {
                let builtin = 2;
                for (i, (key, text)) in choices.iter().enumerate() {
                    if i == builtin {
                        ui.separator();
                        ui.label(RichText::new(tr!("Built-in")).small().color(pal.secondary));
                    }
                    if mine > 0 && i == builtin + eq::PRESETS.len() {
                        ui.separator();
                        ui.label(RichText::new(tr!("My presets")).small().color(pal.secondary));
                    }
                    if ui.selectable_label(same && *key == first, text).clicked() {
                        chosen = Some(key.clone());
                    }
                }
            });
        });
        let note = if same && first.is_empty() {
            tr!("The songs play with what the Equalizer window has on. Choose Off or a preset to give them their own.")
        } else if paths.len() == 1 {
            tr!("This song plays with its own choice instead of the Equalizer window's, from its first sample.")
        } else {
            tr!("These songs play with their own choice instead of the Equalizer window's, from their first sample.")
        };
        ui.label(RichText::new(note).small().color(pal.secondary));
        if self.state.songs_own_silenced() {
            // 2.14 (item 7, "Device EQ should win"; Settings → Playback says which wins)
            ui.label(
                RichText::new(tr!("The output device has a paired preset now, which plays these songs too (Settings → Playback → When a song has its own equalizer)."))
                    .small()
                    .color(pal.accent),
            );
        }
        if let Some(c) = chosen {
            if self.state.set_song_eq(paths, &c) {
                self.save_state();
                self.sync_song_eq();
            }
        }
    }

    /// The Cover tab: the Cover window's content for the song (and its album), or for the
    /// chosen songs.
    fn prop_cover(&mut self, ui: &mut Ui, pal: &Palette, paths: &[String], heading: &str, subheading: &str, album: bool) {
        if self.prop_view.as_ref().is_some_and(|v| v.cover.is_none()) {
            let track = self.lib.track(&paths[0]).cloned();
            let cover = if paths.len() == 1 || album {
                let a = self.lib.album_of(&paths[0]).cloned();
                CoverWin::new(&self.ctx, &paths[0], a.as_ref(), track.as_ref(), &self.scanner.cfg)
            } else {
                CoverWin::for_songs(&self.ctx, paths, heading, subheading, track.as_ref(), &self.scanner.cfg)
            };
            if let Some(v) = self.prop_view.as_mut() {
                v.cover = Some(cover);
            }
        }
        let Some(mut cover) = self.prop_view.as_mut().and_then(|v| v.cover.take()) else { return };
        let changed = cover.tab(ui, pal) == crate::coverwin::Outcome::Changed;
        if let Some(v) = self.prop_view.as_mut() {
            v.cover = Some(cover);
        }
        if changed {
            // as the Cover window: the library reads the songs, and their albums' covers are made again
            self.update_library();
        }
    }

    /// The saved Quality check of a song (this session's, else the saved results), kept.
    fn prop_quality(&mut self, path: &str) -> Option<FileResult> {
        if let Some(q) = self.prop_view.as_ref().and_then(|v| v.quality.get(path)) {
            return q.clone();
        }
        let skey = realhires::store::settings_key(&self.scanner.cfg);
        let r = self.scanner.results.get(path).cloned().or_else(|| self.scanner.store.as_ref().and_then(|s| s.lookup(path, &skey, None)));
        if let Some(v) = self.prop_view.as_mut() {
            v.quality.insert(path.to_string(), r.clone());
        }
        r
    }

    /// The File tab.
    fn prop_file(&mut self, ui: &mut Ui, pal: &Palette, paths: &[String]) {
        if paths.len() > 1 {
            self.prop_file_list(ui, pal, paths);
            return;
        }
        let path = paths[0].clone();
        // the tags (rights, ReplayGain) are read once, in a thread; the play count once
        if let Some(v) = self.prop_view.as_mut() {
            if v.tags.is_none() && v.tags_rx.is_none() {
                let (tx, rx) = mpsc::channel();
                let (p, ctx) = (path.clone(), self.ctx.clone());
                let _ = std::thread::Builder::new().name("properties-tags".into()).spawn(move || {
                    let raw = realhires::tagformat::raw_tags(&p).unwrap_or_default();
                    let facts = TagFacts {
                        rights: realhires::tagformat::rights(&raw),
                        gain: realhires::replaygain::from_tags(&raw, &[]),
                    };
                    let _ = tx.send(facts);
                    ctx.request_repaint();
                });
                v.tags_rx = Some(rx);
            }
            if let Some(f) = v.tags_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
                v.tags = Some(f);
                v.tags_rx = None;
            }
        }
        if self.prop_view.as_ref().is_some_and(|v| v.plays.is_none()) {
            let plays = self.history.as_ref().map(|h| h.song_plays(&path)).unwrap_or((0, None));
            if let Some(v) = self.prop_view.as_mut() {
                v.plays = Some(plays);
            }
        }
        let (tags, plays) = match self.prop_view.as_ref() {
            Some(v) => (v.tags.clone(), v.plays.unwrap_or((0, None))),
            None => (None, (0, None)),
        };
        let track = self.lib.track(&path).cloned();
        let mut hits = vec![];
        // the path: a link that shows the file in its folder, and Show in folder
        ui.label(RichText::new(tr!("File")).color(pal.secondary));
        if crate::phone::is_phone(ui.ctx()) {
            // a phone has no file manager to show it in (APK 1.2): the path only
            ui.add(egui::Label::new(RichText::new(&path).color(pal.text)).wrap());
        } else {
            let link = ui.add(egui::Label::new(RichText::new(&path).color(pal.accent).underline()).wrap().sense(egui::Sense::click()));
            if link.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if link.clicked() {
                crate::style::reveal_in_file_manager(&path);
            }
            if button(ui, &mut hits, n_!("Show in folder"), true) {
                crate::style::reveal_in_file_manager(&path);
            }
        }
        ui.add_space(10.0);
        if let Some(t) = &track {
            let format = if t.codec.is_empty() {
                "—".to_string()
            } else if t.is_lossy {
                tr!("{codec} (lossy)", codec = t.codec.to_uppercase())
            } else {
                tr!("{codec} (lossless)", codec = t.codec.to_uppercase())
            };
            let bits = if t.is_lossy || t.bits == 0 {
                "—".to_string()
            } else if t.is_float {
                tr!("{n}-bit float", n = t.bits)
            } else {
                tr!("{n}-bit", n = t.bits)
            };
            let rate = if t.bit_rate > 0 { format!("{} kbps", thousands((t.bit_rate as f64 / 1000.0).round() as i64)) } else { "—".into() };
            let channels = match t.channels {
                0 => "—".to_string(),
                1 => tr!("Mono").to_string(),
                2 => tr!("Stereo").to_string(),
                n => tr!("{n} channels", n = n),
            };
            let added = realhires::musiclib::added_of(t);
            let rows: [(&str, String, &str, String); 4] = [
                (n_!("Format"), format, n_!("Bit rate"), rate),
                (n_!("Sample rate"), if t.sample_rate > 0 { crate::eqwin::khz(t.sample_rate) } else { "—".into() }, n_!("Bit depth"), bits),
                (n_!("Channels"), channels, n_!("Size"), if t.size > 0 { realhires::fix::fmt_bytes(t.size as f64) } else { "—".into() }),
                (
                    n_!("Date added"),
                    if added > 0 { day_text(added as f64 / 1e9) } else { "—".into() },
                    n_!("Play count"),
                    thousands(plays.0),
                ),
            ];
            egui::Grid::new("properties-file-facts").num_columns(4).spacing([14.0, 6.0]).show(ui, |ui| {
                for (a, av, b, bv) in rows {
                    ui.label(RichText::new(i18n::tr(a)).color(pal.secondary));
                    ui.label(RichText::new(av).color(pal.text));
                    ui.label(RichText::new(i18n::tr(b)).color(pal.secondary));
                    ui.label(RichText::new(bv).color(pal.text));
                    ui.end_row();
                }
                ui.label(RichText::new(tr!("Last played")).color(pal.secondary));
                let last = match plays.1 {
                    Some(at) => {
                        let p = realhires::stats::local_parts(at);
                        tr!("{day}, {time}", day = day_text(at), time = format!("{:02}:{:02}", p.hour, p.minute))
                    }
                    None => tr!("Never").to_string(),
                };
                ui.label(RichText::new(last).color(pal.text));
                ui.end_row();
            });
        }
        ui.add_space(10.0);
        // the tags' ReplayGain, the mood, and Proprietor, Distributor and Copyright (empty rows stay empty)
        let mut rows: Vec<(&str, String)> = vec![];
        let gain = tags.as_ref().map(|t| t.gain).unwrap_or_default();
        rows.push((n_!("ReplayGain (track)"), if tags.is_some() { gain_text(gain.track_gain, gain.track_peak) } else { "…".into() }));
        rows.push((n_!("ReplayGain (album)"), if tags.is_some() { gain_text(gain.album_gain, gain.album_peak) } else { "…".into() }));
        rows.extend(crate::moodpages::detail_rows(self.moods.map.get(&path)));
        let (owner, distributor, copyright) = tags.map(|t| t.rights).unwrap_or_default();
        rows.push((n_!("Proprietor"), owner));
        rows.push((n_!("Distributor"), distributor));
        rows.push((n_!("Copyright"), copyright));
        egui::Grid::new("properties-file-tags").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(i18n::tr(k)).color(pal.secondary));
                ui.add(egui::Label::new(RichText::new(v).color(pal.text)).wrap());
                ui.end_row();
            }
        });
        // the song's quality: the Quality check's verdict and reason, and what Fix would make of it
        ui.add_space(12.0);
        ui.label(RichText::new(tr!("Quality check")).strong().color(pal.text));
        let result = self.prop_quality(&path);
        match &result {
            Some(r) => {
                let (label, color, _) = crate::style::verdict_style(r.verdict);
                ui.horizontal(|ui| {
                    crate::style::badge(ui, i18n::tr(label), color);
                    ui.add(egui::Label::new(RichText::new(tr_text(&r.summary)).color(pal.text)).wrap());
                });
                let after = realhires::fix::fix_outlook(r, &self.scanner.cfg);
                if !after.is_empty() {
                    ui.label(RichText::new(tr!("After fix: {outlook}", outlook = tr_text(&after))).color(pal.secondary));
                }
            }
            None => {
                ui.label(RichText::new(tr!("Not checked yet")).color(pal.secondary));
            }
        }
        let check = if result.is_some() { n_!("Check Again") } else { n_!("Check Quality") };
        if button(ui, &mut hits, check, true) {
            self.check_quality(&[path.clone()]);
        }
        if let Some(v) = self.prop_view.as_mut() {
            v.buttons.extend(hits);
        }
    }

    /// The File tab of several songs: each song's name, format and quality (the first
    /// LIST_MAX), and their total size.
    fn prop_file_list(&mut self, ui: &mut Ui, pal: &Palette, paths: &[String]) {
        let total: i64 = paths.iter().filter_map(|p| self.lib.track(p)).map(|t| t.size.max(0)).sum();
        ui.label(
            RichText::new(tr!(
                "{n} songs, {size} in all",
                n = thousands(paths.len() as i64),
                size = realhires::fix::fmt_bytes(total as f64)
            ))
            .color(pal.text),
        );
        ui.add_space(6.0);
        let shown: Vec<String> = paths.iter().take(LIST_MAX).cloned().collect();
        let mut rows = vec![];
        for p in &shown {
            let (name, format) = match self.lib.track(p) {
                Some(t) => (t.display_title(), crate::pages::format_line(t)),
                None => (realhires::paths::file_name(p), "—".into()),
            };
            let quality = self.prop_quality(p).map(|r| i18n::tr(crate::style::verdict_style(r.verdict).0).to_string()).unwrap_or_else(|| tr!("Not checked yet").into());
            rows.push((name, format, quality));
        }
        egui::Grid::new("properties-file-list").num_columns(3).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
            for h in [tr!("Title"), tr!("Format"), tr!("Quality")] {
                ui.label(RichText::new(h).small().color(pal.secondary));
            }
            ui.end_row();
            for (name, format, quality) in rows {
                ui.label(RichText::new(name).color(pal.text));
                ui.label(RichText::new(format).color(pal.secondary));
                ui.label(RichText::new(quality).color(pal.text));
                ui.end_row();
            }
        });
        if paths.len() > LIST_MAX {
            ui.label(RichText::new(tr!("and {n} more", n = thousands((paths.len() - LIST_MAX) as i64))).color(pal.secondary));
        }
        ui.add_space(8.0);
        let mut hits = vec![];
        if button(ui, &mut hits, n_!("Check Quality"), true) {
            self.check_quality(paths);
        }
        if let Some(v) = self.prop_view.as_mut() {
            v.buttons.extend(hits);
        }
    }

    /// Check Quality (the File tab, a song's menu): the Quality check page scans these songs.
    pub fn check_quality(&mut self, paths: &[String]) {
        self.scanner.clear();
        for p in paths {
            self.scanner.add_source(p);
        }
        self.scanner.start_scan(None, false);
        self.go(crate::player::Page::Quality);
        if let Some(v) = self.prop_view.as_mut() {
            v.quality.clear();
        }
    }

    /// The songs' lyrics, read in a thread when the tab is first shown and again whenever
    /// lyrics were saved (`lyrics_gen`).
    fn prop_lyrics_rows(&mut self, paths: &[String]) -> Option<Vec<LyricsRow>> {
        let gen = self.scanner.lyrics_gen;
        let ctx = self.ctx.clone();
        let v = self.prop_view.as_mut()?;
        if let Some((g, rx)) = &v.lyrics_rx {
            if let Ok(rows) = rx.try_recv() {
                v.lyrics = Some((*g, rows));
                v.lyrics_rx = None;
            }
        }
        let fresh = v.lyrics.as_ref().is_some_and(|(g, _)| *g == gen);
        let asked = v.lyrics_rx.as_ref().is_some_and(|(g, _)| *g == gen);
        if !fresh && !asked {
            let (tx, rx) = mpsc::channel();
            let list: Vec<String> = paths.iter().take(LIST_MAX).cloned().collect();
            let _ = std::thread::Builder::new().name("properties-lyrics".into()).spawn(move || {
                let rows = list.into_iter().map(|p| {
                    let l = realhires::lyrics::read_lyrics_file(&p);
                    (p, l)
                });
                let _ = tx.send(rows.collect());
                ctx.request_repaint();
            });
            v.lyrics_rx = Some((gen, rx));
        }
        v.lyrics.as_ref().map(|(_, rows)| rows.clone())
    }

    /// The Lyrics tab.
    fn prop_lyrics(&mut self, ui: &mut Ui, pal: &Palette, paths: &[String]) {
        let rows = self.prop_lyrics_rows(paths);
        let mut hits = vec![];
        let Some(rows) = rows else {
            ui.label(RichText::new(tr!("Reading the lyrics…")).color(pal.secondary));
            return;
        };
        let label = |path: &str, l: &Option<(Status, String, String)>| -> (String, String) {
            match l {
                Some((kind, text, file)) => {
                    // synced lyrics without a timed line are shown (and named) as plain ones
                    let kind = if *kind == Status::Synced && realhires::embed::lrc_entries(text).is_empty() { Status::Plain } else { *kind };
                    let (a, b) = realhires::lyrics::shown_label(kind, path, file);
                    (i18n::tr(a).to_string(), tr_text(&b))
                }
                None => (tr!("No lyrics").to_string(), String::new()),
            }
        };
        if paths.len() > 1 {
            let with = rows.iter().filter(|(_, l)| l.is_some()).count();
            ui.label(
                RichText::new(tr!("{n} of these songs have lyrics.", n = thousands(with as i64))).color(pal.text),
            );
            ui.add_space(6.0);
            egui::Grid::new("properties-lyrics-list").num_columns(2).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
                for (p, l) in &rows {
                    let name = self.lib.track(p).map(|t| t.display_title()).unwrap_or_else(|| realhires::paths::file_name(p));
                    ui.label(RichText::new(name).color(pal.text));
                    let (a, b) = label(p, l);
                    let text = if b.is_empty() { a } else { format!("{a} · {b}") };
                    ui.label(RichText::new(text).color(pal.secondary));
                    ui.end_row();
                }
            });
            if paths.len() > LIST_MAX {
                ui.label(RichText::new(tr!("and {n} more", n = thousands((paths.len() - LIST_MAX) as i64))).color(pal.secondary));
            }
            ui.add_space(8.0);
            if button(ui, &mut hits, n_!("Get lyrics…"), true) {
                self.get_lyrics(paths.to_vec());
            }
            if let Some(v) = self.prop_view.as_mut() {
                v.buttons.extend(hits);
            }
            return;
        }
        let path = paths[0].clone();
        let lyrics = rows.into_iter().next().and_then(|(_, l)| l);
        let (a, b) = label(&path, &lyrics);
        ui.horizontal(|ui| {
            ui.label(RichText::new(a).strong().color(pal.text));
            if !b.is_empty() {
                ui.label(RichText::new(b).color(pal.secondary));
            }
        });
        // a lookup of the download running or queued for it (1s), or LRCLIB had none
        match self.lyrics_lookup(&path) {
            crate::player::LyricsLookup::Looking => {
                ui.label(RichText::new(tr!("Looking for lyrics…")).color(pal.secondary));
            }
            crate::player::LyricsLookup::NotFound if lyrics.is_none() => {
                ui.label(RichText::new(tr!("No lyrics found")).color(pal.secondary));
            }
            _ => {}
        }
        ui.add_space(6.0);
        let instrumental = matches!(&lyrics, Some((Status::Instrumental, _, _)));
        egui::Frame::new().fill(pal.lcd).corner_radius(8).inner_margin(10).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt("properties-lyrics-text").max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
                match &lyrics {
                    None => {
                        ui.label(RichText::new(tr!("This song has no lyrics yet.")).color(pal.secondary));
                    }
                    Some((Status::Instrumental, _, _)) => {
                        ui.label(RichText::new(tr!("Marked as instrumental: the song has no words.")).color(pal.secondary));
                    }
                    Some((_, text, _)) => {
                        let lines = realhires::embed::lrc_entries(text);
                        if lines.is_empty() {
                            ui.add(egui::Label::new(RichText::new(realhires::lyrics::strip_timestamps(text)).color(pal.text)).wrap());
                        } else {
                            egui::Grid::new("properties-lyrics-lines").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                                for (ms, words) in &lines {
                                    ui.label(RichText::new(crate::editlyrics::fmt_time(*ms)).small().color(pal.secondary));
                                    ui.add(egui::Label::new(RichText::new(words).color(pal.text)).wrap());
                                    ui.end_row();
                                }
                            });
                        }
                    }
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if button(ui, &mut hits, n_!("Get lyrics…"), true) {
                self.get_lyrics(vec![path.clone()]);
            }
            // 2.12: pick which of LRCLIB's lyrics the song uses
            if button(ui, &mut hits, n_!("Choose Lyrics…"), true) {
                self.choose_lyrics(&path);
            }
            if button(ui, &mut hits, n_!("Paste Lyrics…"), true) {
                self.paste_lyrics(&path);
            }
            if button(ui, &mut hits, n_!("Edit Lyrics…"), true) {
                self.edit_lyrics(&path);
            }
            if button(ui, &mut hits, n_!("Mark as Instrumental"), !instrumental) {
                self.mark_instrumental(&path);
            }
        });
        if let Some(v) = self.prop_view.as_mut() {
            v.buttons.extend(hits);
        }
    }
}
