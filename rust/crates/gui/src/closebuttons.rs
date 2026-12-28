//! 2.5 "Close buttons" (`docs/player-spec.md`): every window of the app has the X
//! at the right end of its title bar, and it does what the window's Cancel or
//! Close button does.  This test opens every window a test can open (the
//! player's and the Quality check page's), finds the X in the title bar (two
//! crossing lines at its right end) and clicks it; the Properties window's X
//! also ends a clipboard watch, the MusicBrainz window's a lookup that runs,
//! and the X on Properties' clipboard-watch note ends the watch alone.  Tag Tools,
//! All Tags and its field dialog (whose X is Cancel) have it too, as do ReplayGain
//! Scan (2.18), Convert (2.19), Rip Audio CD (2.26), Burn Audio CD (2.27), Profile Picture
//! and Profile Stats (2.28), Music Video (issue #13 item 31), Choose a Folder (the Android version's, issue #13 item 9), and so do the
//! Quality check page's questions and messages, egui `Modal`s without a title bar,
//! at the right end of their heading (`dialogs::modal_heading()`: No, and OK).

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{ConfirmAction, InfoWindow, NameAction, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// What a frame drew: the texts with their places, and the straight lines.
pub(crate) struct Drawn {
    pub(crate) texts: Vec<(String, Rect)>,
    lines: Vec<[Pos2; 2]>,
    /// the clip rectangle of each line (a line drawn behind a window is clipped to its page)
    clips: Vec<Rect>,
}

fn song(dir: &std::path::Path, album: &str, title: &str, genre: &str, n: u32) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=44100:duration=2", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Ada Quill".to_string(), format!("album={album}"), format!("track={n}"), format!("genre={genre}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// A tag of a file, as it is on disk now.
fn tag(path: &str, key: &str) -> Option<String> {
    realhires::probe::probe(path).ok()?.tags.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

pub(crate) fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Drawn {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Drawn) {
        match shape {
            egui::Shape::Text(t) => out.texts.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::LineSegment { points, .. } => {
                out.lines.push(*points);
                out.clips.push(clip);
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let output = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut out = Drawn { texts: vec![], lines: vec![], clips: vec![] };
    output.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut out));
    output.drop_without_applying_deltas();
    out
}

/// A few frames (a new window takes some to reach its size and place), then what the last drew.
pub(crate) fn settle(ctx: &egui::Context, p: &mut Player) -> Drawn {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
}

pub(crate) fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// The window whose title bar shows `title`: its rectangle and the title text's, when it
/// is on the screen.
fn window_and_title(ctx: &egui::Context, d: &Drawn, title: &str) -> Option<(Rect, Rect)> {
    d.texts.iter().filter(|(t, _)| t == title).find_map(|(_, r)| {
        let layer = ctx.layer_id_at(r.center())?;
        let area = ctx.memory(|m| m.area_rect(layer.id))?;
        // a window's title is the first thing in it
        (layer.order == egui::Order::Middle && r.top() - area.top() < 30.0).then_some((area, *r))
    })
}

fn window_rect(ctx: &egui::Context, d: &Drawn, title: &str) -> Option<Rect> {
    window_and_title(ctx, d, title).map(|(w, _)| w)
}

/// The X at the right end of that window's title bar: the middle of two crossing
/// lines there (as egui draws its close button), or None when the bar has none.
fn close_button(ctx: &egui::Context, d: &Drawn, title: &str) -> Option<Pos2> {
    let w = window_rect(ctx, d, title)?;
    let corner = Rect::from_min_max(pos2(w.right() - 44.0, w.top()), pos2(w.right(), w.top() + 44.0));
    // only the window's own strokes: a page behind it is clipped from above the window, and
    // the tiny pieces of a circle there could pass for an X (2.7.0: on Windows a round icon of
    // the page lay under the corner of Browse add-ons, which sits 8 px higher there)
    let inside: Vec<&[Pos2; 2]> = d
        .lines
        .iter()
        .zip(&d.clips)
        .filter(|(l, clip)| corner.contains(l[0]) && corner.contains(l[1]) && clip.top() >= w.top() - 1.0 && l[0].distance(l[1]) >= 4.0)
        .map(|(l, _)| l)
        .collect();
    let falling = |l: &[Pos2; 2]| (l[1].x - l[0].x) * (l[1].y - l[0].y) > 0.0;
    for a in &inside {
        for b in &inside {
            let (ca, cb) = (a[0].lerp(a[1], 0.5), b[0].lerp(b[1], 0.5));
            if falling(a) && !falling(b) && ca.distance(cb) < 1.0 && (a[0].distance(a[1]) - b[0].distance(b[1])).abs() < 1.0 {
                return Some(ca);
            }
        }
    }
    None
}

/// The window `title` is open with an X in its title bar; a click on the X closes it.
pub(crate) fn close_with_x(ctx: &egui::Context, p: &mut Player, title: &str) {
    // a window that fills in rows in the background (Playback info) grows and, centred, moves
    // for a while; on the slower CI runners the X was found in one place and clicked after the
    // window had moved: look for it only once the window stands still in two settled frames
    let mut d = settle(ctx, p);
    let mut last = window_rect(ctx, &d, title);
    for _ in 0..60 {
        let next = settle(ctx, p);
        let now = window_rect(ctx, &next, title);
        d = next;
        if now == last {
            break;
        }
        last = now;
        std::thread::sleep(Duration::from_millis(20));
    }
    let (w, t) = window_and_title(ctx, &d, title).unwrap_or_else(|| panic!("the window {title:?} is not open: {:?}", d.texts.iter().map(|t| &t.0).collect::<Vec<_>>()));
    assert!(w.right() <= W + 0.5 && w.top() >= -0.5, "{title:?} at {w:?}: its title bar is on the screen");
    let x = close_button(ctx, &d, title).unwrap_or_else(|| panic!("the window {title:?} has no close button"));
    // on the title's row at the right end (measured from the title text, not the window's top:
    // the linux-arm64 runner drew Playback info's X 32 px below its top, on the title's row)
    assert!(
        w.right() - x.x < 30.0 && (x.y - t.center().y).abs() < 12.0,
        "{title:?}: the X at {x:?} is at the right end of the title bar of {w:?} (title at {t:?})"
    );
    click(ctx, p, x);
    let d = settle(ctx, p);
    if let Some(after) = window_rect(ctx, &d, title) {
        panic!("the X at {x:?} did not close the window {title:?}: it was at {w:?} with its title at {t:?}, and is now at {after:?}");
    }
}

/// Who's Listening? (2.64: over the whole window, so without a title bar) asks `title` and has an
/// X at the top right of the window, which closes it.
pub(crate) fn close_whos_listening(ctx: &egui::Context, p: &mut Player, title: &str) {
    let asked = |d: &Drawn| d.texts.iter().any(|(t, _)| t == title);
    let d = settle(ctx, p);
    assert!(asked(&d), "{title:?} is not asked: {:?}", d.texts.iter().map(|t| &t.0).collect::<Vec<_>>());
    let x = p.profiles.picker_close.expect("the X");
    assert!(x.right() <= W && W - x.right() < 30.0 && x.top() >= 0.0 && x.top() < 30.0, "at the top right: {x:?}");
    assert!(d.lines.iter().filter(|l| x.contains(l[0]) && x.contains(l[1])).count() >= 2, "drawn as an X");
    click(ctx, p, x.center());
    assert!(!asked(&settle(ctx, p)), "the X closes {title:?}");
}

/// A question or message of the Quality check page (an egui `Modal`, which has no title
/// bar): its heading `title` has the X at the right end of its row, and the X closes it.
fn close_box_with_x(ctx: &egui::Context, p: &mut Player, title: &str) {
    let d = settle(ctx, p);
    let heading = d.texts.iter().find(|(t, _)| t == title).unwrap_or_else(|| panic!("the box {title:?} is not open")).1;
    let falling = |l: &[Pos2; 2]| (l[1].x - l[0].x) * (l[1].y - l[0].y) > 0.0;
    let row: Vec<&[Pos2; 2]> = d
        .lines
        .iter()
        .filter(|l| l[0].x > heading.right() && (l[0].lerp(l[1], 0.5).y - heading.center().y).abs() < 10.0 && l[0].distance(l[1]) < 30.0)
        .collect();
    let x = row
        .iter()
        .find_map(|a| row.iter().find(|b| falling(a) && !falling(b) && a[0].lerp(a[1], 0.5).distance(b[0].lerp(b[1], 0.5)) < 1.0).map(|_| a[0].lerp(a[1], 0.5)))
        .unwrap_or_else(|| panic!("the box {title:?} has no close button"));
    assert!(x.x - heading.right() < 480.0, "{title:?}: the X at {x:?} belongs to the heading {heading:?}");
    click(ctx, p, x);
    let d = settle(ctx, p);
    assert!(!d.texts.iter().any(|(t, _)| t == title), "the X did not close the box {title:?}");
}

#[test]
fn every_window_has_a_close_button_that_closes_it() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-close-buttons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let music = tmp.join("Music");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(realhires::recap::RECAPS_ENV, tmp.join("recaps.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::dspchain::COMPONENTS_ENV, tmp.join("components"));
    std::env::set_var(realhires::musicbrainz::INTERVAL_ENV, "0");
    let a = song(&music, "Four Hours", "Dawn", "Folk", 1);
    let b = song(&music, "Four Hours", "Noon", "Folk", 2);
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.theme = "Light".into();
    cfg.analyse_moods = false;
    // nothing listens there: a lookup keeps trying (and never reaches a real service)
    cfg.musicbrainz_server = "http://127.0.0.1:9".into();
    cfg.lyrics_server = "http://127.0.0.1:9".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg.clone(), vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && p.library_status().is_none());

    // ---- Properties: the X is Cancel (nothing is written), and it ends a clipboard watch
    p.edit_song_info(&a);
    run_until(&ctx, &mut p, "the tags", |p| p.edit_info.as_ref().is_some_and(|w| w.editing()));
    settle(&ctx, &mut p);
    let composer = realhires::tagedit::FIELDS.iter().position(|f| *f == "composer").unwrap();
    let at = p.edit_info.as_ref().unwrap().search_rects[composer].center();
    click(&ctx, &mut p, at);
    assert_eq!(crate::web::fake::opened().len(), 1, "the Search button opened the browser");
    let d = settle(&ctx, &mut p);
    let watching = i18n::tr(crate::editinfo::WATCHING).to_string();
    assert!(d.texts.iter().any(|(t, _)| *t == watching), "the note while the clipboard is watched");
    // the small X beside the note ends the wait at once, and the note goes; the window stays
    let (note_x, note) = {
        let w = p.edit_info.as_ref().unwrap();
        assert!(w.watch.is_some());
        (w.watch_x.expect("the X beside the note"), d.texts.iter().find(|(t, _)| *t == watching).unwrap().1)
    };
    assert!(note_x.left() >= note.right() && (note_x.center().y - note.center().y).abs() < 10.0, "the X follows the note: {note_x:?} {note:?}");
    click(&ctx, &mut p, note_x.center());
    let d = settle(&ctx, &mut p);
    {
        let w = p.edit_info.as_ref().expect("Properties stays open");
        assert!(w.watch.is_none() && w.note.is_empty() && w.watch_x.is_none());
    }
    assert!(!d.texts.iter().any(|(t, _)| *t == watching), "the note is gone");
    crate::web::fake::copy("Someone Else");
    settle(&ctx, &mut p);
    assert_eq!(p.edit_info.as_ref().unwrap().text[composer], "", "nothing is filled in after the watch was stopped");
    // watching again, the title bar's X closes the window and the watch with it
    click(&ctx, &mut p, at);
    assert!(p.edit_info.as_ref().unwrap().watch.is_some());
    p.edit_info.as_mut().unwrap().set("title", "Never Saved");
    close_with_x(&ctx, &mut p, "Properties");
    assert!(p.edit_info.is_none());
    assert_eq!(tag(&a, "title").as_deref(), Some("Dawn"), "the X saved nothing");

    // ---- Acquire Metadata… over Properties: the MusicBrainz window's X closes it and stops
    // the lookup that runs; Properties stays, and its own X closes it then
    p.edit_song_info(&a);
    run_until(&ctx, &mut p, "the tags", |p| p.edit_info.as_ref().is_some_and(|w| w.editing()));
    p.edit_info.as_mut().unwrap().acquire = true;
    run_until(&ctx, &mut p, "the MusicBrainz window", |p| p.mb_win.is_some());
    close_with_x(&ctx, &mut p, "MusicBrainz");
    assert!(p.mb_win.is_none() && p.edit_info.is_some(), "only the MusicBrainz window closed");
    close_with_x(&ctx, &mut p, "Properties");
    assert!(p.edit_info.is_none());
    // from a song's menu (no Properties under it)
    p.open_musicbrainz(vec![a.clone(), b.clone()], true, "Four Hours".into(), "Ada Quill".into());
    close_with_x(&ctx, &mut p, "MusicBrainz");
    assert!(p.mb_win.is_none());

    // ---- the window that renames a genre: once its files are written, the X is Close
    p.tag_job = Some(crate::editinfo::RenameJob::new(&ctx, "Rename genre".into(), "genres", vec![b.clone()], vec![], "Ballads".into(), cfg.clone()));
    run_until(&ctx, &mut p, "the genre to be written", |p| p.tag_job.as_ref().is_some_and(|j| j.done()) && p.library_status().is_none());
    close_with_x(&ctx, &mut p, "Rename genre");
    assert!(p.tag_job.is_none());
    assert_eq!(tag(&b, "genre").as_deref(), Some("Ballads"));

    // ---- the player's other windows
    p.ask_name_with("New Playlist", "", "Evening", NameAction::NewPlaylist(vec![]), vec![]);
    close_with_x(&ctx, &mut p, "New Playlist");
    assert!(p.name_dialog.is_none() && p.state.playlists.is_empty(), "the X is Cancel");
    p.ask_new_mood(&[]); // 2.44: a mood of the user's own
    close_with_x(&ctx, &mut p, "New Mood");
    assert!(p.name_dialog.is_none() && p.state.own_moods.is_empty(), "the X is Cancel");
    // 2.11: New Playlist with a cover (the Mainstream rail's +); its X is Cancel too
    p.open_playlist_cover(None);
    close_with_x(&ctx, &mut p, "New Playlist");
    assert!(p.pl_covers.win.is_none() && p.state.playlists.is_empty(), "the X is Cancel");

    p.confirm = Some(ConfirmAction::ClearHistory);
    close_with_x(&ctx, &mut p, "Clear the play history");
    assert!(p.confirm.is_none());

    p.label_picker = Some(crate::labels::LabelPicker { kind: "genre".into(), key: "folk".into(), color: egui::Color32::RED });
    close_with_x(&ctx, &mut p, "Colour Label");
    assert!(p.label_picker.is_none() && p.label_of("genre", "Folk").is_none(), "the X is Cancel");

    p.tab_win = Some(crate::tabs::TabWindow::new(None, &p.tab_names()));
    close_with_x(&ctx, &mut p, "New Tab");
    assert!(p.tab_win.is_none() && p.tabs.is_empty());

    // 2.6 (1g): Paste Lyrics; its X is Cancel (nothing saved)
    p.paste_lyrics(&a);
    p.paste_win.as_mut().unwrap().text = "Typed words".into();
    close_with_x(&ctx, &mut p, "Paste Lyrics");
    assert!(p.paste_win.is_none() && realhires::lyrics::read_lyrics_file(&a).is_none(), "the X is Cancel");
    // 2.6 (1ap): Edit Lyrics; its X is Cancel too
    p.edit_lyrics(&a);
    p.edit_lyrics_win.as_mut().unwrap().lines[0].text = "Typed words".into();
    close_with_x(&ctx, &mut p, "Edit Lyrics");
    assert!(p.edit_lyrics_win.is_none() && realhires::lyrics::read_lyrics_file(&a).is_none(), "the X is Cancel");

    p.eq_open = true;
    close_with_x(&ctx, &mut p, "Equalizer");
    assert!(!p.eq_open);

    // 2.5 (11a): the DSP Manager
    p.open_dsp();
    close_with_x(&ctx, &mut p, "DSP Manager");
    assert!(p.dsp.win.is_none());
    p.customize_layout(); // 2.5: a layout of your own
    close_with_x(&ctx, &mut p, "Customize Layout");
    assert!(p.layout_ui.win.is_none());

    p.info = Some(InfoWindow { path: a.clone(), verdict: None, genre_links: vec![] });
    close_with_x(&ctx, &mut p, "Playback info");
    assert!(p.info.is_none());

    p.open_cover_window(&a);
    run_until(&ctx, &mut p, "the Cover window", |p| p.cover_win.as_ref().is_some_and(|w| !w.busy));
    p.cover_win.as_mut().unwrap().open_search();
    close_with_x(&ctx, &mut p, "Search Cover on MusicBrainz");
    assert!(p.cover_win.as_ref().is_some_and(|w| w.search.is_none()), "only the search closed");
    close_with_x(&ctx, &mut p, "Cover");
    assert!(p.cover_win.is_none());

    // ---- Tag Tools, All Tags and its field dialog (2.5, 11d): the X is Close (and Cancel)
    p.tag_tools_song(&a, &[]);
    run_until(&ctx, &mut p, "Tag Tools' preview", |p| p.tagtools.as_ref().is_some_and(|w| w.busy == crate::tagtools::Busy::No));
    close_with_x(&ctx, &mut p, "Tag Tools");
    assert!(p.tagtools.is_none());
    assert_eq!(tag(&a, "title").as_deref(), Some("Dawn"), "the X wrote nothing");

    // ---- ReplayGain Scan (2.18, item 5): the X is Close
    p.replaygain_scan(std::slice::from_ref(&a), "Dawn".into());
    run_until(&ctx, &mut p, "the ReplayGain measurement", |p| p.rg_scan.as_ref().is_some_and(|w| !w.busy()));
    close_with_x(&ctx, &mut p, "ReplayGain Scan");
    assert!(p.rg_scan.is_none());

    // ---- Convert (2.19, item 4): the X is Close
    p.convert_songs(std::slice::from_ref(&a), "Dawn".into());
    assert!(p.convert_win.is_some());
    close_with_x(&ctx, &mut p, "Convert");
    assert!(p.convert_win.is_none());

    // ---- Rip Audio CD (2.26, item 3): the X is Close (a simulated drive without a disc)
    let empty_drive = tmp.join("cd-drive");
    std::fs::create_dir_all(&empty_drive).unwrap();
    std::env::set_var(realhires::cdrip::SIM_ENV, &empty_drive);
    p.open_rip(&ctx);
    run_until(&ctx, &mut p, "the drive's answer", |p| p.rip_win.as_ref().is_some_and(|w| w.stage == crate::ripwin::Stage::Idle));
    assert_eq!(p.rip_win.as_ref().unwrap().message, realhires::cdrip::NO_DISC);
    close_with_x(&ctx, &mut p, "Rip Audio CD");
    assert!(p.rip_win.is_none());

    // ---- Burn Audio CD (2.27, item 3b): the X is Close (the same drive, still without a disc)
    p.burn_songs(&ctx, std::slice::from_ref(&a), "Dawn".into());
    run_until(&ctx, &mut p, "the drive's answer", |p| p.burn_win.as_ref().is_some_and(|w| w.media.is_some()));
    assert_eq!(p.burn_win.as_ref().unwrap().media_line(), realhires::cdburn::NO_DISC);
    close_with_x(&ctx, &mut p, "Burn Audio CD");
    assert!(p.burn_win.is_none());
    std::env::remove_var(realhires::cdrip::SIM_ENV);

    // ---- Yearly Recap (2.22, item 20): the X closes it
    let r = realhires::recap::Recap { year: 2025, minutes: 90, plays: 30, ..Default::default() };
    realhires::recap::save(&[r], None).unwrap();
    p.open_recap(None);
    assert!(p.recap_win.is_some());
    close_with_x(&ctx, &mut p, "Yearly Recap");
    assert!(p.recap_win.is_none());

    // ---- Who's Listening? (2.24, item 8; the whole window since 2.64, so without a title bar):
    // the X at the top right closes it, and the profile in use goes on
    p.set_profiles_on(true);
    p.profiles.picker = true;
    close_whos_listening(&ctx, &mut p, "Who's Listening?");
    assert!(!p.profiles.picker && p.profiles.switch_to.is_none());
    // 2.28: Profile Picture and Profile Stats
    let first = realhires::profiles::FIRST;
    p.open_profile_picture(first);
    close_with_x(&ctx, &mut p, "Profile Picture");
    assert!(p.profiles.picture_win.is_none());
    p.open_profile_stats(first);
    close_with_x(&ctx, &mut p, "Profile Stats");
    assert!(p.profiles.stats_win.is_none());
    p.set_profiles_on(false);
    // issue #13 item 9: Choose a Folder (the Android version's folder browser)
    p.open_folder_browser(crate::folderbrowse::Purpose::LibraryFolder);
    close_with_x(&ctx, &mut p, "Choose a Folder");
    assert!(p.folder_browser.is_none());

    p.all_tags(&a);
    run_until(&ctx, &mut p, "All Tags' fields", |p| p.alltags.as_ref().is_some_and(|w| w.tags.is_some()));
    settle(&ctx, &mut p);
    let add = p.alltags.as_ref().unwrap().button_rects[0].center();
    click(&ctx, &mut p, add);
    assert!(p.alltags.as_ref().unwrap().dialog.is_some(), "Add… asks for the field");
    close_with_x(&ctx, &mut p, "Add a field");
    assert!(p.alltags.as_ref().is_some_and(|w| w.dialog.is_none() && !w.dirty()), "the X is Cancel; All Tags stays");
    close_with_x(&ctx, &mut p, "All Tags");
    assert!(p.alltags.is_none());

    // ---- issue #13 item 31: Music Video (its place for the page; no page is opened here)
    p.open_video(&a, "https://example.com/video");
    close_with_x(&ctx, &mut p, "Music Video");
    assert!(p.video_win.is_none());
    // 2.57: the small window of a video whose cover is not on the page
    p.watch_in_cover(&a, "https://example.com/video");
    p.go(crate::player::Page::AllSongs);
    settle(&ctx, &mut p);
    assert!(p.video_win.as_ref().is_some_and(|w| w.corner));
    close_with_x(&ctx, &mut p, "Music Video");
    assert!(p.video_win.is_none());

    // ---- 2.6 (12): Show Log…
    p.show_log();
    close_with_x(&ctx, &mut p, "Log");
    assert!(p.log_win.is_none());

    // ---- 2.7 (item 6, third batch): Browse add-ons (a list that does not exist: it says so)
    std::env::set_var(realhires::addonindex::INDEX_ENV, tmp.join("no-addon-index.json"));
    p.open_addon_browser();
    run_until(&ctx, &mut p, "the add-on list", |p| p.addons.browser.index.is_some());
    close_with_x(&ctx, &mut p, "Browse add-ons");
    assert!(!p.addons.browser.open);
    std::env::remove_var(realhires::addonindex::INDEX_ENV);

    // ---- 2.42: an add-on's window
    if let Some(built) = realhires::addons::test_addons::build(&tmp.join("built-addons")) {
        let manifest = realhires::addons::probe_here(&built["decks"]).unwrap();
        p.addons.list.install(&built["decks"], manifest).unwrap();
        run_until(&ctx, &mut p, "the add-on", |p| p.addons.list.status("test.decks") == realhires::addons::Status::Running);
        p.open_addon_window("test.decks");
        run_until(&ctx, &mut p, "the add-on's window", |p| p.addons.panel.is_some());
        close_with_x(&ctx, &mut p, "The decks");
        assert!(p.addons.panel.is_none());
        p.addons.list.remove("test.decks");
    }

    // ---- 2.44: an add-on's stage covers the window: the X of its bar
    if let Some(built) = realhires::addons::test_addons::build(&tmp.join("built-addons")) {
        let manifest = realhires::addons::probe_here(&built["stage"]).unwrap();
        p.addons.list.install(&built["stage"], manifest).unwrap();
        run_until(&ctx, &mut p, "the add-on", |p| p.addons.list.status("test.stage") == realhires::addons::Status::Running);
        p.open_addon_stage("test.stage");
        run_until(&ctx, &mut p, "its picture", |p| p.addons.stage.as_ref().is_some_and(|s| s.shown.is_some()));
        settle(&ctx, &mut p);
        let x = p.addons.stage.as_ref().unwrap().close_rect.expect("the X").center();
        click(&ctx, &mut p, x);
        assert!(p.addons.stage.is_none());
        p.addons.list.remove("test.stage");
    }

    // ---- 2.8 (item 15): Updates (Check for Updates… without an address to ask: the window opens)
    std::env::remove_var(realhires::update::URL_ENV);
    p.check_updates_now();
    close_with_x(&ctx, &mut p, "Updates");
    assert!(!p.updates.window);
    // 2.51: the pop-up that a newer version is out
    p.updates.missed = vec![realhires::update::Release { version: "99.0.0".into(), page: String::new(), whats_new: String::new(), assets: vec![] }];
    p.updates.notice = true;
    close_box_with_x(&ctx, &mut p, "Version 99.0.0 is out");
    assert!(!p.updates.notice && !p.updates.window);
    p.updates.missed.clear();

    // ---- 2.8 (item 13): Library Data (data from another computer in a library folder)
    p.libdata.found = vec![("/music/usb".into(), realhires::librarydata::Plan { like: vec!["/music/usb/a.flac".into()], ..Default::default() })];
    p.open_library_data();
    close_with_x(&ctx, &mut p, "Library Data");
    assert!(p.libdata.window.is_none());
    p.libdata.found.clear();

    // ---- 2.8 (item 18): Add a Listening Service, Listening History (a service without an answer yet)
    p.open_add_service(None);
    close_with_x(&ctx, &mut p, "Add a Listening Service");
    assert!(p.scrobble.add.is_none());
    let mut account = realhires::scrobble::Account::new(realhires::scrobble::Kind::ListenBrainz, "http://127.0.0.1:9/");
    account.session = "token".into();
    account.user = "someone".into();
    let id = account.id.clone();
    p.scrobble.book.accounts.push(account);
    p.open_listening_history(Some(id));
    close_with_x(&ctx, &mut p, "Listening History");
    assert!(p.scrobble.history.is_none());
    p.scrobble.book.accounts.clear();

    // ---- 2.9 (item 11): a map genre's Properties
    p.open_map_genre_properties("jazz");
    close_with_x(&ctx, &mut p, "Genre Properties");
    assert!(p.song_map.props.is_none());

    // ---- the Quality check page's questions and messages: the X is No, and OK
    p.scanner.confirm = Some(crate::dialogs::Confirm {
        title: "Delete all saved results?".into(),
        text: "Every file is analysed again at its next scan.".into(),
        action: crate::dialogs::ConfirmAction::ForgetSaved,
    });
    close_box_with_x(&ctx, &mut p, "Delete all saved results?");
    assert!(p.scanner.confirm.is_none());
    p.scanner.info = Some(("Nothing scanned yet".into(), "Add a folder first.".into()));
    close_box_with_x(&ctx, &mut p, "Nothing scanned yet");
    assert!(p.scanner.info.is_none());

    // ---- the Quality check page's windows (drawn over every page)
    p.scanner.show_about();
    close_with_x(&ctx, &mut p, &format!("About {}", realhires::APP_NAME));

    p.scanner.summary = Some(crate::dialogs::SummaryWindow::new(&p.scanner));
    close_with_x(&ctx, &mut p, "Scan summary");
    assert!(p.scanner.summary.is_none());

    p.scanner.settings_win = Some(crate::dialogs::SettingsWindow::new(&cfg));
    close_with_x(&ctx, &mut p, "Settings");
    assert!(p.scanner.settings_win.is_none());

    p.scanner.fix_win = Some(crate::dialogs::FixWindow::new(&cfg, vec![], false));
    close_with_x(&ctx, &mut p, "Fix to real resolution");
    assert!(p.scanner.fix_win.is_none());

    p.scanner.fix_done = Some(crate::dialogs::FixDoneWindow::new(&[], 0));
    close_with_x(&ctx, &mut p, "Fixing finished");
    assert!(p.scanner.fix_done.is_none());

    p.scanner.download_lyrics(vec![a.clone()]); // the window only; nothing is downloaded until Start
    close_with_x(&ctx, &mut p, "Download synced lyrics");
    assert!(p.scanner.lyrics_win.is_none());

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
