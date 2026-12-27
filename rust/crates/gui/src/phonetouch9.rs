//! Issue #13 item 9: touch on the phone layout (the user's report of 2026-12-11: "Swiping the app
//! left, right, up or down does nothing"; "while scrolling up or down, albums are taken as moved"),
//! with fingers sent as egui-winit sends them on Android (Touch events plus the pointer events it
//! makes from the first finger):
//!
//! * the very first swipe scrolls a list (egui is told of the touch screen in the first frame, as
//!   `android::touch_screen_known()` does), and a swipe is no tap;
//! * holding a song's row chooses it, taps then choose more, and its ⋮ acts on all of them;
//! * a swipe that starts on an album card scrolls Albums, and moves no album onto another;
//!   holding a card chooses it, a tap then chooses another, and Merge… merges them;
//! * the small player: a swipe left plays the next song, right the previous one, up opens the
//!   full-screen player; on its cover (the user's asks of 2026-12-13), left and right do the same,
//!   a swipe up shows the lyrics, a swipe down leaves it, a tap opens the album and holding the
//!   jacket turns it over to the album's songs (and holding it again turns it back);
//! * the full-screen player's row: a tap on Shuffle or Repeat moves it to its next mode, holding
//!   one opens its modes; + opens the song's playlists and moods, a check mark once it is in a
//!   playlist; a tap on the quality shows the short word, holding it opens Playback info; the
//!   back gesture closes a menu, then a card, then the lyrics or the queue, then the player.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect, TouchDeviceId, TouchId, TouchPhase};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 412.0;
const H: f32 = 915.0;

fn song(dir: &std::path::Path, n: usize, album: &str, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{n:02}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=30", 300 + 20 * n);
    let meta = [format!("title={title}"), "artist=Band".to_string(), format!("album={album}"), format!("track={}", n % 2 + 1)];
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
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::recap::RECAPS_ENV, tmp.join("recaps.json"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
}

type Texts = Vec<(String, Rect)>;

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
    fn walk(shape: &egui::Shape, out: &mut Texts) {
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

fn settle(ctx: &egui::Context, p: &mut Player) -> Texts {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub(crate) fn touch(phase: TouchPhase, pos: Pos2) -> Event {
    Event::Touch { device_id: TouchDeviceId(1), id: TouchId(0), phase, pos, force: None }
}

/// A finger put down at `from`, moved to `to` in `steps` frames 16 ms apart, then lifted, as
/// egui-winit reports it on Android.
pub(crate) fn swipe(ctx: &egui::Context, p: &mut Player, from: Pos2, to: Pos2, steps: usize) {
    let press = |pressed| Event::PointerButton { pos: from, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![touch(TouchPhase::Start, from), Event::PointerMoved(from), press(true)]);
    for i in 1..=steps {
        std::thread::sleep(Duration::from_millis(16));
        let at = from + (to - from) * (i as f32 / steps as f32);
        run(ctx, p, vec![touch(TouchPhase::Move, at), Event::PointerMoved(at)]);
    }
    let up = Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() };
    run(ctx, p, vec![touch(TouchPhase::End, to), up, Event::PointerGone]);
    settle(ctx, p);
}

/// A tap at `at`: down, and up a frame later.
fn tap(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    swipe(ctx, p, at, at, 1);
}

/// A finger held still at `at` for a second of egui's time (a frame is 1/60 s), then lifted.
fn hold(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![touch(TouchPhase::Start, at), Event::PointerMoved(at), press(true)]);
    for _ in 0..70 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![touch(TouchPhase::End, at), press(false), Event::PointerGone]);
    settle(ctx, p);
}

/// Android's back gesture (egui-winit sends it as the BrowserBack key).
fn back_gesture(ctx: &egui::Context, p: &mut Player) {
    for pressed in [true, false] {
        run(ctx, p, vec![Event::Key { key: egui::Key::BrowserBack, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
    settle(ctx, p);
}

fn top_of(t: &Texts, s: &str) -> Option<f32> {
    text_rect(t, s).map(|r| r.top())
}

fn text_rect(t: &Texts, s: &str) -> Option<Rect> {
    t.iter().find(|(x, _)| x == s).map(|(_, r)| *r)
}

#[test]
fn touch_scrolls_the_phone_pages_9() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phonetouch9-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    let n = 24;
    for i in 0..n {
        let path = song(&music.join(format!("a{:02}", i / 2)), i, &format!("Album {:02}", i / 2), &format!("Song {i:02}"));
        if i < 2 {
            // the first album's songs have synced lyrics, for the swipe up on the full-screen cover
            std::fs::write(path.replace(".flac", ".lrc"), "[00:01.00]First line\n[00:05.00]Second line\n").unwrap();
        }
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == n && !p.library_updating());

    // what Android does in the first frame
    run(&ctx, &mut p, vec![crate::phone::touch_screen_event()]);

    // ---- the first swipe scrolls the songs, and plays none
    p.go(Page::AllSongs);
    let t = settle(&ctx, &mut p);
    let before = top_of(&t, "Song 00").expect("the first song is shown");
    let at = pos2(W / 2.0, H / 2.0);
    assert!(p.phone.rows.iter().any(|(_, row, _)| row.contains(at)), "the swipe starts on a song's row");
    swipe(&ctx, &mut p, at, at - vec2(0.0, 300.0), 12);
    let t = settle(&ctx, &mut p);
    assert!(top_of(&t, "Song 00").is_none_or(|a| a < before - 200.0), "the songs did not scroll");
    assert!(p.now.is_none(), "a swipe is no tap");

    // ---- holding a song chooses it (the user's report of 2026-12-11), a tap then chooses another
    // instead of playing it, the ⋮ of a chosen song opens the menu of all of them, a tap on a
    // chosen song leaves it, and Done ends the choosing
    settle(&ctx, &mut p);
    let (first, row, _) = p.phone.rows[2].clone();
    hold(&ctx, &mut p, row.center());
    assert!(p.phone_choosing() && p.selected_songs.contains(&first), "holding a song chooses it");
    assert!(p.now.is_none(), "holding a song plays nothing");
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "1 song chosen").is_some(), "the bar says how many songs are chosen");
    let (second, row, _) = p.phone.rows[4].clone();
    tap(&ctx, &mut p, row.center());
    assert!(p.selected_songs.contains(&second) && p.selected_songs.len() == 2, "a tap while choosing chooses another song");
    assert!(p.now.is_none(), "a tap while choosing plays nothing");
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "2 songs chosen").is_some());
    let more = p.phone.rows.iter().find(|(s, _, _)| *s == first).expect("the first song's row").2.center();
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Delete 2 Songs…").is_some(), "the ⋮ of a chosen song opens the menu of the songs chosen");
    assert!(egui::Popup::is_any_open(&ctx), "it pops out as a song's menu does");
    for gone in ["Colour Label", "Tag Tools…", "Convert…", "Burn to CD…", "Check their quality", "Show in folder"] {
        assert!(text_rect(&t, gone).is_none(), "no {gone} in a phone's menu of chosen songs");
    }
    tap(&ctx, &mut p, more);
    settle(&ctx, &mut p);
    let row = p.phone.rows.iter().find(|(s, _, _)| *s == second).unwrap().1;
    tap(&ctx, &mut p, row.center());
    assert_eq!(p.selected_songs.len(), 1, "a tap on a chosen song leaves it");
    settle(&ctx, &mut p);
    let done = p.phone.hit("choose_done").expect("Done").center();
    tap(&ctx, &mut p, done);
    assert!(!p.phone_choosing() && p.selected_songs.is_empty(), "Done ends the choosing");
    assert!(p.now.is_none());

    // ---- choosing albums and merging them without dragging (the user's asks of 2026-12-11 and
    // 2026-12-13, and the approved drawer pages): no hints, no Select and no ⋯ on the cards; the
    // search icon beside the title opens the filter box; holding a card chooses it, a tap then
    // chooses another, the bar's ⋮ opens the menu of what is chosen, Merge… asks for the name
    p.go(Page::Albums);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Albums").is_some(), "the page's title");
    assert!(text_rect(&t, "Select").is_none(), "a Select button on a phone");
    assert!(!t.iter().any(|(s, _)| s.contains("Hold an") || s.contains("Drag an album") || s.contains("-click")), "hints on a phone: {t:?}");
    assert!(text_rect(&t, "Filter").is_none(), "the filter box shows before the search icon is tapped");
    let search = p.phone.hit("page_search").expect("the search icon beside the title");
    tap(&ctx, &mut p, search.center());
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Filter").is_some(), "the search icon opens the filter box");
    p.page_search.texts.insert(Page::Albums, "Album 0".into());
    settle(&ctx, &mut p);
    let search = p.phone.hit("page_search").unwrap().center();
    tap(&ctx, &mut p, search);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Filter").is_none() && !p.page_search.texts.contains_key(&Page::Albums), "the icon closes and empties the box");
    let key = |p: &Player, name: &str| p.lib.albums.iter().find(|a| a.title == name).unwrap().key.clone();
    hold(&ctx, &mut p, text_rect(&t, "Album 02").unwrap().center() - vec2(0.0, 80.0));
    assert!(p.group_select_mode && p.group_selected == vec![key(&p, "Album 02")], "holding an album chooses it: {:?}", p.group_selected);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "1 selected").is_some(), "the bar shows what is chosen");
    let more = p.phone.hit("cards_more").expect("the bar's ⋮").center();
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Album Properties…").is_some(), "the bar's ⋮ opens the chosen album's menu");
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Album Properties…").is_none(), "the menu stays open");
    tap(&ctx, &mut p, text_rect(&t, "Album 03").unwrap().center() - vec2(0.0, 80.0));
    assert_eq!(p.group_selected.len(), 2, "a tap while choosing chooses another album");
    assert_eq!(p.page, Page::Albums);
    settle(&ctx, &mut p);
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Merge 2 albums…").is_some(), "the bar's ⋮ offers to merge what is chosen");
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Merge 2 albums…").is_none(), "the menu stays open");
    tap(&ctx, &mut p, text_rect(&t, "Merge…").expect("Merge…").center());
    assert!(p.name_dialog.is_some(), "Merge… asks for the merged album's name");
    p.name_dialog = None;
    p.done_selecting();

    // ---- a swipe that starts on an album's cover scrolls Albums and merges nothing
    let t = settle(&ctx, &mut p);
    let before = top_of(&t, "Album 00").expect("the first album is shown");
    let cover = text_rect(&t, "Album 02").expect("the third album is shown").center() - vec2(0.0, 80.0);
    swipe(&ctx, &mut p, cover, cover - vec2(0.0, 300.0), 12);
    let t = settle(&ctx, &mut p);
    assert!(top_of(&t, "Album 00").is_none_or(|a| a < before - 200.0), "Albums did not scroll");
    assert!(p.genre_drag.names.is_empty() && p.name_dialog.is_none(), "an album was taken as moved");
    assert_eq!(p.lib.albums.len(), n / 2);

    // ---- the small player
    let songs: Vec<String> = (0..n).map(|i| p.lib.tracks.iter().find(|t| t.title == format!("Song {i:02}")).unwrap().path.clone()).collect();
    p.play_list(songs.clone(), None, "Songs");
    settle(&ctx, &mut p);
    let now = |p: &Player| p.now.as_ref().map(|n| n.path.clone());
    assert_eq!(now(&p), Some(songs[0].clone()));
    let mini = p.phone.hit("mini").unwrap().center();
    swipe(&ctx, &mut p, mini, mini - vec2(150.0, 0.0), 8);
    assert_eq!(now(&p), Some(songs[1].clone()), "a swipe left plays the next song");
    swipe(&ctx, &mut p, mini, mini + vec2(150.0, 0.0), 8);
    assert_eq!(now(&p), Some(songs[0].clone()), "a swipe right plays the previous song");
    assert!(p.full_screen.is_none(), "a swipe is no tap");
    swipe(&ctx, &mut p, mini, mini - vec2(0.0, 200.0), 8);
    assert!(p.full_screen.is_some(), "a swipe up opens the full-screen player");

    // ---- its cover
    let cover = p.full_screen.as_ref().and_then(|f| f.hits.cover).expect("the cover is shown").center();
    swipe(&ctx, &mut p, cover, cover - vec2(200.0, 0.0), 8);
    assert_eq!(now(&p), Some(songs[1].clone()), "a swipe left on the cover plays the next song");
    swipe(&ctx, &mut p, cover, cover + vec2(200.0, 0.0), 8);
    assert_eq!(now(&p), Some(songs[0].clone()), "a swipe right on the cover plays the previous song");
    assert!(p.full_screen.is_some() && p.cover_win.is_none() && !p.np_songs, "a swipe is no tap, and turns no jacket");
    let album = p.lib.album_of(&songs[0]).unwrap().key.clone();

    // holding the jacket turns it over to the album's songs, holding its back turns it back
    hold(&ctx, &mut p, cover);
    assert!(p.np_songs && p.jacket.shows == "songs", "holding the jacket turns it over (shows {})", p.jacket.shows);
    assert!(p.full_screen.is_some() && p.cover_win.is_none(), "holding is no tap");
    assert!(p.np_hits.album_songs.iter().any(|(_, s, _)| *s == songs[1]), "the back lists the album's songs");
    swipe(&ctx, &mut p, cover, cover - vec2(200.0, 0.0), 8);
    assert_eq!(now(&p), Some(songs[1].clone()), "a swipe left on the back plays the next song too");
    swipe(&ctx, &mut p, cover, cover + vec2(200.0, 0.0), 8);
    assert_eq!(now(&p), Some(songs[0].clone()));
    swipe(&ctx, &mut p, cover, cover + vec2(0.0, 250.0), 8);
    assert!(p.full_screen.is_some(), "up and down on the back are its songs' (it does not leave)");
    hold(&ctx, &mut p, cover);
    assert!(!p.np_songs && p.jacket.shows == "cover", "holding the back turns the jacket back");

    // a swipe up shows the lyrics; Android's back gesture brings the cover back (the player stays)
    swipe(&ctx, &mut p, cover, cover - vec2(0.0, 250.0), 8);
    let fs = p.full_screen.as_ref().expect("still in the full-screen player");
    assert!(fs.lyrics && fs.hits.lyrics.is_some(), "a swipe up on the cover shows the lyrics");
    back_gesture(&ctx, &mut p);
    assert!(p.full_screen.as_ref().is_some_and(|f| !f.lyrics && f.hits.cover.is_some()), "the cover is back");

    // ---- the row under the song and the foot (the user's asks of 2026-12-13): a tap on Shuffle
    // or Repeat moves it to its next mode, holding one opens its modes; + adds the song to a
    // playlist or a mood and is a check mark once the song is in a playlist; a tap on the quality
    // switches between the details and the short word, holding it opens Playback info
    let fsb = |p: &Player, k: &str| p.full_screen.as_ref().unwrap().hits.button(k).unwrap_or_else(|| panic!("no {k}")).center();
    p.set_shuffle("off");
    p.set_repeat("off");
    settle(&ctx, &mut p);
    let at = fsb(&p, "shuffle");
    tap(&ctx, &mut p, at);
    assert_eq!(p.state.shuffle, "songs", "a tap on Shuffle turns it on");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert_eq!(p.state.shuffle, "library", "the next tap, the next mode");
    assert!(t.iter().any(|(x, _)| x == "Shuffle: All songs in the library"), "the mode is said in the row: {t:?}");
    hold(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert_eq!(p.state.shuffle, "library", "holding changes nothing by itself");
    let pick = text_rect(&t, "Same album").unwrap_or_else(|| panic!("holding Shuffle opens its modes: {t:?}"));
    tap(&ctx, &mut p, pick.center());
    assert_eq!(p.state.shuffle, "album", "a mode chosen in the menu");
    let at = fsb(&p, "repeat");
    tap(&ctx, &mut p, at);
    assert_eq!(p.state.repeat, "album", "a tap on Repeat repeats the album");
    tap(&ctx, &mut p, at);
    assert_eq!(p.state.repeat, "song", "then the song");
    hold(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Stop after this song").is_some(), "holding Repeat opens its modes: {t:?}");
    back_gesture(&ctx, &mut p);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Stop after this song").is_none() && p.full_screen.is_some(), "the back gesture closes the menu first, and the player stays");
    hold(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    let pick = text_rect(&t, "Off").unwrap_or_else(|| panic!("holding Repeat opens its modes: {t:?}"));
    tap(&ctx, &mut p, pick.center());
    assert_eq!(p.state.repeat, "off");
    p.set_shuffle("off");
    settle(&ctx, &mut p);
    // the quality: "24 BIT …" first, the short word after a tap (kept), Playback info when held
    let t = settle(&ctx, &mut p);
    assert!(t.iter().any(|(x, _)| x.contains(" BIT ") && x.ends_with("FLAC")), "the quality in full: {t:?}");
    assert!(!p.state.quality_short);
    let at = fsb(&p, "quality");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(p.state.quality_short && t.iter().any(|(x, _)| x == "Lossless"), "a tap shows the short word: {t:?}");
    assert!(p.info.is_none());
    hold(&ctx, &mut p, at);
    assert!(p.info.is_some() && p.state.quality_short, "holding the quality opens Playback info, and switches nothing");
    assert!(p.phone_info.card.is_some(), "Playback info is a card over the player");
    back_gesture(&ctx, &mut p);
    assert!(p.info.is_none() && p.full_screen.is_some(), "the back gesture closes the card, not the player");
    tap(&ctx, &mut p, at);
    assert!(!p.state.quality_short, "a tap shows the details again");
    // +: the playlists and moods for the song; a check mark once it is in a playlist
    let playing = now(&p).unwrap();
    let at = fsb(&p, "add");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    // they pop out of + (the user's word of 2026-12-14: "+ button option should pop out as well")
    assert!(egui::Popup::is_any_open(&ctx), "+ pops out its menu");
    assert!(text_rect(&t, "New Playlist…").is_some() && text_rect(&t, "Happy").is_some(), "playlists and moods: {t:?}");
    back_gesture(&ctx, &mut p);
    assert!(!egui::Popup::is_any_open(&ctx) && p.full_screen.is_some(), "the back gesture closes the menu first");
    p.state.create_playlist("Road", &[playing.clone()], 0.0);
    settle(&ctx, &mut p);
    let at = fsb(&p, "add");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Road").is_some(), "the playlist is listed, ticked: {t:?}");
    let beside = pos2(W - 20.0, fsb(&p, "add").y - 30.0); // (right of the menu, between the song and the row)
    tap(&ctx, &mut p, beside);
    assert!(!egui::Popup::is_any_open(&ctx) && p.full_screen.is_some(), "a tap beside the menu closes it");
    // the queue at the foot takes the cover's place, and the back gesture brings the cover back
    let at = fsb(&p, "up_next");
    tap(&ctx, &mut p, at);
    assert!(p.full_screen.as_ref().is_some_and(|f| f.up_next && f.hits.up_next_panel.is_some()), "the queue button shows Up Next");
    back_gesture(&ctx, &mut p);
    assert!(p.full_screen.as_ref().is_some_and(|f| !f.up_next && f.hits.cover.is_some()), "the cover is back");

    // a tap on the jacket opens the album
    tap(&ctx, &mut p, cover);
    assert!(p.full_screen.is_none() && p.page == Page::Album(album), "a tap on the jacket opens its album");
    assert!(p.cover_win.is_none());

    // a swipe down leaves the full-screen player
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    swipe(&ctx, &mut p, cover, cover + vec2(0.0, 250.0), 8);
    assert!(p.full_screen.is_none(), "a swipe down leaves the full-screen player");

    // ---- Home's 3 x 3 grid (the user's ask of 2026-12-13): the songs played last, newest first
    // (Android 1.3.0, the user's report of 2026-12-15: "Recently played are all albums instead of
    // songs"); holding a jacket pins it (first, with a pin) or takes it off Home until it is
    // played again; a song's menu pins a song too
    let clock = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let start = clock() - 1000.0;
    // (the songs played above count as played now on a slow machine, where they ran long
    // enough: their plays are dropped, and nothing plays meanwhile)
    p.flush_listening();
    p.history.as_ref().unwrap().clear_history();
    // (Android 1.12.0: one song of each album, the one played last, so the others are not there)
    let (others, songs): (Vec<_>, Vec<_>) = songs.into_iter().enumerate().partition(|(i, _)| i % 2 == 0);
    let songs: Vec<String> = songs.into_iter().map(|(_, s)| s).collect();
    for (i, path) in others.iter().take(4) {
        let track = p.lib.track(path).unwrap().clone();
        assert!(p.history.as_ref().unwrap().add_play(&track, start - 100.0 + *i as f64, 30.0));
    }
    for (i, path) in songs.iter().take(8).enumerate() {
        let track = p.lib.track(path).unwrap().clone();
        assert!(p.history.as_ref().unwrap().add_play(&track, start + i as f64 * 10.0, 30.0));
    }
    p.history_gen += 1;
    let key = |_: &Player, i: usize| format!("song:{}", songs[i]);
    p.go(Page::Home);
    settle(&ctx, &mut p);
    let grid = |p: &Player| p.phone.home.iter().filter(|(k, _)| k.starts_with("album:") || k.starts_with("song:")).map(|(k, _)| k.clone()).collect::<Vec<_>>();
    let tile = |p: &Player, item: &str| p.phone.home.iter().find(|(k, _)| k == item).unwrap().1.center();
    assert_eq!(grid(&p), [7, 6, 5, 4, 3, 2, 1, 0].map(|i| key(&p, i)).to_vec(), "the songs played last, newest first");
    // a tap on one plays it, and songs like it (Android 1.15, `songslike115.rs`)
    let at = tile(&p, &key(&p, 5));
    tap(&ctx, &mut p, at);
    assert_eq!(now(&p), Some(songs[5].clone()), "a tap plays the song");
    assert!(p.queue_name.starts_with(crate::songslike::QUEUE), "{}", p.queue_name);
    if p.is_playing() {
        p.toggle_play();
    }
    // (the play just made is dropped, so that the grid stays as it was)
    p.flush_listening();
    p.history.as_ref().unwrap().clear_history();
    for (i, path) in songs.iter().take(8).enumerate() {
        let track = p.lib.track(path).unwrap().clone();
        assert!(p.history.as_ref().unwrap().add_play(&track, start + i as f64 * 10.0, 30.0));
    }
    p.history_gen += 1;
    settle(&ctx, &mut p);
    assert_eq!(grid(&p), [7, 6, 5, 4, 3, 2, 1, 0].map(|i| key(&p, i)).to_vec());
    let third = key(&p, 2);
    let at = tile(&p, &third);
    hold(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert_eq!(p.phone.home_menu.as_ref().map(|m| m.0.clone()), Some(third.clone()), "holding a jacket opens its sheet");
    let at = text_rect(&t, "Pin to Home").expect("Pin to Home").center();
    tap(&ctx, &mut p, at);
    assert!(p.phone.home_menu.is_none() && p.state.is_home_pinned(&third));
    assert_eq!(grid(&p)[0], third, "a pinned album comes first");
    let newest = key(&p, 7);
    let at = tile(&p, &newest);
    hold(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    let at = text_rect(&t, "Remove from Home").expect("Remove from Home").center();
    tap(&ctx, &mut p, at);
    assert!(!grid(&p).contains(&newest), "taken off Home: {:?}", grid(&p));
    let track = p.lib.track(&songs[7]).unwrap().clone();
    assert!(p.history.as_ref().unwrap().add_play(&track, clock() + 5.0, 30.0));
    p.history_gen += 1;
    settle(&ctx, &mut p);
    assert_eq!(grid(&p)[..2], [third.clone(), newest.clone()], "played again, it is back");
    // a song's menu: Pin to Home puts the song on the grid, after the song pinned first
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);
    let (pick, more) = p.phone.rows.iter().find(|(s, r, _)| r.top() > 120.0 && r.bottom() < 700.0 && format!("song:{s}") != third).map(|(s, _, m)| (s.clone(), m.center())).expect("a song's ⋮");
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    let at = text_rect(&t, "Pin to Home").expect("Pin to Home in the song's menu").center();
    tap(&ctx, &mut p, at);
    p.go(Page::Home);
    settle(&ctx, &mut p);
    assert_eq!(grid(&p)[..2], [third.clone(), format!("song:{pick}")], "{:?}", grid(&p));
    let at = tile(&p, &format!("song:{pick}"));
    tap(&ctx, &mut p, at);
    assert_eq!(now(&p), Some(pick.clone()), "a song's jacket plays it");
    assert!(p.phone.home.iter().all(|(k, _)| !k.starts_with("album:")), "no albums on the grid: {:?}", grid(&p));
    // the grid's second page (Android 1.3.0, the user's report of 2026-12-15: "I can't swipe
    // recently played's 2nd page"): a swipe to the left turns to it, one to the right turns back
    if p.is_playing() {
        p.toggle_play();
    }
    for (i, path) in songs.iter().enumerate().skip(8).take(10) {
        let track = p.lib.track(path).unwrap().clone();
        assert!(p.history.as_ref().unwrap().add_play(&track, clock() + 10.0 + i as f64, 30.0));
    }
    p.history_gen += 1;
    p.go(Page::Home);
    settle(&ctx, &mut p);
    let pages = grid(&p);
    assert_eq!(pages.len(), 9, "the first page's jackets: {pages:?}");
    let shown = |p: &Player, item: &str| p.phone.home.iter().any(|(k, r)| k == item && r.left() >= 0.0 && r.right() <= W);
    let at = tile(&p, &pages[4]);
    swipe(&ctx, &mut p, at, at - vec2(260.0, 0.0), 10);
    let second = grid(&p);
    assert!(second.len() >= 2 && !second.contains(&pages[4]), "a swipe to the left turns to the second page: {second:?}");
    assert!(second.iter().all(|k| shown(&p, k)), "the second page's jackets in full: {:?}", p.phone.home);
    let at = tile(&p, &second[0]);
    swipe(&ctx, &mut p, at, at + vec2(260.0, 0.0), 10);
    assert_eq!(grid(&p), pages, "a swipe to the right turns back");

    // ---- an album's page (the user's asks of 2026-12-13): no bar at the top, Back and ⋯ over
    // the cover, Play, Shuffle and +, its songs numbered; a tap plays the album from a song,
    // holding one chooses it; ⋯ opens the album's card (Like likes every song of it, More shows
    // the rest), + the card of playlists and moods; the artist's name opens the artist's page
    let album = p.lib.albums.iter().find(|a| a.title == "Album 03").unwrap().clone();
    let tracks: Vec<String> = album.tracks.iter().map(|t| t.path.clone()).collect();
    p.go(Page::Album(album.key.clone()));
    let t = settle(&ctx, &mut p);
    assert!(p.phone_hero() && text_rect(&t, "Album 03").is_some(), "the album's page");
    let back = p.phone.hit("back").expect("Back over the cover");
    assert!(back.top() < 30.0, "no bar over the cover: {back:?}");
    assert!(text_rect(&t, "1").is_some() && text_rect(&t, "2").is_some(), "the songs are numbered");
    let at = p.phone.hit("hero_play").unwrap().center();
    tap(&ctx, &mut p, at);
    assert_eq!(now(&p), Some(tracks[0].clone()), "Play plays the album");
    let row = p.phone.rows.iter().find(|(s, _, _)| *s == tracks[1]).expect("the second song's row").1.center();
    tap(&ctx, &mut p, row);
    assert_eq!(now(&p), Some(tracks[1].clone()), "a tap plays the album from that song");
    hold(&ctx, &mut p, row);
    assert!(p.phone_choosing() && p.selected_songs.contains(&tracks[1]), "holding the song just played chooses it");
    p.stop_choosing();
    let at = p.phone.hit("hero_more").unwrap().center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    // its options pop out of ⋯ (the user's word of 2026-12-14: "How about .. buttons popping")
    assert!(egui::Popup::is_any_open(&ctx), "⋯ pops out the album's options");
    for want in ["Album Properties…", "Acquire Metadata…", "Like", "Dislike", "Pin to Home", "More"] {
        assert!(text_rect(&t, want).is_some(), "{want} in the album's menu");
    }
    // (the page's + adds to a playlist; no Pin to Top or colour label on a phone)
    for gone in ["Add to Playlist or Mood…", "Pin to Top", "Colour Label"] {
        assert!(text_rect(&t, gone).is_none(), "{gone} in the album's menu");
    }
    assert!(text_rect(&t, "Tag Tools…").is_none() && text_rect(&t, "Burn to CD…").is_none(), "no desktop tools on a phone");
    tap(&ctx, &mut p, text_rect(&t, "Like").unwrap().center());
    assert!(tracks.iter().all(|x| p.state.is_liked(x)), "Like likes every song of the album");
    assert!(!egui::Popup::is_any_open(&ctx), "a choice closes the menu");
    let at = p.phone.hit("hero_more").unwrap().center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Unlike").is_some(), "the album is liked");
    tap(&ctx, &mut p, text_rect(&t, "More").unwrap().center());
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Get lyrics…").is_some() && egui::Popup::is_any_open(&ctx), "More shows the rest of the album's options in place");
    tap(&ctx, &mut p, pos2(30.0, 200.0)); // (the cover, beside the menu)
    assert!(!egui::Popup::is_any_open(&ctx), "a tap beside the menu closes it");
    let at = p.phone.hit("hero_add").unwrap().center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(egui::Popup::is_any_open(&ctx), "+ pops out the playlists and moods");
    assert!(text_rect(&t, "Happy").is_some(), "the moods");
    tap(&ctx, &mut p, text_rect(&t, "New Playlist…").unwrap().center());
    assert!(p.name_dialog.is_some(), "New Playlist… asks for its name");
    p.name_dialog = None;
    settle(&ctx, &mut p);
    let at = p.phone.hit("hero_artist").expect("the artist under the title").center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(matches!(&p.page, Page::Group(_, n) if n == "Band") && p.phone_hero(), "the artist's page: {:?}", p.page);
    assert!(text_rect(&t, "Album 00").is_some(), "the artist's albums");
    let at = p.phone.hit("hero_more").unwrap().center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(text_rect(&t, "Rename artist…").is_some() || text_rect(&t, "Rename album artist…").is_some(), "the artist's menu");
    back_gesture(&ctx, &mut p); // closes the menu, and stays
    assert!(!egui::Popup::is_any_open(&ctx) && p.phone_hero());
    let at = p.phone.hit("back").unwrap().center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Album(album.key.clone()), "Back goes back to the album");
    let _ = std::fs::remove_dir_all(&tmp);
}
