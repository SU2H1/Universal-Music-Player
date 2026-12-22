//! 2.6 item 1e in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Properties has tabs in the player's own look (Song
//! info, Cover, File, Lyrics) with OK and Cancel, Previous and Next keep the tab, the song's
//! own equalizer (the player's, Off or a preset) reaches the audio engine, the Cover tab
//! converts the embedded cover, the File tab shows the song's facts with Proprietor,
//! Distributor and Copyright, the Lyrics tab holds the lyrics items, and a song's menu no
//! longer has the items that moved into Properties.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::editinfo::PropTab;
use crate::player::{Page, Player};
use realhires::tr;

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// A tagged song of the album "Harbour" (`extra`: more tags, "key=value").
fn song(dir: &std::path::Path, n: usize, title: &str, extra: &[&str]) -> String {
    let d = dir.join("Harbour");
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=6", 300 + 40 * n);
    let mut meta = vec![format!("title={title}"), "artist=Pier".into(), "album=Harbour".into(), format!("track={}", n + 1), "genre=Ambient".into()];
    meta.extend(extra.iter().map(|s| s.to_string()));
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// A 900 × 900 PNG picture, made by FFmpeg.
fn picture(tmp: &std::path::Path) -> Vec<u8> {
    let out = tmp.join("cover.png");
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=900x900:rate=1", "-frames:v", "1"];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).arg(&out).status().unwrap().success());
    let data = std::fs::read(&out).unwrap();
    std::fs::remove_file(&out).unwrap();
    data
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

/// One frame: the texts drawn and where.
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

fn press(ctx: &egui::Context, p: &mut Player, at: Pos2, button: PointerButton) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed: false, modifiers: Default::default() }]);
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    press(ctx, p, at, PointerButton::Primary);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// The Properties window's place on the screen.
fn window(ctx: &egui::Context) -> Rect {
    ctx.memory(|m| m.area_rect(egui::Id::new(crate::editinfo::WINDOW_ID))).expect("the Properties window")
}

/// The texts drawn inside the Properties window.
fn in_window(ctx: &egui::Context, texts: &[(String, Rect)]) -> Vec<String> {
    let w = window(ctx);
    texts.iter().filter(|(_, r)| w.contains_rect(*r)).map(|(t, _)| t.clone()).collect()
}

/// Where `text` was drawn inside the Properties window (the last one drawn).
fn at_in_window(ctx: &egui::Context, texts: &[(String, Rect)], text: &str) -> Pos2 {
    let w = window(ctx);
    let found = texts.iter().rev().find(|(t, r)| t == text && w.contains_rect(*r)).map(|(_, r)| r.center());
    found.unwrap_or_else(|| panic!("no {text:?} in Properties: {:?}", in_window(ctx, texts)))
}

/// Right-clicks the song `title` on All Songs: the texts of its menu (after the page's).
fn song_menu(ctx: &egui::Context, p: &mut Player, title: &str) -> Vec<(String, Rect)> {
    p.go(Page::AllSongs);
    let before = settle(ctx, p);
    let row = before.iter().rev().find(|(t, r)| t == title && r.left() > 200.0).map(|(_, r)| r.center()).expect("the song's row");
    press(ctx, p, row, PointerButton::Secondary);
    let after = settle(ctx, p);
    let n = before.len().min(after.len());
    let first_new = (0..n).find(|&i| before[i].0 != after[i].0).unwrap_or(n);
    after[first_new..].to_vec()
}

/// Waits until a button of the tab shown is drawn in the same place twice (the window
/// grows to what the tab read in a thread), and clicks it.
fn tab_button(ctx: &egui::Context, p: &mut Player, item: &str) {
    let t0 = Instant::now();
    let mut last = None;
    loop {
        run(ctx, p, vec![]);
        let at = p.prop_view.as_ref().and_then(|v| v.buttons.iter().find(|(t, _)| *t == item).map(|(_, r)| r.center()));
        if at.is_some() && at == last {
            click(ctx, p, at.unwrap());
            return;
        }
        last = at;
        assert!(t0.elapsed() < Duration::from_secs(20), "no {item} on the tab");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn properties_26_tabs_equalizer_cover_file_and_lyrics() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-properties26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let rights = ["copyright=℗ 2026 Harbour Sounds", "organization=Pier Distribution", "town=Mira"];
    let first = song(&music, 0, "First", &rights);
    let second = song(&music, 1, "Second", &[]);
    realhires::tagedit::write_cover(&first, Some(&picture(&tmp))).expect("a cover in the first song");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 2 && !p.library_updating());

    // ---- a song's menu: the items that moved into Properties are gone, Properties… stays
    let menu = song_menu(&ctx, &mut p, "First");
    let items: Vec<&str> = menu.iter().map(|(t, _)| t.as_str()).collect();
    for moved in ["Get lyrics…", "Paste Lyrics…", "Edit Lyrics…", "Acquire Metadata…", "Change Cover…", "Search Cover Online", "Tag Tools…", "Show in folder"] {
        assert!(!items.contains(&moved), "{moved} is still in the menu: {items:?}");
    }
    for kept in ["Mark as Instrumental", "Properties…", "Check its quality"] {
        assert!(items.contains(&kept), "no {kept} in the menu: {items:?}");
    }
    let props = menu.iter().rev().find(|(t, _)| t == "Properties…").unwrap().1.center();
    click(&ctx, &mut p, props);
    run_until(&ctx, &mut p, "Properties", |p| p.edit_info.as_ref().is_some_and(|e| e.editing()));

    // ---- Song info: the tabs, OK and Cancel, the fields, and the song's own equalizer
    let texts = settle(&ctx, &mut p);
    let shown = in_window(&ctx, &texts);
    for t in ["Song info", "Cover", "File", "Lyrics", "OK", "Cancel", "Previous", "Next", "Acquire Metadata…", "Tag Tools…", "Equalizer", "The player's equalizer"] {
        assert!(shown.iter().any(|s| s == t), "no {t} in Properties: {shown:?}");
    }
    assert!(!shown.iter().any(|s| s == "Save"), "OK replaced Save");
    // 2.39.1: a field's name and its Search button stand on the field's own line, also where a
    // hint or a checkbox is under the field (Genre, Release date, Track, Disc)
    let e = p.edit_info.as_ref().unwrap();
    for (i, f) in realhires::tagedit::FIELDS.iter().enumerate() {
        let ((name, field), search) = (e.field_rects[i], e.search_rects[i]);
        assert!(name.right() < field.left(), "{f}: {name:?} {field:?}");
        assert!((name.center().y - field.center().y).abs() <= 1.0, "{f}: its name is beside its field: {name:?} {field:?}");
        assert!((search.center().y - field.center().y).abs() <= 1.0, "{f}: so is its Search button: {search:?} {field:?}");
    }
    assert_eq!(p.edit_info.as_ref().unwrap().tab, PropTab::Info);
    assert_eq!(p.state.song_eq_of(&first), "");
    assert!(p.engine.song_eq_of(&first).is_none(), "the player's equalizer");
    click(&ctx, &mut p, at_in_window(&ctx, &texts, "The player's equalizer"));
    let texts = settle(&ctx, &mut p);
    let bass = texts.iter().rev().find(|(t, _)| t == "Bass Boost").map(|(_, r)| r.center()).expect("the presets in the menu");
    click(&ctx, &mut p, bass);
    assert_eq!(p.state.song_eq_of(&first), "builtin:Bass Boost");
    match p.engine.song_eq_of(&first) {
        Some(Some(eq)) => assert_eq!(eq.gains, realhires::eq::PRESETS[1].1, "the preset's own gains"),
        other => panic!("the engine has no preset for the song: {other:?}"),
    }
    assert!(p.engine.song_eq_of(&second).is_none(), "only this song");
    let texts = settle(&ctx, &mut p);
    assert!(in_window(&ctx, &texts).iter().any(|s| s == "Bass Boost"), "the choice is shown");
    // Off: the song plays without any equalizer; the player's again forgets the choice
    assert!(p.state.set_song_eq(std::slice::from_ref(&first), "off"));
    p.sync_song_eq();
    assert!(matches!(p.engine.song_eq_of(&first), Some(None)));
    assert!(p.state.set_song_eq(std::slice::from_ref(&first), ""));
    p.sync_song_eq();
    assert!(p.engine.song_eq_of(&first).is_none() && p.state.song_eq.is_empty());
    assert!(p.state.set_song_eq(std::slice::from_ref(&first), "builtin:Bass Boost"));
    p.sync_song_eq();

    // ---- File: the facts, Proprietor, Distributor and Copyright, and the quality
    click(&ctx, &mut p, at_in_window(&ctx, &texts, "File"));
    assert_eq!(p.edit_info.as_ref().unwrap().tab, PropTab::File);
    run_until(&ctx, &mut p, "the song's tags", |p| p.prop_view.as_ref().is_some_and(|v| v.tags.is_some()));
    let texts = settle(&ctx, &mut p);
    let shown = in_window(&ctx, &texts);
    for t in [first.as_str(), "Show in folder", "FLAC (lossless)", "Mono", "Play count", "Never", "Proprietor", "Mira", "Distributor", "Pier Distribution", "Copyright", "℗ 2026 Harbour Sounds", "Quality check", "Not checked yet", "Check Quality"] {
        assert!(shown.iter().any(|s| s == t), "no {t:?} on the File tab: {shown:?}");
    }
    let tab = p.edit_info.as_ref().unwrap().tab;
    // Next: the next song of the list, on the same tab, with its own (empty) rows
    let next = p.edit_info.as_ref().unwrap().step_rects[1].expect("Next").center();
    click(&ctx, &mut p, next);
    run_until(&ctx, &mut p, "the next song", |p| p.edit_info.as_ref().is_some_and(|e| e.paths == [second.clone()] && e.editing()));
    assert_eq!(p.edit_info.as_ref().unwrap().tab, tab, "the same tab");
    run_until(&ctx, &mut p, "its tags", |p| p.prop_view.as_ref().is_some_and(|v| v.paths == [second.clone()] && v.tags.is_some()));
    let shown = in_window(&ctx, &settle(&ctx, &mut p));
    assert!(!shown.iter().any(|s| s == "Pier Distribution" || s == "Mira"), "{shown:?}");
    let prev = p.edit_info.as_ref().unwrap().step_rects[0].expect("Previous").center();
    click(&ctx, &mut p, prev);
    run_until(&ctx, &mut p, "the first song again", |p| p.edit_info.as_ref().is_some_and(|e| e.paths == [first.clone()] && e.editing()));

    // ---- Cover: the Cover window's content; Convert… re-saves the cover as a 600-pixel JPEG
    p.edit_info.as_mut().unwrap().tab = PropTab::Cover;
    run_until(&ctx, &mut p, "the cover", |p| {
        p.prop_view.as_ref().and_then(|v| v.cover.as_ref()).is_some_and(|c| c.idle() && c.convert_button.is_some())
    });
    let shown = in_window(&ctx, &settle(&ctx, &mut p));
    for t in ["Change cover…", "Search Cover Online", "Convert…", "Remove cover"] {
        assert!(shown.iter().any(|s| s == t), "no {t} on the Cover tab: {shown:?}");
    }
    assert!(!shown.iter().any(|s| s == "Close" || s == "Show album"), "only the window has those: {shown:?}");
    let convert = p.prop_view.as_ref().unwrap().cover.as_ref().unwrap().convert_button.unwrap().center();
    click(&ctx, &mut p, convert);
    let texts = settle(&ctx, &mut p);
    let shown = in_window(&ctx, &texts);
    assert!(shown.iter().any(|s| s == "Convert the cover") && shown.iter().any(|s| s == "JPEG"), "{shown:?}");
    click(&ctx, &mut p, at_in_window(&ctx, &texts, "Convert"));
    run_until(&ctx, &mut p, "the converted cover", |p| {
        p.prop_view.as_ref().and_then(|v| v.cover.as_ref()).is_some_and(|c| c.idle())
            && realhires::covers::cover_source(std::slice::from_ref(&first)).is_some_and(|s| s.format == "JPEG")
    });
    for song in [&first, &second] {
        let c = realhires::covers::cover_source(std::slice::from_ref(song)).expect("a cover");
        assert_eq!((c.kind, c.format, c.width, c.height), ("embedded", "JPEG", 600, 600), "{song}");
    }

    // ---- Lyrics: none yet; Mark as Instrumental from the tab
    p.edit_info.as_mut().unwrap().tab = PropTab::Lyrics;
    run_until(&ctx, &mut p, "the lyrics", |p| p.prop_view.as_ref().is_some_and(|v| v.lyrics.is_some()));
    let shown = in_window(&ctx, &settle(&ctx, &mut p));
    for t in ["No lyrics", "This song has no lyrics yet.", "Get lyrics…", "Paste Lyrics…", "Edit Lyrics…", "Mark as Instrumental"] {
        assert!(shown.iter().any(|s| s == t), "no {t} on the Lyrics tab: {shown:?}");
    }
    tab_button(&ctx, &mut p, "Mark as Instrumental");
    let lrc = realhires::lyrics::sidecar(&first, ".lrc");
    assert_eq!(std::fs::read_to_string(&lrc).unwrap().trim(), realhires::lyrics::INSTRUMENTAL_LRC);
    run_until(&ctx, &mut p, "the lyrics read again", |p| {
        p.prop_view.as_ref().and_then(|v| v.lyrics.as_ref()).is_some_and(|(_, rows)| rows[0].1.is_some())
    });
    let shown = in_window(&ctx, &settle(&ctx, &mut p));
    assert!(shown.iter().any(|s| s == "Marked as instrumental: the song has no words."), "{shown:?}");

    // ---- Cancel closes Properties and its tabs' view; the song keeps its equalizer
    let texts = settle(&ctx, &mut p);
    click(&ctx, &mut p, at_in_window(&ctx, &texts, "Cancel"));
    settle(&ctx, &mut p);
    assert!(p.edit_info.is_none() && p.prop_view.is_none());
    assert_eq!(p.state.song_eq_of(&first), "builtin:Bass Boost");
    let saved = realhires::playerstate::load(None);
    assert_eq!(saved.song_eq_of(&first), "builtin:Bass Boost", "kept in player.json");

    // the tabs in Japanese
    realhires::i18n::set_thread_language("ja");
    assert!(PropTab::ALL.iter().all(|(_, l)| realhires::i18n::tr(l) != *l), "every tab has its Japanese name");
    assert_ne!(tr!("The player's equalizer"), "The player's equalizer");
    realhires::i18n::set_thread_language("");

    p.engine.stop();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
