//! 2.6 item 1o in the egui player (the tests; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: artists, album artists and albums are renamed and
//! merged, several at once, and composers get the rest of the genres' tools.
//!
//! An artist renamed from its page changes in the artist and album artist fields of every
//! song that names it, and only that artist in a duet; the page follows the new name.  On
//! the Artists page cards are chosen with Ctrl/Cmd-click and merged with Merge… (an artist a
//! field would name twice is kept once).  On the Albums page an album dragged onto another
//! merges them: the dialog is filled in with the target's title, the question offers to
//! number the discs on because the track numbers clash (ticked), and the songs become one
//! album of two discs; Rename Album… renames it and its page follows.  On the Composers page
//! a composer dragged onto another merges them, and Merge into… lists the other composers.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{ConfirmAction, NameAction, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// (file, title, artist, album artist, album, disc, track, composer); "" = no tag.
const SONGS: [(&str, &str, &str, &str, &str, &str, &str, &str); 7] = [
    ("a", "Telepatia", "Kali Uchis", "", "Sin Miedo", "", "1", ""),
    ("b", "After the Storm", "Kali Uchis", "Kali Uchis", "Isolation", "", "1", ""),
    ("c", "Duet", "Daft Punk feat. Kali Uchis", "Daft Punk", "Duets", "", "1", ""),
    ("d", "Opening", "Band", "", "Live (Disc 1)", "1", "1", "J.S. Bach"),
    ("e", "Middle", "Band", "", "Live (Disc 1)", "1", "2", "J.S. Bach"),
    ("f", "Encore", "Band", "", "Live (Disc 2)", "1", "1", "Bach"),
    ("g", "Robot", "Daft Punk", "", "Discovery", "", "1", "Bach"),
];

fn song(dir: &std::path::Path, n: usize, s: (&str, &str, &str, &str, &str, &str, &str, &str)) -> String {
    let (file, title, artist, album_artist, album, disc, track, composer) = s;
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{file}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 300 + 40 * n);
    let mut meta = vec![format!("title={title}"), format!("artist={artist}"), format!("album={album}"), format!("track={track}")];
    for (k, v) in [("album_artist", album_artist), ("disc", disc), ("composer", composer)] {
        if !v.is_empty() {
            meta.push(format!("{k}={v}"));
        }
    }
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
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

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Frames until the cards stand still, then every text of the last one.
fn still(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    let mut last = vec![];
    for _ in 0..200 {
        let t = run(ctx, p, vec![]);
        let now: Vec<Rect> = p.genre_drag.cards.iter().map(|c| c.1).collect();
        if now == last && !now.is_empty() {
            return t;
        }
        last = now;
    }
    panic!("the grid never stood still");
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, true)]);
    run(ctx, p, vec![button(at, false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
}

fn command_click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let m = egui::Modifiers::COMMAND;
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        let e = Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: m };
        run(ctx, p, vec![Event::ModifiersChanged(m), e]);
    }
    run(ctx, p, vec![Event::ModifiersChanged(egui::Modifiers::NONE), Event::PointerMoved(pos2(5.0, H - 5.0))]);
}

/// The middle of a card's cover as drawn last (its name: the group's, or an album's key).
fn card(p: &Player, name: &str) -> Pos2 {
    let c = p.genre_drag.cards.iter().find(|c| c.0 == name).unwrap_or_else(|| panic!("no card of {name:?} on the screen"));
    Rect::from_min_size(c.1.min, vec2(c.1.width(), c.1.width())).intersect(p.genre_drag.view).center()
}

/// Press on `from`, move to `to` in steps with the button held, and let go there.
fn drag_drop(ctx: &egui::Context, p: &mut Player, from: Pos2, to: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(from)]);
    run(ctx, p, vec![button(from, true)]);
    for k in 1..=6 {
        run(ctx, p, vec![Event::PointerMoved(from.lerp(to, k as f32 / 6.0))]);
    }
    run(ctx, p, vec![button(to, false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
    run(ctx, p, vec![]);
}

fn text_at(t: &[(String, Rect)], s: &str) -> Pos2 {
    t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("{s:?} is not shown")).1.center()
}

/// The question's text, Change pressed, and the files written.
fn change(ctx: &egui::Context, p: &mut Player) -> String {
    let question = match &p.confirm {
        Some(ConfirmAction::RetagItems { text, .. }) | Some(ConfirmAction::RetagGroup { text, .. }) => text.clone(),
        other => panic!("no question: {other:?}"),
    };
    run(ctx, p, vec![]); // (a window is measured in its first frame)
    let t = run(ctx, p, vec![]);
    click(ctx, p, text_at(&t, "Change"));
    run_until(ctx, p, "the files written", |p| p.tag_job.as_ref().is_some_and(|j| j.done()) && !p.library_updating());
    assert!(p.tag_job.as_ref().unwrap().outcomes.as_ref().unwrap().iter().all(|o| o.ok), "every file written");
    p.tag_job = None;
    run(ctx, p, vec![]);
    question
}

fn tag(path: &str, key: &str) -> String {
    let tags = realhires::probe::probe(path).unwrap().tags;
    tags.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default()
}

#[test]
fn renaming_26_artists_albums_and_composers_renamed_and_merged() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-renaming26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    let f = |name: &str| files[SONGS.iter().position(|s| s.0 == name).unwrap()].clone();
    let ctx = egui::Context::default();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == SONGS.len() && !p.library_updating());

    // ---- an artist renamed from its page: both fields, only that artist of a duet; the page follows
    p.go(Page::Group("artists", "Kali Uchis".into()));
    run(&ctx, &mut p, vec![]);
    p.ask_rename_group("artists", "Kali Uchis");
    assert_eq!(p.name_dialog.as_ref().unwrap().text, "Kali Uchis");
    // 2.6.1 (1az): it lists the other artists to pick from, as Rename composer does
    let choices = p.name_dialog.as_ref().unwrap().choices.clone();
    assert!(choices.contains(&"Daft Punk".to_string()) && choices.contains(&"Band".to_string()), "{choices:?}");
    assert!(!choices.contains(&"Kali Uchis".to_string()), "not itself: {choices:?}");
    assert!(p.apply_name(NameAction::RenameGroup("artists", "Kali Uchis".into()), " ").is_err(), "an empty name is refused");
    p.name_dialog = None;
    p.apply_name(NameAction::RenameGroup("artists", "Kali Uchis".into()), "Kali").unwrap();
    let q = change(&ctx, &mut p);
    assert!(q.starts_with("Rename the artist “Kali Uchis” to “Kali”? Where the artist or album artist of 3 songs names it"), "{q}");
    assert_eq!((tag(&f("a"), "artist"), tag(&f("b"), "album_artist")), ("Kali".into(), "Kali".into()));
    assert_eq!((tag(&f("c"), "artist"), tag(&f("c"), "album_artist")), ("Daft Punk feat. Kali".into(), "Daft Punk".into()));
    assert_eq!(p.page, Page::Group("artists", "Kali".into()), "the page follows the new name");
    assert!(p.lib.find_group("artists", "Kali Uchis").is_none());

    // ---- the Artists page: Ctrl/Cmd-click two cards, Merge…; the duet names Daft Punk once
    p.go(Page::Artists);
    let t = still(&ctx, &mut p);
    assert!(t.iter().any(|(s, _)| s == "Drag an artist onto another to merge them."), "the page says cards can be dragged");
    assert!(t.iter().any(|(s, _)| s.contains("Press Select or") && s.contains("-click artists to merge or rename them")));
    let (kali, daft) = (card(&p, "Kali"), card(&p, "Daft Punk"));
    command_click(&ctx, &mut p, kali);
    command_click(&ctx, &mut p, daft);
    assert_eq!(p.group_selected, vec!["Kali".to_string(), "Daft Punk".to_string()]);
    let t = run(&ctx, &mut p, vec![]);
    click(&ctx, &mut p, text_at(&t, "Merge…"));
    let d = p.name_dialog.as_ref().expect("the merge dialog");
    assert_eq!(d.title, "Merge 2 artists");
    assert_eq!(d.choices, vec!["Kali".to_string(), "Daft Punk".to_string()], "the biggest first");
    p.name_dialog = None;
    p.apply_name(NameAction::MergeGroups("artists", vec!["Kali".into(), "Daft Punk".into()]), "Daft Punk").unwrap();
    let q = change(&ctx, &mut p);
    assert!(q.starts_with("Merge 2 artists (“Kali”, “Daft Punk”) into “Daft Punk”?"), "{q}");
    assert_eq!(tag(&f("c"), "artist"), "Daft Punk", "kept once");
    assert_eq!((tag(&f("a"), "artist"), tag(&f("b"), "artist")), ("Daft Punk".into(), "Daft Punk".into()));
    assert!(p.group_selected.is_empty() && !p.group_select_mode, "the selection ends with the merge");

    // ---- the Albums page: Disc 2 dragged onto Disc 1; their track numbers clash
    p.go(Page::Albums);
    let t = still(&ctx, &mut p);
    assert!(t.iter().any(|(s, _)| s == "Drag an album onto another to merge them."));
    let key = |title: &str| p.lib.albums.iter().find(|a| a.title == title).unwrap().key.clone();
    let (one, two) = (key("Live (Disc 1)"), key("Live (Disc 2)"));
    let (from, to) = (card(&p, &two), card(&p, &one));
    drag_drop(&ctx, &mut p, from, to);
    let d = p.name_dialog.as_ref().expect("the merge dialog after the drop");
    assert_eq!(d.text, "Live (Disc 1)", "filled in with the album dropped onto");
    run(&ctx, &mut p, vec![]);
    let t = run(&ctx, &mut p, vec![]);
    click(&ctx, &mut p, text_at(&t, "OK"));
    match &p.confirm {
        Some(ConfirmAction::RetagItems { renumbered: Some((true, _)), text, .. }) => {
            assert!(text.starts_with("Merge 2 albums (“Live (Disc 1)”, “Live (Disc 2)”) into “Live (Disc 1)” by Band?"), "{text}");
        }
        other => panic!("the question offers to number the discs on, ticked: {other:?}"),
    }
    run(&ctx, &mut p, vec![]);
    let t = run(&ctx, &mut p, vec![]);
    assert!(t.iter().any(|(s, _)| s.starts_with("Number the discs 1, 2")), "the checkbox is shown");
    change(&ctx, &mut p);
    assert_eq!(tag(&f("f"), "album"), "Live (Disc 1)");
    let disc = |p: &Player, x: &str| p.lib.track(&f(x)).unwrap().disc;
    assert_eq!((disc(&p, "d"), disc(&p, "e"), disc(&p, "f")), (1, 1, 2), "Disc 2's song is on disc 2");
    let merged = p.lib.albums.iter().find(|a| a.key == one).expect("one album");
    assert_eq!(merged.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Opening", "Middle", "Encore"]);
    assert!(!p.lib.album_index.contains_key(&two));

    // ---- Rename Album… (2.28: only Rename… of the Albums page while choosing albums asks
    // it; the album menu has Album Properties… instead): the page follows the new key
    p.go(Page::Album(one.clone()));
    run(&ctx, &mut p, vec![]);
    p.ask_rename_album(&one);
    assert_eq!(p.name_dialog.as_ref().unwrap().text, "Live (Disc 1)");
    p.name_dialog = None;
    p.apply_name(NameAction::RenameGroup("albums", one.clone()), "Live").unwrap();
    let q = change(&ctx, &mut p);
    assert!(q.starts_with("Rename the album “Live (Disc 1)” to “Live”? The album of 3 songs changes."), "{q}");
    assert_eq!(p.page, Page::Album(crate::renaming::album_key_of("Live", "Band")));
    assert_eq!(p.lib.albums.iter().find(|a| a.title == "Live").unwrap().tracks.len(), 3);

    // ---- 2.28 (Rename Album… left the album menu): Album Properties… renames the album, and
    // its open page follows it, also into another album of the same name (merged)
    let save_album = |ctx: &egui::Context, p: &mut Player, key: &str, title: &str| {
        let album = p.lib.albums.iter().find(|a| a.key == key).unwrap().clone();
        p.go(Page::Album(key.to_string()));
        run(ctx, p, vec![]);
        p.edit_album_info(&album);
        run_until(ctx, p, "the tags", |p| !p.edit_info.as_ref().unwrap().reading());
        let cfg = p.scanner.cfg.clone();
        let w = p.edit_info.as_mut().unwrap();
        w.set("album", title);
        assert!(w.save(ctx, &cfg));
        run_until(ctx, p, "saving the album", |p| p.edit_info.is_none());
    };
    let live = crate::renaming::album_key_of("Live", "Band");
    save_album(&ctx, &mut p, &live, "Live at Home");
    let home = crate::renaming::album_key_of("Live at Home", "Band");
    run_until(&ctx, &mut p, "the page following the album", |p| p.page == Page::Album(home.clone()) && !p.library_updating());
    assert_eq!(p.lib.albums.iter().find(|a| a.key == home).unwrap().tracks.len(), 3);
    assert_eq!(tag(&f("f"), "album"), "Live at Home");
    let discovery = crate::renaming::album_key_of("Discovery", "Daft Punk");
    save_album(&ctx, &mut p, &discovery, "Duets");
    let duets = crate::renaming::album_key_of("Duets", "Daft Punk");
    run_until(&ctx, &mut p, "the page following into the other album", |p| {
        p.page == Page::Album(duets.clone()) && !p.library_updating()
    });
    let merged = p.lib.albums.iter().find(|a| a.key == duets).unwrap();
    assert_eq!(merged.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Duet", "Robot"]);
    assert!(!p.lib.album_index.contains_key(&discovery));

    // ---- composers: Merge into… lists the others; a composer dragged onto another merges them
    p.ask_merge_groups("composers", vec!["Bach".into()]);
    let d = p.name_dialog.as_ref().expect("Merge into…");
    assert!(d.prompt.starts_with("Merge the composer “Bach” into which composer?"), "{}", d.prompt);
    assert!(d.choices.contains(&"J.S. Bach".to_string()) && !d.choices.contains(&"Bach".to_string()));
    p.name_dialog = None;
    p.go(Page::Composers);
    let t = still(&ctx, &mut p);
    assert!(t.iter().any(|(s, _)| s == "Drag a composer onto another to merge them."));
    let (from, to) = (card(&p, "Bach"), card(&p, "J.S. Bach"));
    drag_drop(&ctx, &mut p, from, to);
    assert_eq!(p.name_dialog.as_ref().expect("the merge dialog").text, "J.S. Bach");
    run(&ctx, &mut p, vec![]);
    let t = run(&ctx, &mut p, vec![]);
    click(&ctx, &mut p, text_at(&t, "OK"));
    let q = change(&ctx, &mut p);
    assert!(q.starts_with("Merge 2 composers (“Bach”, “J.S. Bach”) into “J.S. Bach”? The composer of 2 songs becomes “J.S. Bach”."), "{q}");
    assert_eq!((tag(&f("f"), "composer"), tag(&f("g"), "composer")), ("J.S. Bach".into(), "J.S. Bach".into()));

    // ---- Japanese: the Albums page's hints
    i18n::set_thread_language("日本語");
    p.go(Page::Albums);
    let t = still(&ctx, &mut p);
    assert!(t.iter().any(|(s, _)| s == "アルバムを別のアルバムにドラッグすると統合できます。"), "{:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    i18n::set_thread_language("en");
    let _ = std::fs::remove_dir_all(&tmp);
}
