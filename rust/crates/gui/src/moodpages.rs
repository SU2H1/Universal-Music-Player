//! Moods, tempo and playlists in the egui player (2.4, `docs/player-spec.md` "4. Moods,
//! tempo and playlists"), as the Tk player's `player_moods.py` does them: the moods of
//! `library.sqlite` read at start, the background analysis after every library update
//! (one song at a time, `moods::run_analysis()`, when `analyse_moods` is on) with its
//! progress in the sidebar's status (when nothing else is shown there), the Moods page
//! (a card per mood and per tempo with its number of songs), a card's page (its songs,
//! Play, Shuffle, Create Playlist), the BPM and Mood columns and Now Playing's Details
//! rows.  New results are shown at most every `REDRAW` while the job runs; the song
//! lists' cells find them through a thread-local copy (`shown_mood()`), since
//! `cell_text()` has no player.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, RichText, Sense, Ui};
use realhires::moods::{self, Mood, MoodStore};
use realhires::{i18n, n_, tr};

use crate::icons::{self, Icon};
use crate::library_pages::LibraryEntry;
use crate::look::{self, Palette};
use crate::player::{plural, ConfirmAction, NameAction, Page, Player};

/// The pages show new results at most this often while the job runs.
pub const REDRAW: Duration = Duration::from_secs(2);
const CARD_W: f32 = 190.0;
const CARD_H: f32 = 104.0;
const GAP: f32 = 14.0;
/// The parts of the Moods page: its heading and the cards' kind.
pub const SECTIONS: [(&str, &str); 3] = [(n_!("Moods"), "mood"), (n_!("Your Moods"), OWN), (n_!("Tempo"), "tempo")];
/// 2.44: the kind of the cards of the user's own moods (their pages are "mood" ones).
const OWN: &str = "own";

/// The colour of each card (white text stays readable on all of them; as the Tk app's).
pub fn card_color(label: &str) -> Color32 {
    look::parse_hex(match label {
        "Happy" => "#e8650a",
        "Sad" => "#1a6fd8",
        "Chill" => "#0f8f8c",
        "Intense" => "#e0245e",
        "Up-tempo" => "#8e44ad",
        "Mid-tempo" => "#5856d6",
        _ => "#3f51b5",
    })
}

/// The colours of the user's own moods (2.44), one after another (white text stays readable).
const OWN_COLORS: [&str; 6] = ["#00796b", "#ad1457", "#5d4037", "#2e7d32", "#6a1b9a", "#37567a"];

/// A mood's or tempo's name as shown: the app's own in the language in use, the user's own
/// moods (2.44) as the user typed them.
pub fn label_name<'a>(kind: &str, label: &'a str) -> &'a str {
    if kind == "mood" && !moods::MOODS.contains(&label) {
        label
    } else {
        i18n::tr(label)
    }
}

/// Who puts songs into a mood of the user's own (2.44, in New Mood and Edit Mood).
pub fn who_adds(ui: &mut Ui, pal: &Palette, auto: &mut bool) {
    ui.add_space(6.0);
    ui.radio_value(auto, true, tr!("The app adds songs that sound like the ones I put in"));
    ui.radio_value(auto, false, tr!("Only songs I add"));
    let note = if *auto {
        tr!("It starts once three songs are in the mood. A song whose moods you changed yourself is never added.")
    } else {
        tr!("Add songs with Add to Mood in their menu.")
    };
    ui.label(RichText::new(note).small().color(pal.secondary));
}

/// A card of the Moods page.
struct MoodCard {
    kind: &'static str,
    label: String,
    note: String,
    songs: usize,
    color: Color32,
}

/// The icon of a card: a smiling or a frowning face, or a metronome for the tempos.
pub fn card_icon(kind: &str, label: &str) -> Icon {
    match (kind, label) {
        ("tempo", _) => Icon::Tempo,
        (_, "Sad" | "Intense") => Icon::MoodSad,
        _ => Icon::Mood,
    }
}

thread_local! {
    static SHOWN: RefCell<Arc<HashMap<String, Mood>>> = RefCell::new(Arc::default());
    /// the computer whose library is in use, when it is too old to tell its songs' moods
    static OLDER: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The analysis of a song as the window shows it now (for the song lists' cells).
pub fn shown_mood<R>(path: &str, f: impl FnOnce(Option<&Mood>) -> R) -> R {
    SHOWN.with(|s| f(s.borrow().get(path)))
}

/// What stands where nothing is known of a song's mood: it is not analysed yet, or the computer
/// it belongs to has an older version (Android 1.12.1, the user's report of 2026-12-26: "Meta
/// data view via smartphone displays mood not analysed yet").
fn no_mood_yet() -> String {
    OLDER.with(|o| match o.borrow().as_deref() {
        Some(name) => tr!("{name} needs version {version} or newer", name = name, version = crate::connlib::MOODS_SINCE),
        None => tr!("Not analysed yet").to_string(),
    })
}

/// A song's moods as shown, in the language in use: "Sad, Chill" (2.6.1, 1bd: several).
pub fn mood_names(m: &Mood) -> String {
    let mut out = String::new();
    for x in m.moods() {
        let x = label_name("mood", x);
        out = if out.is_empty() { x.to_string() } else { tr!("{a}, {b}", a = out, b = x) };
    }
    out
}

/// The BPM and Mood columns of the song lists.
pub fn cell(path: &str, mood_col: bool) -> String {
    shown_mood(path, |m| {
        if mood_col {
            m.map(mood_names).unwrap_or_default()
        } else {
            moods::bpm_text(m)
        }
    })
}

/// What a click on the BPM heading sorts by (songs not analysed yet first).
pub fn bpm_sort(path: &str) -> String {
    format!("{:06}", shown_mood(path, moods::sort_bpm) + 1)
}

/// The tooltip of the BPM and Mood columns: everything the analysis found, as an estimate.
pub fn mood_tip(path: &str) -> String {
    shown_mood(path, |m| match m {
        None => no_mood_yet(),
        Some(m) if m.mood.is_empty() && m.by == moods::BY_ANALYSIS => tr!("No mood: the song is silent or too short.").to_string(),
        Some(m) if m.mood.is_empty() => no_mood_text(m.by),
        Some(m) => {
            let mut parts = vec![mood_names(m)];
            if !m.energy_label.is_empty() {
                parts.push(i18n::tr(&m.energy_label).to_string());
            }
            if m.bpm > 0 {
                parts.push(tr!("{bpm} BPM, {tempo}", bpm = m.bpm, tempo = i18n::tr(&m.tempo)));
            }
            if !m.key.is_empty() {
                parts.push(i18n::tr(&moods::key_name(&m.key, &m.mode)).to_string());
            }
            let what = parts.join(" · ");
            match m.by {
                moods::BY_YOU => tr!("Your choice: {what}", what = what),
                moods::BY_LEARNING => tr!("Learned from your choices: {what}", what = what),
                _ => tr!("Estimated from the audio: {what}", what = what),
            }
        }
    })
}

/// A song in no mood because of the user's choices (2.6, 1am).
fn no_mood_text(by: &str) -> String {
    if by == moods::BY_YOU {
        tr!("In no mood: you took it out of its mood.").to_string()
    } else {
        tr!("In no mood: songs like it were taken out of this mood.").to_string()
    }
}

/// Now Playing's Details rows for a song's mood, tempo and key (labels English, shown
/// with `i18n::tr()`, as `pages::song_details()` gives them).
pub fn detail_rows(m: Option<&Mood>) -> Vec<(&'static str, String)> {
    let dash = || "—".to_string();
    match m {
        None => vec![(n_!("Mood (estimated)"), no_mood_yet())],
        Some(m) if m.mood.is_empty() && m.by == moods::BY_ANALYSIS => {
            vec![(n_!("Mood (estimated)"), tr!("No mood: the song is silent or too short.").into())]
        }
        Some(m) => vec![
            (n_!("Mood (estimated)"), {
                // 2.6 (1am): whose mood it is
                let mood = if m.mood.is_empty() {
                    String::new()
                } else if m.energy_label.is_empty() {
                    mood_names(m)
                } else {
                    tr!("{a}, {b}", a = mood_names(m), b = i18n::tr(&m.energy_label))
                };
                match m.by {
                    _ if mood.is_empty() => no_mood_text(m.by),
                    moods::BY_YOU => tr!("{mood} (your choice)", mood = mood),
                    moods::BY_LEARNING => tr!("{mood} (learned from your choices)", mood = mood),
                    _ => mood,
                }
            }),
            (
                n_!("Tempo (estimated)"),
                if m.bpm > 0 { tr!("{bpm} BPM, {tempo}", bpm = m.bpm, tempo = i18n::tr(&m.tempo)) } else { dash() },
            ),
            (n_!("Key (estimated)"), if m.key.is_empty() { dash() } else { i18n::tr(&moods::key_name(&m.key, &m.mode)).to_string() }),
        ],
    }
}

pub enum MoodMsg {
    Progress(usize, usize, String, Option<Mood>),
    Done(Option<(usize, usize)>),
}

/// The player's moods: the results, the background job and what the pages drew last.
pub struct MoodState {
    /// 2.6 (1am): the moods as shown: the analysis with the user's choices and what they
    /// teach (`moods::with_choices()`; the same map as `analysed` while there is no choice)
    pub map: Arc<HashMap<String, Mood>>,
    /// what the analysis found (library.sqlite and the job)
    pub analysed: Arc<HashMap<String, Mood>>,
    rx: Option<Receiver<MoodMsg>>,
    pub(crate) stop: Arc<AtomicBool>,
    pub progress: Option<(usize, usize)>,
    /// (analysed, failed) of the last run
    pub last: Option<(usize, usize)>,
    again: bool,
    pending: bool,
    shown_at: Instant,
    /// changes with the results
    pub gen: u64,
    /// what Create Playlist made last
    pub message: String,
    /// where the Moods page drew each card, and the card page's Create Playlist (for the tests)
    pub card_rects: Vec<(String, Rect)>,
    pub create_rect: Option<Rect>,
    /// 2.44: New Mood…, and an own mood's Edit Mood… and Delete Mood…, as drawn last (tests)
    pub own_rects: Vec<(&'static str, Rect)>,
    counts: Option<((u64, u64), Vec<(&'static str, usize)>)>,
    own_counts: Option<((u64, u64), Vec<usize>)>,
    /// 2.9 (item 11): a card page's own sort: None (at first) puts the songs the user most
    /// likely wants to hear first (2.39; before, by their genres alone) (`recommend::taste_order()`); a column
    /// heading sorts by it until another card's page is shown (`sort_for`)
    pub sort: Option<(crate::player::SongCol, bool)>,
    pub sort_for: String,
    /// every song's rank (`recommend::taste_scores()`) for (library, likes, history, genre map, moods)
    pub(crate) scores: Option<((u64, u64, u64, u64, u64), Arc<HashMap<String, f64>>)>,
}

impl Default for MoodState {
    fn default() -> Self {
        MoodState {
            map: Arc::default(),
            analysed: Arc::default(),
            rx: None,
            stop: Arc::new(AtomicBool::new(false)),
            progress: None,
            last: None,
            again: false,
            pending: false,
            shown_at: Instant::now(),
            gen: 0,
            message: String::new(),
            card_rects: vec![],
            create_rect: None,
            own_rects: vec![],
            counts: None,
            own_counts: None,
            sort: None,
            sort_for: String::new(),
            scores: None,
        }
    }
}

impl Player {
    // ------------------------------------------------------------- the job ---

    /// The moods analysed before (library.sqlite), read when the player starts.
    pub fn load_moods(&mut self) {
        if let Ok(store) = MoodStore::open(None) {
            self.moods.analysed = Arc::new(store.all());
        }
        self.moods.map = self.shown_moods();
        self.keep_edited_moods();
        self.publish_moods();
    }

    /// The moods as shown, for the song lists' cells.
    fn publish_moods(&self) {
        SHOWN.with(|s| *s.borrow_mut() = self.moods.map.clone());
        let older = self.connlib.connected.as_ref().filter(|c| !c.tells_moods).map(|c| realhires::netshare::short_name(&c.name).to_string());
        OLDER.with(|o| *o.borrow_mut() = older);
    }

    /// 2.43: a song edited before (or on another computer) whose choices do not name every
    /// mood keeps the others as they are shown now, as `set_song_mood()` does.
    fn keep_edited_moods(&mut self) {
        if self.connlib.connected.is_some() {
            return; // 2.58: the computer whose library is in use does it
        }
        let edited: Vec<String> = self.state.song_moods.keys().filter(|p| self.moods.analysed.contains_key(*p)).cloned().collect();
        if self.state.keep_song_moods(&edited, &self.moods.map) {
            self.save_state();
        }
    }

    /// The moods as shown: the analysis with the user's choices (2.6, 1am).
    fn shown_moods(&self) -> Arc<HashMap<String, Mood>> {
        if let Some(shown) = self.connected_moods() {
            shown // 2.58
        } else if self.state.song_moods.is_empty() {
            self.moods.analysed.clone()
        } else {
            Arc::new(moods::with_choices(&self.moods.analysed, &self.state.song_moods, &self.state.own_moods))
        }
    }

    /// 2.6 (1am): put these songs into a mood ("Happy"; 2.6.1, 1bd: as well as the moods
    /// they are in), take them out of one ("not:Happy"), or leave them to the analysis again
    /// (""); every page and list follows at once, and the songs like them follow the choice
    /// (`moods::with_choices()`).  2.43: the songs' other moods stay as they are shown now,
    /// ticked or not, until they are left to the analysis again.
    pub fn set_song_mood(&mut self, paths: &[String], choice: &str) {
        if self.moods_elsewhere() {
            return;
        }
        let kept = !choice.is_empty() && self.state.keep_song_moods(paths, &self.moods.map);
        if self.state.set_song_mood(paths, choice) || kept {
            self.save_state();
            self.moods_changed();
        }
    }

    // ------------------------------------------- 2.44: moods of the user's own ---

    /// Every mood a song can be put into: the four, then the user's own.
    pub fn mood_choices(&self) -> Vec<String> {
        moods::MOODS.iter().map(|m| m.to_string()).chain(self.state.own_moods.iter().map(|o| o.name.clone())).collect()
    }

    /// New Mood…: asks for its name and who adds songs to it; `songs` go into it.
    pub fn ask_new_mood(&mut self, songs: &[String]) {
        if self.moods_elsewhere() {
            return;
        }
        self.ask_name(tr!("New Mood"), "", NameAction::NewMood { songs: songs.to_vec(), auto: true });
    }

    /// A name for an own mood that the four moods do not have in the language in use either.
    fn free_mood_name(&self, name: &str) -> Result<(), String> {
        let low = name.trim().to_lowercase();
        if moods::MOODS.iter().any(|m| i18n::tr(m).to_lowercase() == low) {
            return Err(tr!("There is already a mood called “{name}”.", name = name.trim()));
        }
        Ok(())
    }

    pub fn new_mood(&mut self, name: &str, auto: bool, songs: &[String]) -> Result<(), String> {
        self.free_mood_name(name)?;
        let name = self.state.save_own_mood(None, name, auto)?;
        self.save_state();
        if songs.is_empty() {
            self.moods_changed();
            self.go(Page::Mood("mood", name));
        } else {
            self.set_song_mood(songs, &name);
        }
        Ok(())
    }

    /// Edit Mood…: another name, or who adds songs to it; the songs, the tabs whose rules name
    /// the mood, shuffle's menu and the pages follow.
    pub fn edit_mood(&mut self, old: &str, name: &str, auto: bool) -> Result<(), String> {
        self.free_mood_name(name)?;
        let name = self.state.save_own_mood(Some(old), name, auto)?;
        self.save_state();
        if name != old {
            self.mood_renamed(old, &name);
        }
        self.moods_changed();
        Ok(())
    }

    /// The tabs whose rules name the mood, shuffle's menu and the pages follow its new name.
    pub(crate) fn mood_renamed(&mut self, old: &str, name: &str) {
        let named = |r: &realhires::smarttabs::Rule| r.field == "mood" && r.value.as_str() == Some(old);
        for tab in self.tabs.iter().filter(|t| t.rules.iter().any(named)).cloned().collect::<Vec<_>>() {
            let mut new = tab.clone();
            for r in new.rules.iter_mut().filter(|r| named(r)) {
                r.value = realhires::json::Value::Str(name.to_string());
            }
            if let Err(e) = self.save_tab(&new, Some(&tab)) {
                realhires::applog::warning("Moods", &format!("The tab {} still has the mood's old name: {e}", tab.name));
            }
        }
        if self.shuffle_mood_only() == Some(old) {
            self.set_shuffle_mood(Some(name));
        }
        let (from, to) = (Page::Mood("mood", old.to_string()), Page::Mood("mood", name.to_string()));
        for p in self.back.iter_mut().chain(self.forward.iter_mut()).chain([&mut self.page]) {
            if *p == from {
                *p = to.clone();
            }
        }
    }

    /// Delete Mood… was confirmed: its songs leave it and keep their other moods.
    pub fn delete_mood(&mut self, name: &str) {
        self.state.delete_own_mood(name);
        self.save_state();
        self.mood_deleted(name);
        self.moods_changed();
    }

    /// Shuffle's menu and the pages leave a deleted mood.
    pub(crate) fn mood_deleted(&mut self, name: &str) {
        if self.shuffle_mood_only() == Some(name) {
            self.set_shuffle_mood(None);
        }
        let gone = Page::Mood("mood", name.to_string());
        self.back.retain(|p| *p != gone);
        self.forward.retain(|p| *p != gone);
        if self.page == gone {
            self.page = Page::Moods;
        }
    }

    /// The number of songs of every own mood, worked out once per library and results.
    pub fn own_mood_counts(&mut self) -> Vec<usize> {
        let key = (self.lib.gen, self.moods.gen + (self.autolists.gen << 32));
        if let Some((k, v)) = &self.moods.own_counts {
            if *k == key {
                return v.clone();
            }
        }
        let music = self.music_tracks();
        let v = moods::own_counts(music.as_deref().map(Vec::as_slice).unwrap_or(&self.lib.tracks), &self.moods.map, &self.state.own_moods);
        self.moods.own_counts = Some((key, v.clone()));
        v
    }

    /// The several-songs and song menus' Add to Mood: the four moods and the user's own, each ticked when
    /// every one of the songs is in it (2.6.1, 1bd: a song can be in several; a ticked one
    /// takes them out of it) and, once they have a choice, Back to the Analysis; on a mood's
    /// page, Remove from this mood.
    pub fn mood_menu(&mut self, ui: &mut Ui, paths: &[String]) {
        let all_in = |p: &Self, m: &str| !paths.is_empty() && paths.iter().all(|x| p.moods.map.get(x).is_some_and(|s| s.in_mood(m)));
        let names = self.mood_choices();
        let ticked: Vec<bool> = names.iter().map(|m| all_in(self, m)).collect();
        let chosen = paths.iter().any(|p| !self.state.song_moods_of(p).is_empty());
        let here = match &self.page {
            crate::player::Page::Mood("mood", label) => Some(label.clone()),
            _ => None,
        };
        ui.menu_button(tr!("Add to Mood"), |ui| {
            for (m, on) in names.iter().zip(&ticked) {
                if ui.add(egui::Button::selectable(*on, label_name("mood", m))).clicked() {
                    if *on {
                        self.set_song_mood(paths, &format!("{}{m}", moods::NOT));
                        if here.as_ref() == Some(m) {
                            self.forget_chosen_songs(); // they leave the page
                        }
                    } else {
                        self.set_song_mood(paths, m);
                    }
                    ui.close();
                }
            }
            if ui.button(tr!("New Mood…")).clicked() {
                self.ask_new_mood(paths);
                ui.close();
            }
            ui.separator();
            if ui.add_enabled(chosen, egui::Button::new(tr!("Back to the Analysis"))).on_hover_text(tr!("Forget your choices: the analysis decides the moods again.")).clicked() {
                self.set_song_mood(paths, "");
                ui.close();
            }
        });
        if let Some(label) = here {
            if ui.button(tr!("Remove from this mood")).clicked() {
                self.set_song_mood(paths, &format!("{}{label}", moods::NOT));
                self.forget_chosen_songs();
                ui.close();
            }
        }
    }

    pub fn moods_busy(&self) -> bool {
        self.moods.rx.is_some()
    }

    /// Analyse the songs that need it in a thread (after each library update when
    /// `analyse_moods` is on, or by hand with `force`).  False when it did not start.
    pub fn analyse_moods(&mut self, force: bool) -> bool {
        if !force && !self.scanner.cfg.analyse_moods {
            return false;
        }
        if self.connlib.connected.is_some() {
            return false; // 2.58: that computer analyses its songs
        }
        if self.moods_busy() {
            self.moods.again = true;
            return false;
        }
        if self.lib.tracks.is_empty() || self.lib_progress.is_some() {
            return false;
        }
        let tracks = self.lib.tracks.clone();
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.moods.stop = stop.clone();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("moods".into()).spawn(move || {
            realhires::background_thread();
            let res = MoodStore::open(None).ok().map(|store| {
                let p = tx.clone();
                let c = ctx.clone();
                moods::run_analysis(
                    &tracks,
                    &store,
                    Some(&stop),
                    &mut |i, n, path, m| {
                        let _ = p.send(MoodMsg::Progress(i, n, path.to_string(), m.cloned()));
                        c.request_repaint();
                    },
                    moods::PAUSE,
                    &moods::analyse_file,
                )
            });
            let _ = tx.send(MoodMsg::Done(res));
            ctx.request_repaint();
        });
        if spawned.is_err() {
            return false;
        }
        self.moods.again = false;
        self.moods.rx = Some(rx);
        self.moods.progress = Some((0, 0));
        true
    }

    pub fn stop_moods(&mut self) {
        self.moods.stop.store(true, Ordering::Relaxed);
    }

    /// `analyse_moods` was turned on or off in Settings.
    pub fn moods_setting_changed(&mut self, on: bool) {
        if on {
            self.analyse_moods(false);
        } else {
            self.stop_moods();
        }
    }

    /// 2.58: the analysis ends after the song it is at; what it found is kept.
    pub(crate) fn leave_moods(&mut self) {
        self.stop_moods();
        self.moods.rx = None;
        self.moods.progress = None;
        (self.moods.again, self.moods.pending) = (false, false);
    }

    /// Every frame: the job's results and progress.
    pub fn poll_moods(&mut self) {
        let mut done = None;
        if let Some(rx) = &self.moods.rx {
            let mut fresh: Vec<(String, Mood)> = vec![];
            while let Ok(m) = rx.try_recv() {
                match m {
                    MoodMsg::Progress(i, n, path, mood) => {
                        self.moods.progress = Some((i, n));
                        if let Some(mood) = mood {
                            fresh.push((path, mood));
                        }
                    }
                    MoodMsg::Done(res) => done = Some(res),
                }
            }
            if !fresh.is_empty() {
                let map = Arc::make_mut(&mut self.moods.analysed);
                for (p, m) in fresh {
                    map.insert(p, m);
                }
                self.moods.pending = true;
            }
        }
        if self.moods.pending && (done.is_some() || self.moods.shown_at.elapsed() >= REDRAW) {
            self.moods.pending = false;
            self.moods.shown_at = Instant::now();
            self.moods_changed();
        } else if self.moods.pending {
            self.ctx.request_repaint_after(REDRAW);
        }
        if let Some(res) = done {
            self.moods.rx = None;
            self.moods.progress = None;
            self.moods.last = res;
            if std::mem::take(&mut self.moods.again) {
                self.analyse_moods(false);
            }
        }
    }

    /// 2.5: files were renamed (Tag Tools): their moods follow them to the new paths
    /// (the table in library.sqlite followed already).
    pub fn moods_renamed(&mut self, pairs: &[(String, String)]) {
        if !pairs.iter().any(|(old, _)| self.moods.analysed.contains_key(old) || self.moods.map.contains_key(old)) {
            return;
        }
        let mut map = (*self.moods.analysed).clone();
        for (old, new) in pairs {
            if let Some(m) = map.remove(old) {
                map.insert(new.clone(), m);
            }
        }
        self.moods.analysed = Arc::new(map);
        self.moods_changed(); // (the user's choices followed in `PlayerState::rename_path()`)
    }


    /// New results: the pages, the song lists, the tabs and Details show them.
    pub(crate) fn moods_changed(&mut self) {
        self.moods.map = self.shown_moods();
        self.keep_edited_moods();
        // (2.23, item 25: and while shuffle keeps to one mood picked in its menu)
        if self.queue.as_ref().is_some_and(|q| q.mood_only.is_some()) || self.queue.is_some() && self.state.shuffle_keep.iter().any(|k| k == "mood") {
            let moods = self.queue_moods(); // 2.6 (1ar): for the next order shuffle builds
            if let Some(q) = self.queue.as_mut() {
                q.moods = moods;
            }
        }
        self.moods.gen += 1;
        self.publish_moods();
        self.forget_lists();
    }

    /// The sidebar's status while the job runs (the least important of its texts).
    pub fn mood_status_line(&self) -> Option<String> {
        match self.moods.progress {
            Some((i, n)) if i < n => Some(tr!(
                "Analysing moods: {done} of {total} songs",
                done = realhires::stats::thousands(i as i64),
                total = realhires::stats::thousands(n as i64)
            )),
            _ => None,
        }
    }

    // -------------------------------------------------------- what is shown ---

    /// The number of songs of every card, worked out once per library and results.
    pub fn mood_counts(&mut self) -> Vec<(&'static str, usize)> {
        let key = (self.lib.gen, self.moods.gen + (self.autolists.gen << 32));
        if let Some((k, v)) = &self.moods.counts {
            if *k == key {
                return v.clone();
            }
        }
        let music = self.music_tracks(); // 2.28: the audiobooks are in no mood
        let v = moods::card_counts(music.as_deref().map(Vec::as_slice).unwrap_or(&self.lib.tracks), &self.moods.map);
        self.moods.counts = Some((key, v.clone()));
        v
    }

    /// The moods' generation for what is worked out from the whole library: the same all the
    /// while songs are being analysed (new results come every few seconds then).
    pub(crate) fn moods_key(&self) -> u64 {
        if self.moods.progress.is_some() {
            u64::MAX
        } else {
            self.moods.gen
        }
    }

    /// Every song's rank for this listener (`recommend::taste_scores()`; 2.9, item 11: by the
    /// genre map alone), worked out once per library, moods, likes and history.
    pub fn mood_scores(&mut self) -> Arc<HashMap<String, f64>> {
        let key = (self.lib.gen, self.likes_gen, self.history_gen, realhires::genremap::generation(), self.moods_key());
        if let Some((k, v)) = &self.moods.scores {
            if *k == key {
                return v.clone();
            }
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let plays = self.history.as_ref().map(|h| h.plays(0.0, None)).unwrap_or_default();
        let strengths = self.strengths(now); // 2.40
        let known = realhires::recommend::Known {
            tracks: &self.lib.tracks,
            plays: &plays,
            liked: &self.state.liked,
            disliked: &self.state.disliked,
            moods: &self.moods.map,
            strengths: Some(&strengths),
            ignored: None,
        };
        let v = Arc::new(realhires::recommend::taste_scores(&known, now));
        self.moods.scores = Some((key, v.clone()));
        v
    }

    /// A card's songs: at first (2.39; since 2.9 by the genre map alone) the ones that rank
    /// highest for this listener, equal ones in title order (`recommend::taste_order()`), or in
    /// the sort of a column heading clicked on the card's page (worked out once per library,
    /// results, likes, history and sort, never per frame).
    pub fn mood_list(&mut self, kind: &str, label: &str) -> Arc<Vec<String>> {
        let sort = self.moods.sort;
        let scores = if sort.is_none() { Some(self.mood_scores()) } else { None };
        let id = if sort.is_none() {
            format!("mood:{}:{kind}:{label}:{}:{}", self.moods.gen, self.history_gen, realhires::genremap::generation())
        } else {
            format!("mood:{}:{kind}:{label}:0:0", self.moods.gen)
        };
        let (kind, label) = (kind.to_string(), label.to_string());
        let music = self.music_tracks(); // 2.28: the audiobooks are in no mood
        self.cached_list(&id, sort, move |p| {
            let paths = moods::card_songs(&kind, &label, music.as_deref().map(Vec::as_slice).unwrap_or(&p.lib.tracks), &p.moods.map);
            match (sort, scores) {
                (None, Some(scores)) => realhires::recommend::taste_order(&paths, &scores),
                _ => {
                    let songs: Vec<&realhires::musiclib::Track> = paths.iter().filter_map(|x| p.lib.track(x)).collect();
                    crate::player::sort_tracks(songs, sort).iter().map(|t| t.path.clone()).collect()
                }
            }
        })
    }

    /// The songs of a card in the order its page shows them, from what was worked out last
    /// (Play of the bar with nothing playing).
    pub fn mood_page_songs(&self, kind: &str, label: &str) -> Vec<String> {
        let mut paths = moods::card_songs(kind, label, &self.lib.tracks, &self.moods.map);
        paths.retain(|p| !self.lib.track(p).is_some_and(|t| self.is_audiobook(t))); // 2.28
        match (&self.moods.sort, &self.moods.scores) {
            (None, Some((_, scores))) => realhires::recommend::taste_order(&paths, scores),
            (Some(sort), _) => {
                let songs: Vec<&realhires::musiclib::Track> = paths.iter().filter_map(|x| self.lib.track(x)).collect();
                crate::player::sort_tracks(songs, Some(*sort)).iter().map(|t| t.path.clone()).collect()
            }
            _ => paths,
        }
    }

    /// The Library page's Moods entry.
    pub fn moods_library_entry(&self) -> LibraryEntry {
        let n = moods::analysed_count(&self.lib.tracks, &self.moods.analysed);
        let count = match n {
            0 => no_mood_yet(),
            1 => tr!("1 song analysed").to_string(),
            n => tr!("{n} songs analysed", n = realhires::stats::thousands(n as i64)),
        };
        LibraryEntry { icon: Icon::Mood, name: tr!("Moods").to_string(), count, page: Page::Moods }
    }

    /// The Moods page's line under its title: how far the analysis is.
    pub fn moods_status_text(&self) -> String {
        let n = moods::analysed_count(&self.lib.tracks, &self.moods.analysed);
        let text = tr!(
            "{n} of {total} songs analysed",
            n = realhires::stats::thousands(n as i64),
            total = realhires::stats::thousands(self.lib.tracks.len() as i64)
        );
        let elsewhere = self.connlib.connected.as_ref();
        if let Some(c) = elsewhere.filter(|c| !c.tells_moods) {
            return tr!("The moods of {name}'s songs are shown here once it has version {version} or newer.", name = realhires::netshare::short_name(&c.name), version = crate::connlib::MOODS_SINCE);
        }
        let text = if elsewhere.is_some() {
            text // 2.58: (whether this computer analyses its own songs does not matter)
        } else if !self.scanner.cfg.analyse_moods {
            tr!("{text}. Analysing is turned off in Settings → Library.", text = text)
        } else if self.moods_busy() {
            tr!("{text}, analysing…", text = text)
        } else {
            text
        };
        // 2.6 (1am): what the analysis learns from
        match moods::choices_count(&self.lib.tracks, &self.state.song_moods) {
            0 => text,
            1 => tr!("{text}. It learns from your choice for 1 song.", text = text.trim_end_matches(['.', '。'])),
            n => tr!("{text}. It learns from your choices for {n} songs.", text = text.trim_end_matches(['.', '。']), n = realhires::stats::thousands(n as i64)),
        }
    }

    /// Create Playlist: an ordinary playlist of a card's songs ("Sad songs"; a taken name
    /// gets " 2"), in the order its page shows them (2.9); says what was made.  Returns its
    /// id (None without songs).
    pub fn create_mood_playlist(&mut self, kind: &str, label: &str) -> Option<String> {
        let paths = self.mood_list(kind, label).to_vec();
        if paths.is_empty() {
            return None;
        }
        let name = moods::playlist_name(label);
        let own = kind == "mood" && !moods::MOODS.contains(&label);
        let id = self.new_playlist(if own { label } else { i18n::tr(&name) }, &paths); // (an own mood's: its name)
        let p = self.state.playlist(&id)?;
        let n = p.songs.len();
        self.moods.message = if n == 1 {
            tr!("Made the playlist “{name}” with 1 song.", name = p.name)
        } else {
            tr!("Made the playlist “{name}” with {n} songs.", name = p.name, n = realhires::stats::thousands(n as i64))
        };
        Some(id)
    }

    // ------------------------------------------------------------- the pages ---

    /// The Moods page: a card per mood and per tempo, each with its colour, number of
    /// songs and meaning; a click opens its songs.  It says the labels are estimates.
    pub fn moods_page(&mut self, ui: &mut Ui, pal: &Palette) {
        let counts = self.mood_counts();
        let status = self.moods_status_text();
        self.moods.card_rects.clear();
        self.moods.own_rects.clear();
        let mut open = None;
        let mut new = false;
        let mut cards: Vec<MoodCard> = vec![];
        for ((kind, label), (_, songs)) in moods::CARDS.iter().zip(&counts) {
            cards.push(MoodCard { kind: *kind, label: label.to_string(), note: i18n::tr(moods::card_note(label)).to_string(), songs: *songs, color: card_color(label) });
        }
        // 2.44: the user's own moods
        let own = self.own_mood_counts();
        for (i, (o, songs)) in self.state.own_moods.iter().zip(own).enumerate() {
            let note = if o.auto { tr!("Your songs and ones like them") } else { tr!("Only songs you add") };
            cards.push(MoodCard { kind: OWN, label: o.name.clone(), note: note.to_string(), songs, color: look::parse_hex(OWN_COLORS[i % OWN_COLORS.len()]) });
        }
        // 2.6 (1ac): the cards the page's search box keeps, by name (as shown and in English)
        let labels: Vec<(&'static str, String)> = cards.iter().map(|c| (c.kind, c.label.clone())).collect();
        let kept = self.filter_items("moods", &labels, |_, (kind, l)| if *kind == OWN { vec![l.clone()] } else { vec![l.clone(), i18n::tr(l).to_string()] });
        // the title and the box stay above the cards, which scroll
        let count = kept.as_ref().map(|k| crate::pagesearch::of_count(k.len(), labels.len(), "card"));
        self.search_row(ui, pal, |_, ui| {
            ui.label(RichText::new(tr!("Moods")).font(look::title(28.0)).color(pal.text));
        });
        if let Some(c) = count {
            ui.label(RichText::new(c).color(pal.secondary));
        }
        egui::ScrollArea::vertical().id_salt("moods-page").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(4.0);
            ui.label(RichText::new(status).color(pal.secondary));
            ui.add_space(2.0);
            ui.label(RichText::new(i18n::tr(moods::ESTIMATE_NOTE)).small().color(pal.secondary));
            if kept.as_ref().is_some_and(|k| k.is_empty()) {
                self.nothing_matches(ui, pal);
            }
            for (title, kind) in SECTIONS {
                let shown: Vec<&MoodCard> =
                    cards.iter().enumerate().filter(|(i, c)| c.kind == kind && kept.as_ref().is_none_or(|k| k.contains(i))).map(|(_, c)| c).collect();
                if shown.is_empty() && (kind != OWN || kept.is_some()) {
                    continue;
                }
                ui.add_space(14.0);
                ui.label(RichText::new(i18n::tr(title)).font(look::title(18.0)).color(pal.text));
                ui.add_space(8.0);
                if kind == OWN && kept.is_none() {
                    let r = pill(ui, pal, Icon::Plus, tr!("New Mood…"), false);
                    self.moods.own_rects.push(("new", r.rect));
                    new |= r.clicked();
                    ui.add_space(8.0);
                }
                let w = ui.available_width();
                let cols = (((w + GAP) / (CARD_W + GAP)).floor() as usize).max(1);
                let cw = (w - (cols - 1) as f32 * GAP) / cols as f32;
                for row in shown.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        for c in row {
                            let (rect, resp) = ui.allocate_exact_size(vec2(cw, CARD_H), Sense::click());
                            let fill = if resp.hovered() { c.color.gamma_multiply(0.85) } else { c.color };
                            let p = ui.painter();
                            p.rect_filled(rect, CornerRadius::same(14), fill);
                            icons::paint(p, Rect::from_center_size(pos2(rect.right() - 26.0, rect.top() + 26.0), vec2(22.0, 22.0)), card_icon(c.kind, &c.label), Color32::WHITE);
                            let shown = if c.kind == OWN { c.label.as_str() } else { i18n::tr(&c.label) };
                            let name = crate::pages::elided(ui, shown, look::title(18.0), Color32::WHITE, cw - 56.0);
                            ui.painter().galley(pos2(rect.left() + 16.0, rect.top() + 26.0 - name.size().y / 2.0), name, Color32::WHITE);
                            ui.painter().text(pos2(rect.left() + 16.0, rect.top() + 54.0), Align2::LEFT_CENTER, plural(c.songs, "song"), look::title(13.0), Color32::WHITE);
                            let note = crate::pages::elided(ui, &c.note, look::text(12.0), Color32::WHITE, cw - 28.0);
                            ui.painter().galley(pos2(rect.left() + 16.0, rect.top() + 78.0 - note.size().y / 2.0), note, Color32::WHITE);
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.clicked() {
                                open = Some((if c.kind == OWN { "mood" } else { c.kind }, c.label.clone()));
                            }
                            self.moods.card_rects.push((c.label.clone(), rect));
                        }
                    });
                    ui.add_space(GAP - ui.spacing().item_spacing.y);
                }
            }
            ui.add_space(20.0);
        });
        if new {
            self.ask_new_mood(&[]);
        }
        if let Some((kind, label)) = open {
            self.go(Page::Mood(kind, label));
        }
    }

    /// A card's page: its name, "N songs, M minutes", Play, Shuffle, Create Playlist, a
    /// line saying the labels are estimates, and the songs.
    pub fn mood_page(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, label: &str) {
        // 2.44: whether it is one of the user's own, and whether the app adds songs to it
        let own = if kind == "mood" { self.state.own_moods.iter().find(|o| o.name == label).map(|o| o.auto) } else { None };
        let how = (kind == "mood").then(|| match own {
            Some(true) => tr!("The app adds songs that sound like the ones you put in, once three songs are in it. Put a song in with Add to Mood in its menu, or take one out with Remove from this mood. A song you changed yourself keeps its moods until you choose Back to the Analysis."),
            Some(false) => tr!("Only songs you add are in this mood. Put a song in with Add to Mood in its menu, or take one out with Remove from this mood."),
            None => tr!("Put a song into this mood with Add to Mood in its menu (a song can be in several moods), or take one out with Remove from this mood; songs that sound like the ones you choose follow your choices. A song you changed yourself keeps its moods until you choose Back to the Analysis."),
        });
        // 2.9 (item 11): another card's page starts with the genre map's order again
        let key = format!("{kind}:{label}");
        if self.moods.sort_for != key {
            self.moods.sort_for = key;
            self.moods.sort = None;
        }
        let all = self.mood_list(kind, label);
        // 2.6 (1ac): the songs the page's search box keeps; Play and Shuffle play them
        let list = self.filter_songs(&format!("mood:{kind}:{label}"), all.clone());
        let shown = label_name(kind, label).to_string();
        self.search_row(ui, pal, |_, ui| {
            ui.add(egui::Label::new(RichText::new(&shown).font(look::title(28.0)).color(pal.text)).truncate());
        });
        if self.page_filtering() {
            ui.label(RichText::new(crate::pagesearch::of_count(list.len(), all.len(), "song")).color(pal.secondary));
        } else {
            let secs: f64 = list.iter().filter_map(|p| self.lib.track(p)).map(|t| t.duration.max(0.0)).sum();
            let minutes = realhires::pyfmt::round_int(secs / 60.0).max(0) as usize;
            ui.label(RichText::new(tr!("{a}, {b}", a = plural(list.len(), "song"), b = plural(minutes, "minute"))).color(pal.secondary));
        }
        ui.add_space(10.0);
        let mut create = false;
        ui.horizontal_wrapped(|ui| {
            if !list.is_empty() {
                if pill(ui, pal, Icon::Play, tr!("Play"), true).clicked() {
                    self.play_in_order(list.to_vec(), &shown);
                }
                if pill(ui, pal, Icon::Shuffle, tr!("Shuffle"), true).clicked() {
                    self.shuffle_list(list.to_vec(), &shown);
                }
                let r = pill(ui, pal, Icon::Playlist, tr!("Create Playlist"), false);
                self.moods.create_rect = Some(r.rect);
                if r.clicked() {
                    create = true;
                }
            } else {
                self.moods.create_rect = None;
            }
            // 2.44: an own mood's name and who adds songs to it, and Delete
            self.moods.own_rects.clear();
            if let Some(auto) = own {
                let r = pill(ui, pal, Icon::Gear, tr!("Edit Mood…"), false);
                self.moods.own_rects.push(("edit", r.rect));
                if r.clicked() {
                    self.ask_name(tr!("Edit Mood"), label, NameAction::EditMood { name: label.to_string(), auto });
                }
                let r = pill(ui, pal, Icon::Trash, tr!("Delete Mood…"), false);
                self.moods.own_rects.push(("delete", r.rect));
                if r.clicked() {
                    self.confirm = Some(ConfirmAction::DeleteMood(label.to_string()));
                }
            }
            if kind == "mood" {
                self.addon_menu_of(ui, "moods", label, &shown, &list); // 2.56
            }
        });
        if create {
            self.create_mood_playlist(kind, label);
        }
        ui.add_space(6.0);
        if own != Some(false) {
            ui.label(RichText::new(i18n::tr(moods::ESTIMATE_NOTE)).small().color(pal.secondary));
        }
        if self.moods.sort.is_none() {
            ui.label(RichText::new(tr!("Songs whose genres lie near the ones you play and like come first, by the Every Noise at Once genre map; click a column heading to sort by it.")).small().color(pal.secondary));
        }
        if let Some(how) = how {
            ui.label(RichText::new(how).small().color(pal.secondary));
        }
        if !self.moods.message.is_empty() {
            ui.label(RichText::new(&self.moods.message).small().color(pal.accent));
        }
        ui.add_space(8.0);
        if all.is_empty() {
            let text = if own.is_some() { tr!("No song is in this mood yet.") } else { tr!("No song has this label yet. Songs get their labels while they are analysed.") };
            ui.label(RichText::new(text).color(pal.secondary));
            return;
        }
        if list.is_empty() {
            self.nothing_matches(ui, pal);
            return;
        }
        self.song_table(ui, pal, &list, &shown, true);
    }
}

/// A rounded button with an icon: filled with the accent colour (Play, Shuffle) or grey
/// (`pages::pill_widget()`, which centres the icon and the text).
pub(crate) fn pill(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, accent: bool) -> egui::Response {
    crate::pages::pill_widget(ui, pal, Some(icon), label, accent, true, true)
}

#[cfg(test)]
mod tests {
    //! The moods in the egui player, as `tests/test_moods_gui.py` checks them in the Tk
    //! one, with the same invented songs (`tests/mood_songs.py`'s integer synthesiser):
    //! the background analysis after the library update and its progress in the sidebar,
    //! the Moods entries, the Moods page's cards at 1024 px, a card's page with Create
    //! Playlist (a taken name gets " 2"), the BPM and Mood columns, a tab on moods,
    //! Details, a changed song analysed again, the setting off, and Japanese.
    use super::*;
    use crate::player::SongCol;
    use realhires::{musiclib, playerstate};

    const WIDTH: f32 = 1024.0;
    const HEIGHT: f32 = 740.0;

    // ---- the invented songs (tests/mood_songs.py)
    const NOTE_MHZ: [i64; 12] = [261626, 277183, 293665, 311127, 329628, 349228, 369994, 391995, 415305, 440000, 466164, 493883];

    fn period(note: usize, octave: i64, sr: i64) -> i64 {
        let f = NOTE_MHZ[note];
        let (num, den) = if octave >= 4 { (sr * 1000, f << (octave - 4)) } else { ((sr * 1000) << (4 - octave), f) };
        (2 * num + den).div_euclid(2 * den)
    }

    fn song(bpm: i64, major: bool, seconds: i64, sr: i64, gain: i64) -> Vec<i16> {
        // C - F - G - C, or Am - Dm - Em - Am: (note, octave) per bar, the bass first
        let chords: [[(usize, i64); 4]; 4] = if major {
            [[(0, 2), (0, 4), (4, 4), (7, 4)], [(5, 2), (5, 4), (9, 4), (0, 5)], [(7, 2), (7, 4), (11, 4), (2, 5)], [(0, 2), (0, 4), (4, 4), (7, 4)]]
        } else {
            [[(9, 2), (9, 3), (0, 4), (4, 4)], [(2, 2), (2, 4), (5, 4), (9, 4)], [(4, 2), (4, 4), (7, 4), (11, 4)], [(9, 2), (9, 3), (0, 4), (4, 4)]]
        };
        let (tone, click) = (6000i64, 9000i64);
        let total = seconds * sr;
        let mut out = vec![0i64; total as usize];
        let mut bar = 0;
        while bar * 4 * 60 * sr / bpm < total {
            let (start, end) = (bar * 4 * 60 * sr / bpm, total.min((bar + 1) * 4 * 60 * sr / bpm));
            for (i, (note, octave)) in chords[(bar % 4) as usize].iter().enumerate() {
                let amp = if i == 0 { tone * 3 / 2 } else { tone };
                let p = period(*note, *octave, sr);
                for n in start..end {
                    out[n as usize] += (amp * 4 * (2 * n.rem_euclid(p) - p).abs()).div_euclid(2 * p) - amp;
                }
            }
            bar += 1;
        }
        let (length, mut x, mut beat) = (sr / 100, 12345i64, 0i64);
        while beat * 60 * sr / bpm < total {
            let at = beat * 60 * sr / bpm;
            for k in 0..length.min(total - at) {
                x = (1103515245 * x + 12345).rem_euclid(1 << 31);
                out[(at + k) as usize] += (((x >> 15) - 32768) * (click * (length - k) / length)).div_euclid(32768);
            }
            beat += 1;
        }
        out.iter().map(|v| (v * gain).div_euclid(100).clamp(-32768, 32767) as i16).collect()
    }

    fn flac(dir: &std::path::Path, n: usize, title: &str, bpm: i64, major: bool, gain: i64) -> String {
        let wav = dir.join(format!("{title}.wav"));
        let samples = song(bpm, major, 6, 44100, gain);
        let mut data = Vec::new();
        for v in &samples {
            data.extend_from_slice(&v.to_le_bytes());
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut f = Vec::new();
        f.extend_from_slice(b"RIFF");
        f.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        f.extend_from_slice(b"WAVEfmt ");
        for v in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 44100u32.to_le_bytes().to_vec(), (44100u32 * 4).to_le_bytes().to_vec(), 4u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
            f.extend_from_slice(&v);
        }
        f.extend_from_slice(b"data");
        f.extend_from_slice(&(data.len() as u32).to_le_bytes());
        f.extend_from_slice(&data);
        std::fs::write(&wav, f).unwrap();
        let out = dir.join(format!("{n:02} {title}.flac"));
        let meta = [format!("title={title}"), "artist=Invented Band".into(), "album=Feelings".into(), format!("track={n}")];
        let mut args: Vec<String> = ["-v", "error", "-y", "-i"].iter().map(|s| s.to_string()).collect();
        args.push(wav.to_string_lossy().into_owned());
        for m in meta {
            args.extend(["-metadata".to_string(), m]);
        }
        args.push(out.to_string_lossy().into_owned());
        let st = std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap();
        assert!(st.success());
        let _ = std::fs::remove_file(&wav);
        realhires::paths::abspath(&out.to_string_lossy())
    }

    // ---- driving the window
    fn frame_with(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))), events, ..Default::default() };
        let output = ctx.run_ui(input, |ui| p.ui(ui));
        let mut out = vec![];
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn texts(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
        for _ in 0..3 {
            frame_with(ctx, p, vec![]);
        }
        frame_with(ctx, p, vec![])
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let e = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame_with(ctx, p, vec![e]);
        }
        frame_with(ctx, p, vec![egui::Event::PointerMoved(pos2(5.0, HEIGHT - 5.0))]);
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, mut seen: impl FnMut(&Player), done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}");
            frame_with(ctx, p, vec![]);
            seen(p);
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn has(t: &[String], s: &str) -> bool {
        t.iter().any(|x| x == s)
    }

    #[test]
    fn moods_pages_playlists_columns_tabs_and_details() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-moods-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music").join("Invented Band").join("Feelings");
        std::fs::create_dir_all(&music).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let happy = flac(&music, 1, "Happy", 128, true, 100);
        let sad = flac(&music, 2, "Sad", 72, false, 12);
        let intense = flac(&music, 3, "Intense", 150, false, 100);
        let chill = flac(&music, 4, "Chill", 84, true, 12);
        let mut cfg = realhires::settings::Settings::default();
        cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
        assert!(cfg.analyse_moods, "on by default");
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);

        // ---- the analysis after the library update, its progress in the sidebar
        let mut status = vec![];
        run_until(&ctx, &mut p, "the mood analysis", |p| status.extend(p.status_line()), |p| {
            p.lib.tracks.len() == 4 && p.lib_progress.is_none() && !p.moods_busy() && p.moods.last.is_some()
        });
        assert!(status.iter().any(|s| s.starts_with("Analysing moods: ") && s.ends_with(" of 4 songs")), "{status:?}");
        assert_eq!(p.status_line(), None, "cleared when the job ends");
        assert_eq!(p.moods.last, Some((4, 0)));
        for (path, mood, tempo) in [(&happy, "Happy", "Up-tempo"), (&sad, "Sad", "Slow"), (&intense, "Intense", "Up-tempo"), (&chill, "Chill", "Slow")] {
            let m = Arc::make_mut(&mut p.moods.analysed).get_mut(path.as_str()).unwrap();
            assert_eq!((m.mood.as_str(), m.tempo.as_str()), (moods::mood_of_feeling(m.feeling.unwrap()), tempo), "{path}: {m:?}");
            // (clicks over chords are no songs with a mood, so the pages get one song of each)
            m.mood = mood.into();
            m.energy_label = moods::ENERGIES[usize::from(mood == "Sad" || mood == "Chill")].into();
        }
        p.moods_changed();
        let bpm = p.moods.map[happy.as_str()].bpm;
        assert!((bpm - 128).abs() <= 2);

        // ---- the Library page's entry, after Composers, and the sidebar's
        let entries = p.library_entries();
        let i = entries.iter().position(|e| e.page == Page::Moods).unwrap();
        assert_eq!(entries[i - 1].page, Page::Composers);
        assert_eq!((entries[i].name.as_str(), entries[i].count.as_str()), ("Moods", "4 songs analysed"));
        let t = texts(&ctx, &mut p);
        assert!(has(&t, "Moods") && has(&t, "4 songs analysed"), "{t:?}");

        // ---- the Moods page: the cards, their counts, the note that they are estimates
        p.go(Page::Moods);
        let t = texts(&ctx, &mut p);
        for s in ["Moods", "Tempo", "4 of 4 songs analysed", moods::ESTIMATE_NOTE, "Happy", "Sad", "Chill", "Intense", "Up-tempo", "Mid-tempo", "Slow", "Cheerful and lively", "Slower than 90 BPM"] {
            assert!(has(&t, s), "{s}: {t:?}");
        }
        assert_eq!(t.iter().filter(|s| *s == "1 song").count(), 4, "{t:?}");
        assert_eq!(t.iter().filter(|s| *s == "2 songs").count(), 2, "{t:?}");
        assert_eq!(p.moods.card_rects.len(), 7);
        assert!(p.moods.card_rects.iter().all(|(_, r)| r.right() <= WIDTH && r.width() >= CARD_W - 1.0), "{:?}", p.moods.card_rects);
        let up = p.moods.card_rects.iter().find(|(l, _)| l == "Up-tempo").unwrap().1;
        click(&ctx, &mut p, up.center());
        assert_eq!(p.page, Page::Mood("tempo", "Up-tempo".into()));
        assert_eq!(p.page_label(&p.page.clone()), "Up-tempo");

        // ---- the card's page: Create Playlist, again with " 2"
        let t = texts(&ctx, &mut p);
        for s in ["Up-tempo", "2 songs, 0 minutes", "Play", "Shuffle", "Create Playlist", moods::ESTIMATE_NOTE] {
            assert!(has(&t, s), "{s}: {t:?}");
        }
        assert_eq!(*p.mood_list("tempo", "Up-tempo"), vec![happy.clone(), intense.clone()]);
        let create = p.moods.create_rect.expect("Create Playlist");
        assert!(create.right() <= WIDTH, "{create:?}");
        click(&ctx, &mut p, create.center());
        let names: Vec<&str> = p.state.playlists.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Up-tempo songs"]);
        assert_eq!(p.state.playlists[0].songs, vec![happy.clone(), intense.clone()]);
        assert_eq!(p.moods.message, "Made the playlist “Up-tempo songs” with 2 songs.");
        assert!(has(&texts(&ctx, &mut p), "Made the playlist “Up-tempo songs” with 2 songs."));
        click(&ctx, &mut p, create.center());
        assert_eq!(p.state.playlists.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Up-tempo songs", "Up-tempo songs 2"]);

        // ---- the BPM and Mood columns, chosen as the other columns
        let cols = p.state.columns_of("songs");
        p.state.set_columns("songs", &[cols, vec!["bpm".into(), "mood".into()]].concat());
        let t = texts(&ctx, &mut p);
        assert!(has(&t, "BPM") && has(&t, "Mood") && has(&t, &bpm.to_string()) && has(&t, "Intense"), "{t:?}");
        let track = p.lib.track(&happy).unwrap().clone();
        assert_eq!(crate::player::cell_text(&track, SongCol::Bpm), bpm.to_string());
        assert_eq!(crate::player::cell_text(&track, SongCol::Mood), "Happy");
        assert_eq!(SongCol::Bpm.info().1, "BPM (estimated)");
        let tip = mood_tip(&happy);
        assert!(tip.starts_with("Estimated from the audio: Happy · Energetic · ") && tip.contains("C major"), "{tip}");

        // ---- a tab on moods, sorted by BPM
        use realhires::smarttabs::{self, Rule, Tab};
        let rule = |f: &str, v: &str| Rule { field: f.into(), op: "is".into(), value: realhires::json::Value::Str(v.into()) };
        let tab = Tab { match_mode: "any".into(), sort: "bpm".into(), rules: vec![rule("mood", "Sad"), rule("tempo", "Up-tempo")], ..Tab::new("Moody") };
        smarttabs::save_tab(&tab, None, None).unwrap();
        p.reload_tabs();
        assert_eq!(*p.tab_list("Moody"), vec![sad.clone(), happy.clone(), intense.clone()]);

        // ---- Details on Now Playing
        p.play_list(vec![happy.clone()], Some(&happy), "Happy");
        p.np_tab = crate::player::NpTab::Details;
        p.go(Page::NowPlaying);
        texts(&ctx, &mut p);
        let d = p.np_hits.details.join("\n");
        assert!(d.contains("Mood (estimated): Happy, Energetic"), "{d}");
        assert!(d.contains(&format!("Tempo (estimated): {bpm} BPM, Up-tempo")) && d.contains("Key (estimated): C major"), "{d}");

        // ---- a changed song is analysed again after the library update, the others not
        let f = std::fs::File::options().write(true).open(&chill).unwrap();
        f.set_modified(std::time::SystemTime::now() + Duration::from_secs(5)).unwrap();
        drop(f);
        p.moods.last = None;
        p.update_library();
        run_until(&ctx, &mut p, "the changed song", |_| {}, |p| p.lib_progress.is_none() && !p.moods_busy() && p.moods.last.is_some());
        assert_eq!(p.moods.last, Some((1, 0)));
        Arc::make_mut(&mut p.moods.analysed).get_mut(chill.as_str()).unwrap().mood = "Chill".into();
        p.moods_changed();

        // ---- the setting off: nothing runs after an update; by hand it still can
        p.scanner.cfg.analyse_moods = false;
        p.moods_setting_changed(false);
        p.go(Page::Moods);
        assert!(has(&texts(&ctx, &mut p), "4 of 4 songs analysed. Analysing is turned off in Settings → Library."));
        assert!(!p.analyse_moods(false));
        assert!(p.analyse_moods(true));
        run_until(&ctx, &mut p, "a run by hand", |_| {}, |p| !p.moods_busy());
        assert_eq!(p.moods.last, Some((0, 0)));

        // ---- Japanese
        i18n::set_thread_language("ja");
        let t = texts(&ctx, &mut p);
        for s in ["ムード", "テンポ", "楽しい", "悲しい", "チル", "激しい", "アップテンポ", "ミドルテンポ", "スロー", "明るくにぎやか", "90 BPM未満"] {
            assert!(has(&t, s), "{s}: {t:?}");
        }
        assert!(t.iter().any(|s| s.starts_with("4曲中4曲を解析済み")), "{t:?}");
        p.go(Page::Mood("mood", "Sad".into()));
        let t = texts(&ctx, &mut p);
        assert!(has(&t, "悲しい") && has(&t, "プレイリストを作成"), "{t:?}");
        let id = p.create_mood_playlist("mood", "Sad").unwrap();
        assert_eq!(p.state.playlist(&id).unwrap().name, "悲しい曲");
        assert_eq!(p.moods.message, "1曲のプレイリスト「悲しい曲」を作成しました。");
        assert_eq!(detail_rows(p.moods.map.get(sad.as_str()))[2].1, "イ短調");
        i18n::set_thread_language("en");
        p.on_exit();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
