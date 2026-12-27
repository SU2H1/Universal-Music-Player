//! 2.6 (1n): the list under the name dialog's field when it has names to choose from
//! (Merge into…, Merge N genres…, a genre dropped onto another, and renaming a composer or
//! a year), built in the Rust app only, as the user decided on 2026-12-03.
//!
//! The list shows only the names that hold every word typed (`textmatch`: case, accents and
//! punctuation ignored, parts of words count): the name equal to the text first, then the
//! names that start with it, then the others, each part by number of songs (most first),
//! each row with its number of songs.  When no name equals the text (case ignored), the
//! first row is "New genre “…”" ("New composer", "New year") for the typed name.  Until the
//! field is typed into the list shows every name, by number of songs, with the name the
//! dialog starts with highlighted.  Up and Down move the highlight, Enter, OK or a click
//! take the highlighted row.  The rows are worked out only when the text changes
//! (`NameDialog::refresh()`), never in every frame.
//!
//! 2.9 (item 11): renaming or merging genres also offers, after the library's genres, the
//! genre map's names for the text typed ("on the genre map") and "Did you mean …?" for a
//! typo (`genretyping.rs`), and the checkbox "Only allow genres on the genre map".

use std::cmp::Reverse;

use egui::{vec2, Key, Modifiers, RichText, Ui};
use realhires::pyunicode::casefold;
use realhires::textmatch::{self, Query};
use realhires::tr;

use crate::player::{plural, NameAction, NameDialog};

/// A row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameRow {
    /// "New genre “…”": the name typed
    New,
    /// a name to choose, by its index in `NameDialog::choices`
    Choice(usize),
    /// 2.9 (item 11): a name of the genre map, by its index in `NameDialog::map_choices`
    Map(usize),
}

/// The rows of the list for `text` (see the module's notes); `counts` are the songs of
/// each choice.
pub fn name_rows(choices: &[String], counts: &[usize], text: &str, typed: bool) -> Vec<NameRow> {
    let songs = |i: usize| counts.get(i).copied().unwrap_or(0);
    let query = Query::new(text);
    if !typed || query.is_empty() {
        let mut all: Vec<usize> = (0..choices.len()).collect();
        all.sort_by_key(|&i| Reverse(songs(i))); // stable: the library's order within a number
        return all.into_iter().map(NameRow::Choice).collect();
    }
    let start = textmatch::fold(text);
    let exact = casefold(text.trim());
    let mut hits: Vec<(u8, usize)> = choices
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let folded = textmatch::fold(c);
            if !query.matches_folded(&folded) {
                return None;
            }
            let rank = if casefold(c.trim()) == exact {
                0
            } else if folded.starts_with(&start) {
                1
            } else {
                2
            };
            Some((rank, i))
        })
        .collect();
    hits.sort_by_key(|&(rank, i)| (rank, Reverse(songs(i))));
    let mut rows = vec![];
    if hits.first().is_none_or(|h| h.0 != 0) {
        rows.push(NameRow::New);
    }
    rows.extend(hits.into_iter().map(|(_, i)| NameRow::Choice(i)));
    rows
}

/// The first row's text for a name that is not in the list yet.
pub fn new_row_text(kind: &str, name: &str) -> String {
    match kind {
        "composers" => tr!("New composer “{name}”", name = name),
        "years" => tr!("New year “{name}”", name = name),
        // 2.6 (1o)
        "artists" => tr!("New artist “{name}”", name = name),
        "album_artists" => tr!("New album artist “{name}”", name = name),
        "albums" => tr!("New album “{name}”", name = name),
        _ => tr!("New genre “{name}”", name = name),
    }
}

impl NameDialog {
    /// Genres, composers or years: what the dialog names.
    fn kind(&self) -> &'static str {
        match &self.action {
            NameAction::MergeGroups(k, _) | NameAction::RenameGroup(k, _) => k,
            NameAction::SameName { .. } => "artists", // 2.62
            _ => "genres",
        }
    }

    /// 2.9 (item 11): whether the dialog names genres of the library (Rename… and Merge… of
    /// genres), which the genre map helps with.
    pub fn map_help(&self) -> bool {
        matches!(self.action, NameAction::RenameGroup("genres", _) | NameAction::MergeGroups("genres", _))
    }

    /// Whether the dialog has a list under its field.
    pub fn has_list(&self) -> bool {
        !self.choices.is_empty() || self.map_help()
    }

    /// Work the rows out again when the text (or whether it was typed) changed, and put the
    /// highlight on the first row (typed) or on the name the dialog started with; true when
    /// they were worked out again.
    pub fn refresh(&mut self) -> bool {
        if self.list.as_ref().is_some_and(|(text, typed, _)| *text == self.text && *typed == self.typed) {
            return false;
        }
        let mut rows = name_rows(&self.choices, &self.counts, &self.text, self.typed);
        // 2.9 (item 11): the map's names for the text typed, after the library's genres
        // (those the list has already, and the text itself, left out)
        self.map_choices.clear();
        self.did_you_mean = None;
        self.text_on_map = false;
        if self.map_help() && !Query::new(&self.text).is_empty() {
            // 2.9.1: whether the name is on the map (letter case does not count), and "Did you
            // mean" for a typo as soon as the dialog opens, before anything is typed
            let map = realhires::genremap::map();
            self.text_on_map = map.counts(&self.text);
            self.did_you_mean = map.did_you_mean(&self.text).map(str::to_string);
        }
        if self.map_help() && self.typed && !Query::new(&self.text).is_empty() {
            let map = realhires::genremap::map();
            let have: std::collections::HashSet<String> =
                self.choices.iter().map(|c| realhires::musiclib::genre_key(c)).chain([realhires::musiclib::genre_key(&self.text)]).collect();
            self.map_choices = map
                .suggest(&self.text, crate::genretyping::SUGGESTIONS + have.len())
                .into_iter()
                .filter(|s| !have.contains(&realhires::musiclib::genre_key(s)))
                .take(crate::genretyping::SUGGESTIONS)
                .map(str::to_string)
                .collect();
            rows.extend((0..self.map_choices.len()).map(NameRow::Map));
        }
        self.row = if self.typed {
            (!rows.is_empty() && !Query::new(&self.text).is_empty()).then_some(0)
        } else {
            let text = casefold(self.text.trim());
            rows.iter().position(|r| matches!(r, NameRow::Choice(i) if casefold(self.choices[*i].trim()) == text))
        };
        self.list = Some((self.text.clone(), self.typed, rows));
        true
    }

    /// The rows as last worked out.
    pub fn rows(&self) -> &[NameRow] {
        self.list.as_ref().map(|l| l.2.as_slice()).unwrap_or(&[])
    }

    /// The name Enter, OK or a click take: the highlighted choice, else the field's text.
    pub fn taken(&self) -> String {
        match self.row.and_then(|r| self.rows().get(r)) {
            Some(NameRow::Choice(i)) => self.choices[*i].clone(),
            Some(NameRow::Map(i)) => self.map_choices[*i].clone(),
            _ => self.text.clone(),
        }
    }
}

/// The presses of Up and Down for the list, taken before the field sees them (it would move
/// its cursor).
pub fn take_keys(ui: &mut Ui, d: &NameDialog) -> (usize, usize) {
    if !d.has_list() {
        return (0, 0);
    }
    ui.input_mut(|i| (i.count_and_consume_key(Modifiers::NONE, Key::ArrowUp), i.count_and_consume_key(Modifiers::NONE, Key::ArrowDown)))
}

/// The list under the field; true when a row was clicked (it is then the highlighted one).
pub fn choice_list(ui: &mut Ui, d: &mut NameDialog, (up, down): (usize, usize)) -> bool {
    let changed = d.refresh();
    let n = d.rows().len();
    for _ in 0..if n > 0 { down } else { 0 } {
        d.row = Some(d.row.map_or(0, |r| (r + 1).min(n - 1)));
    }
    for _ in 0..if n > 0 { up } else { 0 } {
        d.row = Some(d.row.map_or(0, |r| r.saturating_sub(1)));
    }
    let follow = changed || up > 0 || down > 0;
    let kind = d.kind();
    let name = d.text.trim().to_string();
    let mut clicked = false;
    let mut drawn = Vec::with_capacity(n);
    egui::ScrollArea::vertical().max_height(160.0).id_salt("name-choices").show(ui, |ui| {
        ui.set_width(320.0);
        for k in 0..n {
            let (label, count) = match d.rows()[k] {
                // 2.9.1: a new name that the genre map has (in any letter case) says so
                NameRow::New => (new_row_text(kind, &name), d.text_on_map.then(|| tr!("on the genre map").to_string())),
                NameRow::Choice(i) => (d.choices[i].clone(), Some(plural(d.counts.get(i).copied().unwrap_or(0), "song"))),
                NameRow::Map(i) => (d.map_choices[i].clone(), Some(tr!("on the genre map").to_string())),
            };
            let mut b = egui::Button::selectable(d.row == Some(k), label.as_str()).min_size(vec2(ui.available_width(), 0.0)).truncate();
            if let Some(c) = count {
                b = b.shortcut_text(c);
            }
            let r = ui.add(b);
            if follow && d.row == Some(k) {
                r.scroll_to_me(None);
            }
            if r.clicked() {
                d.row = Some(k);
                clicked = true;
            }
            drawn.push((label, r.rect));
        }
    });
    // 2.9 (item 11): "Did you mean …?" for a typo: a click puts the name into the field
    if let Some(dym) = d.did_you_mean.clone() {
        let r = ui
            .horizontal(|ui| {
                ui.label(RichText::new(tr!("Did you mean")).color(ui.visuals().weak_text_color()));
                let link = ui.link(RichText::new(&dym).strong());
                if link.clicked() {
                    d.text = dym.clone();
                    d.fresh = true;
                    d.typed = true;
                }
                link.rect
            })
            .inner;
        drawn.push((dym, r));
    }
    d.drawn = drawn;
    clicked
}

#[cfg(test)]
mod tests {
    //! Headlessly in a 1024 x 768 window like the CI runners' screens, in English and
    //! Japanese: typing narrows the list, the order rule, Up/Down/Enter, a click, the "New
    //! genre" row, and the merge writing the name taken; composers and years get the list.

    use super::*;
    use crate::player::{ConfirmAction, NameAction, Page, Player};
    use egui::{pos2, Event, PointerButton, Pos2, Rect};
    use realhires::settings::Settings;
    use realhires::{i18n, musiclib, playerstate};
    use std::process::Command;
    use std::time::{Duration, Instant};

    const W: f32 = 1024.0;
    const H: f32 = 768.0;

    /// The songs: (title, genre, composer, year).
    const SONGS: [(&str, &str, &str, &str); 11] = [
        ("Field Song", "Folk", "Ann", "1999"),
        ("Stone One", "Rock", "Bob", "2001"),
        ("Stone Two", "Rock", "Bob", "2001"),
        ("Pop One", "Pop Rock", "Bobby", "2005"),
        ("Pop Two", "Pop Rock", "Carla", "2005"),
        ("Pop Three", "Pop Rock", "Carla", "2005"),
        ("Heavy", "Hard Rock", "Dan", "2010"),
        ("Swing", "Rockabilly", "Eve", "1958"),
        ("Groove", "R&B", "Eve", "1999"),
        ("Blue One", "Jazz", "Fay", "1960"),
        ("Blue Two", "Jazz", "Fay", "1960"),
    ];

    fn song(dir: &std::path::Path, n: usize, (title, genre, composer, year): (&str, &str, &str, &str)) -> String {
        let d = dir.join(genre.replace('&', "and"));
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 300 + 40 * n);
        let meta = [
            format!("title={title}"),
            format!("artist={genre} Band"),
            format!("album={genre} Album"),
            format!("genre={genre}"),
            format!("composer={composer}"),
            format!("date={year}"),
        ];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    fn genre_of(path: &str) -> String {
        let tags = realhires::probe::probe(path).unwrap().tags;
        tags.iter().find(|(k, _)| k == "genre").map(|(_, v)| v.clone()).unwrap_or_default()
    }

    fn isolate(tmp: &std::path::Path) {
        let _ = std::fs::remove_dir_all(tmp);
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    }

    /// One frame of the 1024 x 768 window with these events: every text drawn and where.
    fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
        let out = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut v = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
        out.drop_without_applying_deltas();
        v
    }

    /// The events, then frames until the dialog's list stands still; the texts drawn last.
    fn settle(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
        let mut t = run(ctx, p, events);
        for _ in 0..4 {
            t = run(ctx, p, vec![]);
        }
        t
    }

    fn key(k: egui::Key) -> Event {
        Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        run(ctx, p, vec![Event::PointerMoved(at)]);
        run(ctx, p, vec![button(at, true)]);
        run(ctx, p, vec![button(at, false)]);
        run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
    }

    fn dialog(p: &Player) -> &NameDialog {
        p.name_dialog.as_ref().expect("the name dialog")
    }

    /// The rows of the list as drawn last.
    /// (the library's rows: 2.9's rows of the genre map and Did you mean come after them and
    /// are left out, `songmap29.rs` checks them)
    fn labels(p: &Player) -> Vec<String> {
        let d = dialog(p);
        let n = d.rows().iter().filter(|r| !matches!(r, NameRow::Map(_))).count();
        d.drawn.iter().take(n).map(|r| r.0.clone()).collect()
    }

    fn row_rect(p: &Player, label: &str) -> Rect {
        dialog(p).drawn.iter().find(|r| r.0 == label).unwrap_or_else(|| panic!("no row {label:?} in {:?}", labels(p))).1
    }

    /// The highlighted row's text.
    fn highlighted(p: &Player) -> Option<String> {
        let d = dialog(p);
        d.row.and_then(|r| d.drawn.get(r)).map(|r| r.0.clone())
    }

    /// The question asked after the dialog: the name it writes.
    fn confirm_name(p: &Player) -> String {
        match &p.confirm {
            Some(ConfirmAction::RetagGroup { name, .. }) => name.clone(),
            other => panic!("no confirmation: {other:?}"),
        }
    }

    /// Change in the confirmation, then wait until the files are written and read again.
    fn write(ctx: &egui::Context, p: &mut Player) {
        let action = p.confirm.take().unwrap();
        p.confirmed(action);
        let t0 = Instant::now();
        while !(p.tag_job.as_ref().is_some_and(|j| j.done()) && !p.library_updating()) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out writing the files");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
        p.tag_job = None;
        settle(ctx, p, vec![]);
    }

    fn scenario(lang: &str) {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language(lang);
        let ja = lang == "ja";
        let new = |kind: &str, n: &str| match (ja, kind) {
            (false, "composers") => format!("New composer “{n}”"),
            (false, "years") => format!("New year “{n}”"),
            (false, _) => format!("New genre “{n}”"),
            (true, "composers") => format!("新規作曲者「{n}」"),
            (true, "years") => format!("新規の年「{n}」"),
            (true, _) => format!("新規ジャンル「{n}」"),
        };
        assert_eq!(new_row_text("genres", "x"), new("genres", "x"));
        assert_eq!(plural(3, "song"), if ja { "3曲" } else { "3 songs" });
        let tmp = std::env::temp_dir().join(format!("rhr-merge26-{lang}-{}", std::process::id()));
        isolate(&tmp);
        let music = tmp.join("Music");
        let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        cfg.theme = "Light".into();
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        let t0 = Instant::now();
        while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
            run(&ctx, &mut p, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
        p.go(Page::Genres);
        settle(&ctx, &mut p, vec![]);

        // ---- Merge into… for Folk: before typing every other genre, by number of songs, each
        // with its number of songs beside it, nothing highlighted
        p.ask_merge_groups("genres", vec!["Folk".into()]);
        let t = settle(&ctx, &mut p, vec![]);
        assert_eq!(labels(&p), ["Pop Rock", "Jazz", "Rock", "Hard Rock", "R&B", "Rockabilly"]);
        assert_eq!(dialog(&p).row, None);
        for (name, n) in [("Pop Rock", 3), ("Jazz", 2), ("Rockabilly", 1)] {
            let row = row_rect(&p, name);
            assert!(row.width() > 250.0 && row.right() < W && row.bottom() < H, "{row:?}");
            let count = plural(n, "song");
            assert!(t.iter().any(|(s, r)| *s == count && row.contains(r.center())), "{count} in the row of {name}");
        }
        // typing narrows it (case ignored): "New genre “ROC”" first (no genre is called that),
        // then the names that start with it, then the others, each by number of songs
        let t = settle(&ctx, &mut p, vec![Event::Text("ROC".into())]);
        assert_eq!(dialog(&p).text, "ROC");
        assert_eq!(labels(&p), [new("genres", "ROC").as_str(), "Rock", "Rockabilly", "Pop Rock", "Hard Rock"]);
        assert_eq!(highlighted(&p), Some(new("genres", "ROC")));
        assert!(t.iter().any(|(s, _)| *s == new("genres", "ROC")), "the row is drawn");
        // "ROCk" is the name of a genre: no "New genre" row, the genre first
        settle(&ctx, &mut p, vec![Event::Text("k".into())]);
        assert_eq!(labels(&p), ["Rock", "Rockabilly", "Pop Rock", "Hard Rock"]);
        assert_eq!(highlighted(&p).as_deref(), Some("Rock"));
        // Up and Down move the highlight; the field keeps its text
        settle(&ctx, &mut p, vec![key(egui::Key::ArrowDown)]);
        settle(&ctx, &mut p, vec![key(egui::Key::ArrowDown)]);
        assert_eq!(highlighted(&p).as_deref(), Some("Pop Rock"));
        settle(&ctx, &mut p, vec![key(egui::Key::ArrowUp)]);
        assert_eq!(highlighted(&p).as_deref(), Some("Rockabilly"));
        // 2.9: the genre map's names for "ROCk" follow the library's rows, and Down goes on into them
        let rows = dialog(&p).rows().len();
        assert!(matches!(dialog(&p).rows()[rows - 1], NameRow::Map(_)), "{:?}", dialog(&p).rows());
        for _ in 0..rows + 2 {
            run(&ctx, &mut p, vec![key(egui::Key::ArrowDown)]);
        }
        settle(&ctx, &mut p, vec![]);
        assert_eq!(dialog(&p).row, Some(rows - 1), "the last row stays");
        for _ in 0..rows - 2 {
            run(&ctx, &mut p, vec![key(egui::Key::ArrowUp)]);
        }
        settle(&ctx, &mut p, vec![]);
        assert_eq!((highlighted(&p).as_deref(), dialog(&p).text.as_str()), (Some("Rockabilly"), "ROCk"));
        // Enter takes the highlighted genre: the question names it (Cancel: nothing written)
        settle(&ctx, &mut p, vec![key(egui::Key::Enter)]);
        assert!(p.name_dialog.is_none());
        assert_eq!(confirm_name(&p), "Rockabilly");
        p.confirm = None;

        // ---- a click takes a row; punctuation is ignored ("rb" finds R&B); the merge writes it
        p.ask_merge_groups("genres", vec!["Folk".into()]);
        settle(&ctx, &mut p, vec![]);
        settle(&ctx, &mut p, vec![Event::Text("rb".into())]);
        assert_eq!(labels(&p), [new("genres", "rb").as_str(), "R&B"]);
        let at = row_rect(&p, "R&B").center();
        click(&ctx, &mut p, at);
        assert!(p.name_dialog.is_none(), "the click took the row");
        assert_eq!(confirm_name(&p), "R&B");
        write(&ctx, &mut p);
        assert_eq!(genre_of(&files[0]), "R&B");
        assert!(p.lib.genres.iter().all(|g| g.name != "Folk"), "Folk is gone");

        // ---- the "New genre" row: Enter takes the name typed, which is written
        p.ask_merge_groups("genres", vec!["Jazz".into()]);
        settle(&ctx, &mut p, vec![]);
        settle(&ctx, &mut p, vec![Event::Text("Smooth Jazz".into())]);
        assert_eq!(labels(&p), [new("genres", "Smooth Jazz")]);
        assert_eq!(dialog(&p).row, Some(0));
        settle(&ctx, &mut p, vec![key(egui::Key::Enter)]);
        assert_eq!(confirm_name(&p), "Smooth Jazz");
        write(&ctx, &mut p);
        assert_eq!((genre_of(&files[9]), genre_of(&files[10])), ("Smooth Jazz".to_string(), "Smooth Jazz".to_string()));

        // ---- Merge N genres… (two chosen, the biggest first): before typing both are listed,
        // the name filled in highlighted; OK takes it
        p.ask_merge_groups("genres", vec!["Hard Rock".into(), "Rock".into()]);
        settle(&ctx, &mut p, vec![]);
        assert_eq!((labels(&p), dialog(&p).text.as_str()), (vec!["Rock".to_string(), "Hard Rock".to_string()], "Rock"));
        assert_eq!(highlighted(&p).as_deref(), Some("Rock"));
        p.name_dialog = None;

        // ---- composers and years are merged by renaming them: the same list
        p.go(Page::Composers);
        settle(&ctx, &mut p, vec![]);
        p.ask_rename_group("composers", "Ann");
        settle(&ctx, &mut p, vec![]);
        assert_eq!(labels(&p), ["Bob", "Carla", "Eve", "Fay", "Bobby", "Dan"], "the other composers");
        let back = vec![key(egui::Key::Backspace); 3];
        settle(&ctx, &mut p, back);
        settle(&ctx, &mut p, vec![Event::Text("bo".into())]);
        assert_eq!(labels(&p), [new("composers", "bo").as_str(), "Bob", "Bobby"]);
        settle(&ctx, &mut p, vec![key(egui::Key::ArrowDown), key(egui::Key::Enter)]);
        assert_eq!(confirm_name(&p), "Bob");
        p.confirm = None;
        p.go(Page::Years);
        settle(&ctx, &mut p, vec![]);
        p.ask_rename_group("years", "1999");
        settle(&ctx, &mut p, vec![]);
        settle(&ctx, &mut p, vec![key(egui::Key::Backspace); 4]);
        settle(&ctx, &mut p, vec![Event::Text("19".into())]);
        assert_eq!(labels(&p), [new("years", "19").as_str(), "1960", "1958"]);
        settle(&ctx, &mut p, vec![key(egui::Key::Escape)]);
        assert!(p.name_dialog.is_none() && p.confirm.is_none(), "Esc closes it");

        i18n::set_thread_language("en");
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn merge_list_26_narrows_while_typing_in_english() {
        scenario("en");
    }

    #[test]
    fn merge_list_26_narrows_while_typing_in_japanese() {
        scenario("ja");
    }

    /// 2.6.1: the name dialog asks for the focus only when its field lacks it, because every
    /// request interrupts the input method's composition: asking in every frame let Backspace
    /// work but no letter typed with a Japanese input method arrive (renaming an artist).
    #[test]
    fn name_dialog_keeps_the_input_methods_composition() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-name-ime-{}", std::process::id()));
        isolate(&tmp);
        let mut cfg = Settings::default();
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run(&ctx, &mut p, vec![]);
        p.ask_name("Rename artist", "Kali", NameAction::NewPlaylist(vec![]));
        let frame = |p: &mut Player, events: Vec<Event>| {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
            let out = ctx.run_ui(raw, |ui| p.ui(ui));
            let ime = out.platform_output.ime;
            out.drop_without_applying_deltas();
            ime
        };
        frame(&mut p, vec![]); // the field takes the focus
        for n in 0..5 {
            let ime = frame(&mut p, vec![]).expect("the field has the focus");
            assert!(!ime.should_interrupt_composition, "frame {n} interrupted the composition");
        }
        let preedit = |t: &str| Event::Ime(egui::ImeEvent::Preedit { text: t.into(), active_range_chars: None });
        for events in [
            vec![preedit("u")],
            vec![preedit("うちだ")],
            vec![Event::Ime(egui::ImeEvent::Commit("内田".into()))],
            vec![Event::Text("x".into())],
        ] {
            let ime = frame(&mut p, events).expect("the field keeps the focus");
            assert!(!ime.should_interrupt_composition);
        }
        assert_eq!(p.name_dialog.as_ref().expect("the name dialog").text, "Kali内田x");
        frame(&mut p, vec![key(egui::Key::Backspace)]);
        assert_eq!(p.name_dialog.as_ref().unwrap().text, "Kali内田");
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn merge_list_26_rows_order_and_new_row() {
        let names: Vec<String> = ["Rock", "Pop Rock", "Rockabilly", "Café Jazz", "R&B"].iter().map(|s| s.to_string()).collect();
        let counts = [2, 5, 1, 3, 4];
        let shown = |rows: Vec<NameRow>| -> Vec<String> {
            rows.into_iter().map(|r| match r { NameRow::New => "+".to_string(), NameRow::Choice(i) => names[i].clone(), NameRow::Map(i) => format!("map:{i}") }).collect()
        };
        assert_eq!(shown(name_rows(&names, &counts, "", false)), ["Pop Rock", "R&B", "Café Jazz", "Rock", "Rockabilly"]);
        assert_eq!(shown(name_rows(&names, &counts, "rock", false)), ["Pop Rock", "R&B", "Café Jazz", "Rock", "Rockabilly"], "not typed");
        assert_eq!(shown(name_rows(&names, &counts, "  ", true)), ["Pop Rock", "R&B", "Café Jazz", "Rock", "Rockabilly"]);
        assert_eq!(shown(name_rows(&names, &counts, "ro", true)), ["+", "Rock", "Rockabilly", "Pop Rock"]);
        assert_eq!(shown(name_rows(&names, &counts, " ROCK ", true)), ["Rock", "Rockabilly", "Pop Rock"]);
        assert_eq!(shown(name_rows(&names, &counts, "cafe", true)), ["+", "Café Jazz"], "accents ignored");
        assert_eq!(shown(name_rows(&names, &counts, "jazz cafe", true)), ["+", "Café Jazz"], "every word, any order");
        assert_eq!(shown(name_rows(&names, &counts, "r&b", true)), ["R&B"]);
        assert_eq!(shown(name_rows(&names, &counts, "blues", true)), ["+"]);
    }
}
