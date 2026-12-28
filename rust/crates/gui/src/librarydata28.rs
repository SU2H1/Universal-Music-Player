//! 2.8 item 13 in the egui player (the test; Rust app only), headlessly in a 1024 x 768 window
//! like the CI runners' screens: computer A keeps its likes, a playlist, a colour label, a play
//! and a song's moods analysis in its library folder; the folder goes to computer B at another
//! path, where the analysis is taken in at once and "Data from another computer" shows at the
//! foot of the sidebar; until Bring Them In, B never writes over A's file; the window lists what
//! it adds, asks about the song liked on A and disliked on B and about B's playlist of the same
//! name; after it, B's likes, playlist, label and history hold A's too, and B writes the union.
//! Back on A under another drive letter, A's own data follows the folder.  Export My Data writes
//! one file with A's data and a theme, and Import My Data on a third computer brings both in.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::librarydata as ld;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};

use crate::player::Player;

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn song(dir: &Path, n: usize, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=3", 300 + 50 * n);
    let meta = [format!("title={title}"), "artist=Lantern".to_string(), "album=Harbour".to_string(), format!("track={}", n + 1)];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// Every file of this computer (`name`) in its own folder.
fn computer(tmp: &Path, name: &str) -> PathBuf {
    let d = tmp.join(format!("data-{name}"));
    std::fs::create_dir_all(&d).unwrap();
    std::env::set_var("REALHIRES_RESULTS", d.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", d.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, d.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, d.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, d.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, d.join("tabs"));
    std::env::set_var(realhires::dspchain::COMPONENTS_ENV, d.join("components"));
    std::env::set_var(realhires::covers::COVERS_ENV, d.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, d.join("trash"));
    std::env::set_var(realhires::applog::LOGS_ENV, d.join("logs"));
    std::env::set_var(ld::LOCAL_ENV, d.join(ld::LOCAL_FILE));
    d
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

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
    let mut texts = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
    out.drop_without_applying_deltas();
    texts
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
    settle(ctx, p);
}

fn click_text(ctx: &egui::Context, p: &mut Player, text: &str) {
    let t = settle(ctx, p);
    // the last one drawn: a window is drawn over the page
    let at = t.iter().rev().find(|(s, r)| s == text && r.bottom() < H).map(|(_, r)| r.center()).unwrap_or_else(|| {
        let shown: Vec<&String> = t.iter().map(|(s, _)| s).collect();
        panic!("{text:?} is not shown: {shown:?}")
    });
    click(ctx, p, at);
}

fn wait(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}: checking {} writing {} reading {} started {}", p.libdata.checking(), p.libdata.writing(), p.reading_library(), p.lib.tracks.len());
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// A player for the library folder `music`, once the library is read and its data checked.
fn player(ctx: &egui::Context, music: &Path, songs: usize) -> Player {
    player_with(ctx, music, songs, |cfg| cfg.library_data_auto = false) // 2.30: this test asks first
}

fn player_with(ctx: &egui::Context, music: &Path, songs: usize, set: impl Fn(&mut Settings)) -> Player {
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    set(&mut cfg);
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(ctx, cfg, vec![]);
    wait(ctx, &mut p, "the library", |p| p.lib.tracks.len() == songs && !p.library_updating());
    // ... and its first write: once the check is done the player writes the folder's files in a
    // thread with the state of that moment, and a slow runner could finish that write after
    // the test's own `libdata_flush()`, putting the older state back (Windows, 2.10.0)
    wait(ctx, &mut p, "the library data's check", |p| !p.libdata.checking() && !p.libdata.writing() && !p.reading_library());
    p
}

fn texts(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
    settle(ctx, p).into_iter().map(|(s, _)| s).collect()
}

#[test]
fn library_data_28_travels_merges_moves_and_exports() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-libdata28-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let ctx = egui::Context::default();

    // ---- computer A
    let data_a = computer(&tmp, "a");
    let music_a = tmp.join("A").join("Music");
    let titles = ["One", "Two", "Three"];
    let a: Vec<String> = titles.iter().enumerate().map(|(i, t)| song(&music_a, i, t)).collect();
    let mut p = player(&ctx, &music_a, 3);
    p.state.set_liked(&a[0], true);
    p.state.set_liked(&a[2], true);
    p.state.create_playlist("Road", &[a[0].clone(), a[2].clone()], 1000.0);
    p.state.set_label("song", &a[1], Some("#34c759"));
    p.save_state();
    let track = p.lib.track(&a[0]).cloned().unwrap();
    assert!(p.history.as_ref().unwrap().add_play(&track, 5000.0, 120.0));
    let saved_graphs = || realhires::store::open_store(&Settings::default()).unwrap().stats().graph_bytes;
    let plot = realhires::analysis::Plot { freqs: vec![1.0; 900], db: vec![-60.0; 900], ..Default::default() };
    let checked = realhires::verdict::FileResult::new(&a[0], realhires::verdict::Verdict::NotHires);
    assert!(realhires::store::open_store(&Settings::default()).unwrap().put(&checked, "k", None, Some(&plot)));
    let graphs = saved_graphs();
    assert!(graphs > 0);
    let mood = realhires::moods::Mood { bpm: 101, energy: -14.0, key: "A".into(), mode: "major".into(), mood: "Happy".into(), seconds: 3.0, ..Default::default() };
    let (size, mtime) = realhires::store::stat(&a[1]).unwrap();
    realhires::moods::MoodStore::open(None).unwrap().put(&a[1], size, mtime, &mood).unwrap();
    p.libdata_flush();
    let root_a = music_a.to_string_lossy().into_owned();
    let file_a = ld::read(&root_a).expect("A wrote its library data").unwrap();
    assert_eq!(saved_graphs(), graphs, "2.65.1: the write only looks results up, their graphs stay");
    assert_eq!(file_a.liked, vec!["01 One.flac", "03 Three.flac"]);
    assert_eq!(file_a.plays.len(), 1);
    assert!(file_a.songs.iter().all(|s| s.size > 0 && s.fp.len() == 40), "{:?}", file_a.songs);
    let analysis_a = ld::read_analysis(&root_a).expect("and the analysis");
    assert!(analysis_a.tables.iter().any(|(t, rows)| t == "moods" && rows.len() == 1));
    let id_a = ld::Local::load(&data_a.join(ld::LOCAL_FILE)).computer;
    assert_eq!(file_a.computer, id_a);
    // nothing changed: the file is not written again
    let writes = p.libdata.writes;
    p.libdata_flush();
    assert_eq!(p.libdata.writes, writes);
    drop(p);

    // ---- computer B: the drive at another path; B disliked One and has its own "road"
    computer(&tmp, "b");
    let music_b = tmp.join("B").join("usb").join("Music");
    copy_dir(&music_a, &music_b);
    let b: Vec<String> = titles.iter().enumerate().map(|(i, t)| realhires::paths::abspath(&music_b.join(format!("{:02} {t}.flac", i + 1)).to_string_lossy())).collect();
    {
        let mut st = playerstate::PlayerState::default();
        st.set_disliked(&b[0], true);
        st.create_playlist("road", &[b[1].clone()], 2000.0);
        playerstate::save(&st, None).unwrap();
    }
    let mut p = player(&ctx, &music_b, 3);
    assert_eq!(p.libdata.found.len(), 1, "A's data was found");
    // the analysis came in at once
    assert_eq!(realhires::moods::MoodStore::open(None).unwrap().get(&b[1]).map(|m| m.bpm), Some(101));
    // until it is brought in, B never writes over A's file
    p.libdata_flush();
    let root_b = music_b.to_string_lossy().into_owned();
    assert_eq!(ld::read(&root_b).unwrap().unwrap().computer, id_a);
    let t = texts(&ctx, &mut p);
    assert!(t.iter().any(|s| s == "Data from another computer in Music"), "{t:?}");
    click_text(&ctx, &mut p, "Data from another computer in Music");
    assert!(p.libdata.window.is_some(), "a click opens the Library Data window");
    let t = texts(&ctx, &mut p);
    for s in [
        "Data from another computer",
        "•  1 liked song",
        "•  1 playlist",
        "•  1 play",
        "•  1 colour label",
        "1 song is liked on one computer and disliked on the other.",
        "Keep this computer's choice",
        "Take the other computer's choice",
        "Road",
        "(2 songs more)",
        "Merge them",
        "Bring Them In",
        "Not Now",
    ] {
        assert!(t.iter().any(|x| x == s), "{s:?} in the window: {t:?}");
    }
    click_text(&ctx, &mut p, "Bring Them In");
    assert!(p.libdata.window.is_none());
    assert!(p.libdata.found.is_empty());
    assert!(p.state.is_liked(&b[2]), "A's like came along");
    assert!(p.state.is_disliked(&b[0]), "B kept its own choice");
    let road = p.state.playlists.iter().find(|pl| pl.name == "road").unwrap();
    assert_eq!(road.songs, vec![b[1].clone(), b[0].clone(), b[2].clone()], "merged into B's playlist");
    assert_eq!(p.state.label_of("song", &b[1]), Some("#34c759"));
    assert_eq!(p.history.as_ref().unwrap().song_plays(&b[0]).0, 1, "A's play is in B's history");
    assert!(p.libdata.message.as_ref().is_some_and(|(m, _)| m.starts_with("Brought in: ")), "{:?}", p.libdata.message);
    // B writes the union now
    p.libdata_flush();
    let file_b = ld::read(&root_b).unwrap().unwrap();
    assert_ne!(file_b.computer, id_a);
    assert_eq!(file_b.library, file_a.library, "the library keeps its id");
    assert_eq!(file_b.plays.len(), 1);
    assert!(file_b.disliked.contains(&"01 One.flac".to_string()));
    drop(p);

    // ---- back on A, the drive under another letter: A's own data follows the folder
    computer(&tmp, "a");
    let music_c = tmp.join("C").join("Music");
    std::fs::create_dir_all(music_c.parent().unwrap()).unwrap();
    std::fs::rename(&music_a, &music_c).unwrap();
    let mut p = player(&ctx, &music_c, 3);
    let c: Vec<String> = a.iter().map(|x| x.replace(&*music_a.to_string_lossy(), &music_c.to_string_lossy())).collect();
    assert!(p.state.is_liked(&c[0]) && p.state.is_liked(&c[2]), "{:?}", p.state.liked);
    assert!(!p.state.is_liked(&a[0]));
    assert_eq!(p.state.playlists[0].songs, vec![c[0].clone(), c[2].clone()]);
    assert_eq!(p.history.as_ref().unwrap().song_plays(&c[0]).0, 1, "the history moved too");
    assert!(p.libdata.message.as_ref().is_some_and(|(m, _)| m.contains("its likes, playlists and history came along")));

    // ---- Export My Data, with a theme of A's own
    let theme_dir = realhires::themes::folder(None);
    std::fs::create_dir_all(&theme_dir).unwrap();
    std::fs::write(theme_dir.join("Dusk.json"), "{\"name\": \"Dusk\", \"dark\": true}\n").unwrap();
    let export = tmp.join("my data.json");
    p.export_my_data_to(export.clone());
    wait(&ctx, &mut p, "the export", |p| !p.libdata.exporting());
    let e = ld::read_export(&export).unwrap();
    assert_eq!(e.libraries[0].liked, vec!["01 One.flac", "03 Three.flac"]);
    assert!(e.files.iter().any(|(n, _)| n == "themes/Dusk.json"));
    assert!(e.files.iter().any(|(n, _)| n == "settings.json"));
    drop(p);

    // ---- a third computer imports it
    computer(&tmp, "d");
    let music_d = tmp.join("D").join("Music");
    copy_dir(&music_c, &music_d);
    let _ = std::fs::remove_dir_all(music_d.join(ld::DIR_NAME)); // only the export brings the data
    let d: Vec<String> = c.iter().map(|x| x.replace(&*music_c.to_string_lossy(), &music_d.to_string_lossy())).collect();
    let mut p = player(&ctx, &music_d, 3);
    assert!(p.libdata.found.is_empty());
    p.import_my_data_from(export.clone());
    wait(&ctx, &mut p, "the import", |p| p.libdata.window.is_some());
    let t = texts(&ctx, &mut p);
    for s in ["Import My Data", "•  2 liked songs", "•  1 playlist", "Import", "Cancel"] {
        assert!(t.iter().any(|x| x == s), "{s:?} in the window: {t:?}");
    }
    assert!(t.iter().any(|x| x.starts_with("Also bring in its EQ presets, themes, tabs and DSP components")), "{t:?}");
    click_text(&ctx, &mut p, "Import");
    assert!(p.libdata.window.is_none(), "Import closed the window");
    assert!(p.state.is_liked(&d[0]) && p.state.is_liked(&d[2]));
    assert_eq!(p.state.playlists.len(), 1);
    assert!(realhires::themes::folder(None).join("Dusk.json").is_file(), "the theme came along");
    assert_eq!(p.history.as_ref().unwrap().song_plays(&d[0]).0, 1);
    // a file that is not an export says so
    std::fs::write(tmp.join("other.json"), "{\"x\": 1}").unwrap();
    p.import_my_data_from(tmp.join("other.json"));
    wait(&ctx, &mut p, "the second import", |p| !p.libdata.importing());
    assert_eq!(p.libdata.message.as_ref().map(|(m, bad)| (m.as_str(), *bad)), Some((ld::NOT_LIBRARY_DATA, true)));
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.30 (issue #13 1bs, the user's report: moving the portable drive from Windows to a Mac
/// analysed the moods again and lost the likes and plays): with "Bring in another computer's
/// data by itself" (on by default) the other computer's likes and plays come in as soon as the
/// library is read, and the moods it analysed are taken in before the analysis starts, so none
/// is analysed again.
#[test]
fn library_data_comes_in_by_itself_and_moods_are_not_redone_230() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-libdata230-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let ctx = egui::Context::default();
    i18n::set_thread_language("English");

    // ---- computer A: a like, a play, and every song's mood
    computer(&tmp, "a");
    let music_a = tmp.join("A").join("Music");
    let titles = ["One", "Two", "Three"];
    let a: Vec<String> = titles.iter().enumerate().map(|(i, t)| song(&music_a, i, t)).collect();
    let mut p = player(&ctx, &music_a, 3);
    p.state.set_liked(&a[0], true);
    // (1bn) Network taken out of the sidebar on A
    p.set_layout(realhires::layout::Layout { sidebar_hidden: vec!["network".into()], ..Default::default() });
    assert_eq!(p.state.layout.sidebar_hidden, vec!["network".to_string()]);
    p.save_state();
    let track = p.lib.track(&a[0]).cloned().unwrap();
    assert!(p.history.as_ref().unwrap().add_play(&track, 5000.0, 120.0));
    let mood = realhires::moods::Mood { bpm: 101, energy: -14.0, key: "A".into(), mode: "major".into(), mood: "Happy".into(), seconds: 3.0, ..Default::default() };
    let store = realhires::moods::MoodStore::open(None).unwrap();
    for x in &a {
        let (size, mtime) = realhires::store::stat(x).unwrap();
        store.put(x, size, mtime, &mood).unwrap();
    }
    drop(store);
    p.libdata_flush();
    drop(p);

    // ---- computer B, with the moods analysed (the default) and the data brought in by itself
    computer(&tmp, "b");
    let music_b = tmp.join("B").join("usb").join("Music");
    copy_dir(&music_a, &music_b);
    let b: Vec<String> = titles.iter().enumerate().map(|(i, t)| realhires::paths::abspath(&music_b.join(format!("{:02} {t}.flac", i + 1)).to_string_lossy())).collect();
    let mut p = player_with(&ctx, &music_b, 3, |cfg| cfg.analyse_moods = true);
    wait(&ctx, &mut p, "the moods", |p| !p.moods_busy() && !p.libdata.checking());
    assert!(p.libdata.found.is_empty(), "brought in without asking");
    assert!(p.state.is_liked(&b[0]), "A's like came along");
    assert_eq!(p.history.as_ref().unwrap().song_plays(&b[0]).0, 1, "and its play");
    let said = p.libdata.message.clone().map(|m| m.0).unwrap_or_default();
    assert!(said.starts_with("Brought in: ") && said.contains("the layout of the sidebar and pages"), "{said:?}");
    // (1bn) B was on the default layout, so A's came along: no Network in the sidebar
    assert_eq!(p.state.layout.sidebar_hidden, vec!["network".to_string()], "A's layout came along");
    let store = realhires::moods::MoodStore::open(None).unwrap();
    for x in &b {
        assert_eq!(store.get(x).map(|m| m.bpm), Some(101), "{x}: A's mood, not analysed again");
        assert_eq!(p.moods.analysed.get(x).map(|m| m.bpm), Some(101), "{x}: and shown at once");
    }
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.50.1 (the user's report "Why is it reanalyzing songs when it already has on my windows pc,
/// same ssd"): a computer that has the songs' moods by an older analysis takes in the drive's
/// newer ones instead of analysing every song again, and what it then writes to the drive holds
/// them too.  A drive that was at another computer while the app stayed open is read before it
/// is written.
#[test]
fn newer_moods_on_the_drive_replace_older_ones_2501() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-libdata2501-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let ctx = egui::Context::default();
    i18n::set_thread_language("English");
    let store = || realhires::moods::MoodStore::open(None).unwrap();
    let put = |paths: &[String], bpm: i64| {
        let store = store();
        for x in paths {
            let (size, mtime) = realhires::store::stat(x).unwrap();
            store.put(x, size, mtime, &realhires::moods::Mood { bpm, mood: "Happy".into(), ..Default::default() }).unwrap();
        }
    };
    let set_version = |version: i64| {
        let lib = musiclib::Library::open(None).unwrap();
        lib.connection().execute("UPDATE moods SET version = ?1", [version]).unwrap();
    };
    // (song, version) of the moods in a drive's file
    let versions = |a: &ld::Analysis| -> Vec<(String, i64)> {
        let rows = &a.tables.iter().find(|(t, _)| t == "moods").unwrap().1;
        let of = |row: &[(String, realhires::json::Value)], c: &str| row.iter().find(|(n, _)| n == c).unwrap().1.clone();
        rows.iter().map(|r| (of(r, "path").as_str().unwrap().to_string(), of(r, "version").as_i64().unwrap())).collect()
    };
    let now = realhires::moods::ANALYSER_VERSION;

    // ---- the PC has analysed both songs
    computer(&tmp, "pc");
    let music_pc = tmp.join("PC").join("Music");
    let titles = ["One", "Two"];
    let pc: Vec<String> = titles.iter().enumerate().map(|(i, t)| song(&music_pc, i, t)).collect();
    let mut p = player(&ctx, &music_pc, 2);
    put(&pc, 101);
    p.libdata_flush();
    drop(p);

    // ---- the Mac has both by the analysis before
    computer(&tmp, "mac");
    let music = tmp.join("Mac").join("Music");
    copy_dir(&music_pc, &music);
    let root = music.to_string_lossy().into_owned();
    let from_pc = ld::read_analysis(&root).unwrap();
    let mac: Vec<String> = titles.iter().enumerate().map(|(i, t)| realhires::paths::abspath(&music.join(format!("{:02} {t}.flac", i + 1)).to_string_lossy())).collect();
    put(&mac, 55);
    set_version(now - 1);
    let mut p = player_with(&ctx, &music, 2, |cfg| cfg.analyse_moods = true);
    wait(&ctx, &mut p, "the moods", |p| !p.moods_busy() && !p.libdata.checking() && !p.libdata.writing());
    for x in &mac {
        assert_eq!(store().get(x).map(|m| m.bpm), Some(101), "{x}: the PC's mood, not analysed again");
        assert_eq!(p.moods.analysed.get(x).map(|m| m.bpm), Some(101), "{x}: and shown at once");
    }
    p.libdata_flush();
    let from_mac = ld::read_analysis(&root).unwrap();
    assert_ne!(from_mac.computer, from_pc.computer, "the Mac wrote its own");
    assert_eq!(versions(&from_mac), [("01 One.flac".to_string(), now), ("02 Two.flac".to_string(), now)]);

    // ---- the app stays open while the drive is at the PC, whose app is newer by then
    let mut later = from_pc.clone();
    later.written += 1000.0;
    let rows = &mut later.tables.iter_mut().find(|(t, _)| t == "moods").unwrap().1;
    for (column, value) in rows[1].iter_mut() {
        match column.as_str() {
            "version" => *value = realhires::json::Value::Int(now + 1),
            "bpm" => *value = realhires::json::Value::Int(150),
            _ => {}
        }
    }
    ld::write_analysis(&root, &later).unwrap();
    put(&mac[..1], 77); // something new here to write
    p.libdata_flush();
    assert_eq!(ld::read_analysis(&root).unwrap(), later, "the PC's file is not written over unread");
    wait(&ctx, &mut p, "the PC's analysis", |p| !p.moods_busy() && !p.libdata.checking() && !p.libdata.writing());
    assert_eq!(store().get(&mac[1]).map(|m| m.bpm), Some(150), "the newer row came in and is not analysed again");
    assert_eq!(store().get(&mac[0]).map(|m| m.bpm), Some(77), "a row as good as this computer's does not");
    p.libdata_flush();
    let last = ld::read_analysis(&root).unwrap();
    assert_eq!(last.computer, from_mac.computer);
    assert_eq!(versions(&last), [("01 One.flac".to_string(), now), ("02 Two.flac".to_string(), now + 1)], "nothing newer is lost on the drive");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.50.3 (the user's report "Mac is rescanning the entire library for moods and such"): the PC's
/// app stays open while the drive is at the Mac, whose older app writes its own analysis over the
/// PC's.  Back at the PC nothing has changed there, but its analysis goes to the drive again, so
/// the Mac finds it; a file of the Mac's that lacks nothing is left alone.
#[test]
fn an_app_left_open_puts_its_analysis_back_on_the_drive_2503() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-libdata2503-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let ctx = egui::Context::default();
    i18n::set_thread_language("English");
    computer(&tmp, "pc");
    let music = tmp.join("Drive").join("Music");
    let songs: Vec<String> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&music, i, t)).collect();
    let root = music.to_string_lossy().into_owned();
    let mut p = player(&ctx, &music, 2);
    let store = realhires::moods::MoodStore::open(None).unwrap();
    for x in &songs {
        let (size, mtime) = realhires::store::stat(x).unwrap();
        store.put(x, size, mtime, &realhires::moods::Mood { bpm: 101, ..Default::default() }).unwrap();
    }
    p.libdata_flush();
    let from_pc = ld::read_analysis(&root).unwrap();
    // what the Mac leaves there: the PC's rows as `change` makes them
    let from_mac = |minutes: f64, change: &dyn Fn(&mut Vec<Vec<(String, realhires::json::Value)>>)| {
        let mut a = from_pc.clone();
        a.computer = "the Mac's id".into();
        a.written += 60.0 * minutes;
        change(&mut a.tables.iter_mut().find(|(t, _)| t == "moods").unwrap().1);
        ld::write_analysis(&root, &a).unwrap();
        a
    };
    let older = |rows: &mut Vec<Vec<(String, realhires::json::Value)>>| {
        for (column, value) in rows.iter_mut().flatten() {
            if column == "version" {
                *value = realhires::json::Value::Int(realhires::moods::ANALYSER_VERSION - 1);
            }
        }
    };
    let first = |rows: &mut Vec<Vec<(String, realhires::json::Value)>>| rows.truncate(1);
    for (minutes, change) in [(1.0, &older as &dyn Fn(&mut Vec<_>)), (2.0, &first)] {
        from_mac(minutes, change);
        p.libdata_flush(); // the Mac's is read first ...
        wait(&ctx, &mut p, "the Mac's analysis", |p| !p.libdata.checking() && !p.libdata.writing());
        p.libdata_flush(); // ... and the PC's written again
        let there = ld::read_analysis(&root).unwrap();
        assert_eq!((&there.computer, &there.tables), (&from_pc.computer, &from_pc.tables), "after {minutes} min");
    }
    let same = from_mac(3.0, &|_| {});
    p.libdata_flush();
    wait(&ctx, &mut p, "the Mac's analysis", |p| !p.libdata.checking() && !p.libdata.writing());
    p.libdata_flush();
    assert_eq!(ld::read_analysis(&root).unwrap(), same, "it holds all the PC has: two computers do not write in turns");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
