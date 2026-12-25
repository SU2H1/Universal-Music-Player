//! 2.9 (issue #13 item 11) in the egui player (the test; Rust app only), headlessly in a 1024 x
//! 768 window like the CI runners' screens: the Genres page marks the genres without an exact
//! match on the genre map; the Song Map page shows the library's genres in colour and the
//! others grey (or only the library's), its search box finds a typo through "Did you mean",
//! rings the genre and a click opens its genre page; a map genre's Properties includes one of
//! the library's genres with + (its mark goes, the file keeps it) and takes it out with ×;
//! Properties' Genre field suggests map names and offers "Did you mean", and with "Only allow
//! genres on the genre map" refuses a genre the map lacks, as Rename… of a genre does.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{genremap, musiclib, playerstate};

use crate::player::{NameAction, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// (title, genre)
const SONGS: [(&str, &str); 6] = [
    ("Blue Hour", "Jazz"),
    ("Late Set", "Jazz"),
    ("Fast Fingers", "Bebop"),
    ("Corner Talk", "Hip-Hop/Rap"),
    ("Keys", "Qwertyuiop"),
    ("Warehouse", "Techno"),
];

const AMBER: egui::Color32 = egui::Color32::from_rgb(0xf5, 0xb0, 0x16);

fn song(dir: &Path, n: usize, (title, genre): (&str, &str)) -> String {
    let d = dir.join(genre.replace('/', " "));
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 300 + 40 * n);
    let meta = [format!("title={title}"), format!("artist={genre} Trio"), format!("album={genre} Album"), format!("genre={genre}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

fn isolate(tmp: &Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
    // the user's genre map lies beside player.json
    std::env::remove_var(genremap::ENV);
}

struct Drawn {
    texts: Vec<(String, Rect)>,
    /// the amber warning triangles and where
    warnings: Vec<Rect>,
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Drawn {
    fn walk(shape: &egui::Shape, out: &mut Drawn) {
        match shape {
            egui::Shape::Text(t) => out.texts.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Path(path) if path.fill == AMBER => out.warnings.push(shape.visual_bounding_rect()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut d = Drawn { texts: vec![], warnings: vec![] };
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut d));
    out.drop_without_applying_deltas();
    d
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Drawn {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn button(pos: Pos2, pressed: bool, which: PointerButton) -> Event {
    Event::PointerButton { pos, button: which, pressed, modifiers: Default::default() }
}

fn click_with(ctx: &egui::Context, p: &mut Player, at: Pos2, which: PointerButton) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, true, which)]);
    run(ctx, p, vec![button(at, false, which)]);
    settle(ctx, p);
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    click_with(ctx, p, at, PointerButton::Primary);
}

fn key(k: egui::Key) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

/// The last place `text` was drawn (a window is drawn over the page).
fn last(d: &Drawn, text: &str) -> Rect {
    d.texts.iter().rev().find(|(s, _)| s == text).map(|(_, r)| *r).unwrap_or_else(|| {
        panic!("{text:?} is not shown: {:?}", d.texts.iter().map(|t| &t.0).collect::<Vec<_>>())
    })
}

/// The warning signs on the Genres page, by the genre whose card has one.
fn marked(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
    p.go(Page::Genres);
    let d = settle(ctx, p);
    let mut out: Vec<String> = p
        .group_cards
        .iter()
        .filter(|(_, r, _)| d.warnings.iter().any(|w| r.contains(w.center())))
        .map(|(n, _, _)| n.clone())
        .collect();
    out.sort();
    out
}

#[test]
fn genre_map_29_marks_song_map_properties_and_typing() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-songmap29-{}", std::process::id()));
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

    // ---- the Genres page: a warning sign on the genres without an exact match on the map
    assert_eq!(marked(&ctx, &mut p), ["Hip-Hop/Rap", "Qwertyuiop"]);

    // ---- the Song Map: in the sidebar and on the Library page, after Genres
    let keys = p.sidebar_available();
    let at = |k: &str| keys.iter().position(|x| x == k).unwrap_or_else(|| panic!("no {k} in {keys:?}"));
    assert_eq!(at("songmap"), at("genres") + 1);
    let entries: Vec<Page> = p.library_entries().into_iter().map(|e| e.page).collect();
    let g = entries.iter().position(|e| *e == Page::Genres).unwrap();
    assert_eq!(entries[g + 1], Page::SongMap);
    p.go(Page::SongMap);
    let d = settle(&ctx, &mut p);
    last(&d, "Song Map");
    last(&d, "3 of your 5 genres are on the map; the Genres page marks the others with a warning sign.");
    // jazz and bebop lie near the middle of the map: find one, and the names around it
    assert!(p.find_on_map("JAZZ"));
    assert_eq!(p.song_map.found.as_deref(), Some("jazz"));
    settle(&ctx, &mut p);
    let shown = p.song_map.drawn.clone();
    let jazz = shown.iter().find(|(n, _, _)| n == "jazz").expect("jazz is in view");
    assert!(jazz.2, "the library has it");
    assert!(jazz.1.left() > 0.0 && jazz.1.right() < W && jazz.1.top() > 0.0 && jazz.1.bottom() < H, "in view: {:?}", jazz.1);
    assert!(shown.iter().any(|(_, _, have)| !have), "genres the library lacks are drawn (grey)");
    assert!(shown.len() < 1000, "only the names in view are drawn: {}", shown.len());
    // only the library's genres
    p.change_settings(|c| c.song_map_mine_only = true);
    settle(&ctx, &mut p);
    assert!(p.song_map.drawn.iter().all(|(n, _, have)| *have || n == "jazz"), "{:?}", p.song_map.drawn);
    p.change_settings(|c| c.song_map_mine_only = false);

    // ---- the search box: a typo, Did you mean, the genre ringed and its page with a click
    p.song_map.found = None;
    p.song_map.search.clear();
    let boxr = p.song_map.search_rect.expect("the search box");
    click(&ctx, &mut p, boxr.center());
    settle(&ctx, &mut p);
    run(&ctx, &mut p, vec![Event::Text("bebpo".into())]);
    settle(&ctx, &mut p);
    let help = p.song_map.help.drawn.clone();
    assert_eq!(help.first().map(|h| h.0.as_str()), Some("bebop"), "Did you mean: {help:?}");
    click(&ctx, &mut p, help[0].1.center());
    assert_eq!(p.song_map.found.as_deref(), Some("bebop"));
    settle(&ctx, &mut p);
    let bebop = p.song_map.drawn.iter().find(|(n, _, _)| n == "bebop").cloned().expect("bebop in view");
    assert!(bebop.1.top() > 0.0 && bebop.1.bottom() < H, "{bebop:?}");
    click(&ctx, &mut p, bebop.1.center());
    assert_eq!(p.page, Page::Group("genres", "Bebop".into()));

    // ---- a map genre's Properties: + includes Hip-Hop/Rap in rap, × takes it out
    p.go(Page::SongMap);
    settle(&ctx, &mut p);
    p.open_map_genre_properties("Rap");
    let d = settle(&ctx, &mut p);
    last(&d, "Genre Properties");
    last(&d, "None of your genres counts as this one yet. Click + to include one.");
    let plus = p.song_map.props_plus.expect("the + button");
    click(&ctx, &mut p, plus.center());
    let dlg = p.name_dialog.as_ref().expect("the dialog of +");
    assert!(matches!(&dlg.action, NameAction::IncludeInMapGenre(g) if g == "rap"));
    // the library's genres (all of them: none counts as rap yet)
    let mut names = dlg.choices.clone();
    names.sort();
    assert_eq!(names, ["Bebop", "Hip-Hop/Rap", "Jazz", "Qwertyuiop", "Techno"]);
    let row = dlg.drawn.iter().find(|r| r.0 == "Hip-Hop/Rap").expect("its row").1;
    click(&ctx, &mut p, row.center());
    assert!(p.name_dialog.is_none(), "{:?}", p.name_dialog.as_ref().map(|d| &d.error));
    settle(&ctx, &mut p);
    let jackets: Vec<String> = p.song_map.props_jackets.iter().map(|j| j.0.clone()).collect();
    assert_eq!(jackets, ["Hip-Hop/Rap"]);
    assert!(genremap::on_map("hip-hop/rap"));
    let file = std::fs::read_to_string(tmp.join(genremap::FILE)).expect("genremap.json beside player.json");
    assert!(file.contains("\"included\"") && file.contains("Hip-Hop/Rap"), "{file}");
    assert_eq!(marked(&ctx, &mut p), ["Qwertyuiop"], "its mark is gone");
    // 2.9.1: the user can hide the warning signs (Settings → Library) and show them again
    p.change_settings(|c| c.genre_map_warning = false);
    assert!(marked(&ctx, &mut p).is_empty(), "the signs are hidden");
    p.change_settings(|c| c.genre_map_warning = true);
    assert_eq!(marked(&ctx, &mut p), ["Qwertyuiop"]);
    // its places count for For You and the shuffle
    assert!(!genremap::places("Hip-Hop/Rap").is_empty());
    // × on its jacket
    p.go(Page::SongMap);
    settle(&ctx, &mut p);
    let x = p.song_map.props_jackets[0].2.expect("the × of an included genre");
    click(&ctx, &mut p, x.center());
    assert!(p.song_map.props_jackets.is_empty());
    assert!(!genremap::on_map("Hip-Hop/Rap"));
    p.song_map.props = None;

    // ---- Properties' Genre field: Did you mean, and the optional rule
    let i = realhires::tagedit::FIELDS.iter().position(|f| *f == "genre").unwrap();
    p.edit_info(vec![files[4].clone()], "Keys".into(), "".into());
    let t0 = Instant::now();
    while p.edit_info.as_ref().unwrap().reading() {
        assert!(t0.elapsed() < Duration::from_secs(30), "timed out reading the tags");
        run(&ctx, &mut p, vec![]);
    }
    let d = settle(&ctx, &mut p);
    click(&ctx, &mut p, last(&d, "Qwertyuiop").right_center() - vec2(2.0, 0.0));
    let mut ev: Vec<Event> = (0..12).map(|_| key(egui::Key::Backspace)).collect();
    ev.push(Event::Text("bebpo".into()));
    run(&ctx, &mut p, ev);
    settle(&ctx, &mut p);
    assert_eq!(p.edit_info.as_ref().unwrap().text[i], "bebpo");
    let help = p.edit_info.as_ref().unwrap().genre_help.drawn.clone();
    assert_eq!(help.first().map(|h| h.0.as_str()), Some("bebop"), "{help:?}");
    click(&ctx, &mut p, help[0].1.center());
    assert_eq!(p.edit_info.as_ref().unwrap().text[i], "bebop");
    // 2.9.1: a genre the map has in another letter case says so ("Trip Hop" is trip hop)
    run(&ctx, &mut p, vec![Event::Text("; Trip Hop".into())]);
    let d = settle(&ctx, &mut p);
    assert_eq!(p.edit_info.as_ref().unwrap().text[i], "bebop; Trip Hop");
    assert_eq!(p.edit_info.as_ref().unwrap().genre_help.on_map.as_deref(), Some("Trip Hop"));
    last(&d, "on the genre map");
    // the help floats over the rows under the field (they never move); a click beside the
    // field (on its label) puts it away and leaves the checkbox under it where it was
    let check = last(&d, "Only allow genres on the genre map");
    assert!(p.edit_info.as_ref().unwrap().genre_help.area.is_some());
    click(&ctx, &mut p, last(&d, "Genre").center());
    let d = settle(&ctx, &mut p);
    assert!(p.edit_info.as_ref().unwrap().genre_help.area.is_none(), "the help is put away");
    assert_eq!(last(&d, "Only allow genres on the genre map"), check, "the rows did not move");
    // with "Only allow genres on the genre map", a genre the map lacks is refused
    click(&ctx, &mut p, check.center());
    assert!(p.scanner.cfg.genre_map_only, "the checkbox is the setting");
    p.edit_info.as_mut().unwrap().set("genre", "Bebop; Qwertyuiop Two");
    let cfg = p.scanner.cfg.clone();
    assert!(p.edit_info.as_mut().unwrap().save(&ctx, &cfg));
    assert!(p.edit_info.as_ref().unwrap().error.contains("Qwertyuiop Two"), "{}", p.edit_info.as_ref().unwrap().error);
    p.edit_info = None;
    settle(&ctx, &mut p);

    // ---- Rename… of a genre: the map's names after the library's, and the rule
    p.go(Page::Genres);
    settle(&ctx, &mut p);
    p.ask_rename_group("genres", "Qwertyuiop");
    settle(&ctx, &mut p);
    // 2.9.1: the "New genre" row of a name the map has in another letter case says so
    let mut ev: Vec<Event> = (0..12).map(|_| key(egui::Key::Backspace)).collect();
    ev.push(Event::Text("Trip Hop".into()));
    run(&ctx, &mut p, ev);
    let d = settle(&ctx, &mut p);
    let dlg = p.name_dialog.as_ref().unwrap();
    assert!(dlg.text_on_map && dlg.rows().first() == Some(&crate::mergelist::NameRow::New), "{:?}", dlg.rows());
    let new_row = last(&d, "New genre “Trip Hop”");
    assert!((last(&d, "on the genre map").center().y - new_row.center().y).abs() < 4.0, "on the row");
    let mut ev: Vec<Event> = (0..12).map(|_| key(egui::Key::Backspace)).collect();
    ev.push(Event::Text("bop".into()));
    run(&ctx, &mut p, ev);
    settle(&ctx, &mut p);
    let dlg = p.name_dialog.as_ref().unwrap();
    assert_eq!(dlg.text, "bop");
    assert!(!dlg.map_choices.is_empty() && dlg.map_choices.iter().all(|c| c.contains("bop")), "{:?}", dlg.map_choices);
    assert!(dlg.drawn.iter().any(|r| dlg.map_choices.contains(&r.0)), "the map's rows are drawn");
    assert!(!dlg.map_choices.iter().any(|c| c == "bebop"), "the library's Bebop is listed as a library genre");
    run(&ctx, &mut p, vec![Event::Text("x".into())]);
    settle(&ctx, &mut p);
    run(&ctx, &mut p, vec![key(egui::Key::Enter)]);
    let d = settle(&ctx, &mut p);
    let dlg = p.name_dialog.as_ref().expect("refused: the dialog stays");
    assert!(dlg.error.contains("bopx"), "{}", dlg.error);
    last(&d, &dlg.error.clone());
    p.name_dialog = None;
    p.change_settings(|c| c.genre_map_only = false);
    settle(&ctx, &mut p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The user's asks of 2026-12-23: a genre the map does not have is placed by how its songs
/// sound, with its warning sign; "Only the map's own genres" leaves it out, as it does a genre
/// the user added, and shows the map's own name of a renamed one.
#[test]
fn genres_the_map_does_not_have_are_placed_by_their_songs() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-songmap248-{}", std::process::id()));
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
    p.go(Page::SongMap);
    settle(&ctx, &mut p);
    assert!(!p.find_on_map("Qwertyuiop"), "no song of it was analysed");

    // ---- once a song of it was analysed: placed, marked, found, and a click opens its page
    let heard: Vec<i8> = (0..realhires::moodnet::SOUND as i8).map(|i| if i % 2 == 0 { 30 } else { -14 }).collect();
    let mood = realhires::moods::Mood { sound: heard, ..Default::default() };
    p.moods.map = std::sync::Arc::new([(files[4].clone(), mood)].into());
    p.moods.gen += 1;
    let d = settle(&ctx, &mut p);
    last(&d, "3 of your 5 genres are on the map; the Genres page marks the others with a warning sign.");
    last(&d, "1 genre the map does not have is placed by how its songs sound.");
    assert_eq!(p.songmap_library_entry().count, "3 of your genres on the map", "the Library page counts only those the map has");
    assert!(p.find_on_map("Qwertyuiop"));
    let d = settle(&ctx, &mut p);
    let on_map = |p: &Player, name: &str| p.song_map.drawn.iter().find(|x| x.0 == name).map(|x| x.1);
    let at = on_map(&p, "Qwertyuiop").expect("shown on the map");
    let mark = |d: &Drawn| d.warnings.iter().any(|w| w.right() <= at.left() + 1.0 && w.right() > at.left() - 20.0 && w.y_range().contains(at.center().y));
    assert!(mark(&d), "its warning sign: {:?} {at:?}", d.warnings);
    p.change_settings(|c| c.genre_map_warning = false);
    assert!(!mark(&settle(&ctx, &mut p)), "hidden with the setting");
    p.change_settings(|c| c.genre_map_warning = true);
    assert_eq!(marked(&ctx, &mut p), ["Hip-Hop/Rap", "Qwertyuiop"], "still no genre of the map");
    p.go(Page::SongMap);
    settle(&ctx, &mut p);
    click(&ctx, &mut p, at.center());
    assert_eq!(p.page, Page::Group("genres", "Qwertyuiop".into()));

    // ---- only the map's own genres, under its own names
    p.rename_map_genre("jazz", "My Jazz").unwrap();
    let jazz = genremap::bundled_place("jazz").unwrap();
    p.add_map_genre("Hip-Hop/Rap", jazz.0, jazz.1 + 60).unwrap();
    p.go(Page::SongMap);
    p.song_map.found = None;
    settle(&ctx, &mut p);
    assert!(p.find_on_map("My Jazz"));
    settle(&ctx, &mut p);
    assert!(on_map(&p, "My Jazz").is_some() && on_map(&p, "Hip-Hop/Rap").is_some() && on_map(&p, "jazz").is_none());
    p.change_settings(|c| c.song_map_original = true);
    let d = settle(&ctx, &mut p);
    assert!(on_map(&p, "My Jazz").is_none() && on_map(&p, "Hip-Hop/Rap").is_none() && on_map(&p, "jazz").is_some());
    assert!(!d.texts.iter().any(|t| t.0.contains("placed by how")), "nothing is said of what is not shown");
    p.change_settings(|c| c.song_map_original = false);
    settle(&ctx, &mut p);
    assert!(on_map(&p, "My Jazz").is_some() && on_map(&p, "Hip-Hop/Rap").is_some(), "nothing was lost");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The user's report of 2026-12-25 ("bug where genres overlap each other"): genres placed by
/// their sound were written over the map's own names, with a box behind them that cut those off.
#[test]
fn no_genre_name_on_the_map_covers_another() {
    const GENRES: [&str; 5] = ["DJ", "Classic Hard Rock", "Music Video", "Post-Modern Electronic Pop", "Techno"];
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-songmap251-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files: Vec<String> = GENRES.iter().enumerate().map(|(n, g)| song(&music, n, ("Song", g))).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == GENRES.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    // songs that sound nearly the same: the genres belong at the same place of the map
    let heard = |n: usize| -> Vec<i8> { (0..realhires::moodnet::SOUND).map(|i| if i % 2 == 0 { 30 + (i == n) as i8 } else { -14 }).collect() };
    let moods = files.iter().enumerate().take(4).map(|(n, f)| (f.clone(), realhires::moods::Mood { sound: heard(2 * n), ..Default::default() })).collect();
    p.moods.map = std::sync::Arc::new(moods);
    p.moods.gen += 1;
    p.go(Page::SongMap);
    settle(&ctx, &mut p);
    // and two of the user's own, over names of the map
    let techno = genremap::bundled_place("techno").unwrap();
    p.add_map_genre("My Techno", techno.0, techno.1).unwrap();
    p.rename_map_genre("jazz", "Jazz and Whatever Else They Play").unwrap();
    settle(&ctx, &mut p);

    let map = genremap::map();
    let names = ["DJ", "Classic Hard Rock", "Music Video", "Post-Modern Electronic Pop", "My Techno", "Jazz and Whatever Else They Play"];
    let mut full = 0;
    for name in names {
        let g = map.find(name).unwrap();
        // the map's own names there, as the page draws them: most places have no room
        let covers = |o: &genremap::Genre| (o.top - g.top).abs() < 10 && o.left < g.left + 40 && g.left < o.left + 40;
        full += map.genres.iter().any(|o| o.name != g.name && covers(o)) as usize;
        for zoom in crate::songmap::ZOOMS {
            p.song_map.scale = zoom;
            assert!(p.find_on_map(name));
            let d = settle(&ctx, &mut p);
            let rows = 11.5 * zoom;
            let (_, at, mine) = p.song_map.drawn.iter().find(|x| x.0 == name).unwrap_or_else(|| panic!("at {zoom}, {name} is not in view: {:?}", p.song_map.drawn)).clone();
            assert_eq!(mine, g.auto, "{name}");
            let sign = d.warnings.iter().find(|w| w.right() <= at.left() + 1.0 && w.right() > at.left() - 20.0 * zoom && w.y_range().contains(at.center().y));
            assert_eq!(sign.is_some(), g.auto, "{name}: {:?}", d.warnings);
            let from = sign.map_or(at.left(), |s| s.left());
            for (other, r, _) in p.song_map.drawn.iter().filter(|x| x.0 != name) {
                let beside = r.right() <= from || at.right() <= r.left();
                assert!(beside || (r.top() - at.top()).abs() >= rows, "at {zoom}, {name} {at:?} covers {other} {r:?}");
            }
        }
    }
    assert!(full >= 4, "only {full} would have covered another name: nothing was tested");
    p.song_map.scale = 1.0;
    p.song_map.found = None;
    let _ = std::fs::remove_dir_all(&tmp);
}
