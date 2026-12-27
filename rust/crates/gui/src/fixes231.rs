//! 2.31 (issue #13, the user's asks of 2026-12-12 and 2026-12-13; the tests, Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens:
//!
//! * item 32: ← and → play the previous or the next song, ↑ and ↓ turn the volume up or
//!   down, but not while a text field or the Quality Check page has the keys, not with
//!   Ctrl, Cmd, Alt or Shift, and not when the jacket under the pointer turns with them.
//! * item 33: the full-screen player's cover is the jacket, which turns over to the album's
//!   songs with ← / →, a sideways drag or a sideways scroll; a click on the cover still
//!   opens the Cover window, and the album's name on the back opens the album.
//! * item 34: a featured artist is a link of its own, however "feat." is written.
//! * 1bu: synced lyrics start at the top after a song change, also when the change comes
//!   while the view still glides to a line, when the view was not drawn while the song
//!   changed, when the same song is played again, and after Previous goes back to the start.

use std::process::Command;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, Key, Modifiers, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};

use crate::player::{NpTab, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// 2.41.0 (the user's ask of 2026-12-22): the lyrics have their A− and A+ buttons, but no
/// "Synced lyrics  .lrc file" beside them.
fn no_lyrics_label(p: &Player, texts: &Texts) {
    assert!(p.np_hits.size_buttons.len() == 2 && texts.iter().any(|(t, ..)| t == "A+"), "the lyrics are shown");
    for label in ["Synced lyrics", ".lrc file"] {
        assert!(!texts.iter().any(|(t, ..)| t == label), "{label:?} is shown");
    }
}

/// Every text of a frame: (text, where it was drawn, the part of it shown).
type Texts = Vec<(String, Rect, Rect)>;

fn texts_of(out: &egui::FullOutput) -> Texts {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => {
                let r = Rect::from_min_size(t.pos, t.galley.size());
                out.push((t.galley.text().to_string(), r, r.intersect(clip)));
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
    v
}

fn isolate(tmp: &std::path::Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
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
    std::env::set_var(realhires::librarydata::LOCAL_ENV, tmp.join("library-data.json"));
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let texts = texts_of(&out);
    out.drop_without_applying_deltas();
    texts
}

fn settle(ctx: &egui::Context, p: &mut Player, frames: usize) -> Texts {
    for _ in 0..frames {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn key_with(k: Key, modifiers: Modifiers, repeat: bool) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat, modifiers }
}

fn key(k: Key) -> Event {
    key_with(k, Modifiers::NONE, false)
}

/// Keys pressed with the pointer at `at`, let go in the next frame (egui takes a press of a
/// key still down for a repeat), then a frame for what they did.
fn keys_at(ctx: &egui::Context, p: &mut Player, at: egui::Pos2, keys: Vec<Event>) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    let up: Vec<Event> = keys
        .iter()
        .filter_map(|e| match e {
            Event::Key { key, modifiers, .. } => Some(Event::Key { key: *key, physical_key: None, pressed: false, repeat: false, modifiers: *modifiers }),
            _ => None,
        })
        .collect();
    run(ctx, p, keys);
    run(ctx, p, up);
    settle(ctx, p, 1);
}

fn press(at: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
}

fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![press(at, true)]);
    run(ctx, p, vec![press(at, false)]);
    settle(ctx, p, 2);
}

fn drag(ctx: &egui::Context, p: &mut Player, from: egui::Pos2, dx: f32) {
    run(ctx, p, vec![Event::PointerMoved(from)]);
    run(ctx, p, vec![press(from, true)]);
    run(ctx, p, vec![Event::PointerMoved(from + vec2(dx / 2.0, 2.0))]);
    run(ctx, p, vec![Event::PointerMoved(from + vec2(dx, 3.0))]);
    run(ctx, p, vec![press(from + vec2(dx, 3.0), false)]);
    settle(ctx, p, 2);
}

fn sideways(ctx: &egui::Context, p: &mut Player, at: egui::Pos2, dx: f32) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    let e = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(dx, 0.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Default::default(),
    };
    run(ctx, p, vec![e]);
    settle(ctx, p, 20);
}

/// A player whose library holds `songs` (title, artist, album, seconds), each a quiet tone,
/// with `lyrics` written beside the songs whose title it names.  Returns the songs' paths in
/// the order given.
fn player(ctx: &egui::Context, tmp: &std::path::Path, songs: &[(&str, &str, &str, u32)], lyrics: &[(&str, &str)]) -> (Player, Vec<String>) {
    let music = tmp.join("Music");
    let mut paths = vec![];
    for (i, (title, artist, album, secs)) in songs.iter().enumerate() {
        let dir = music.join(album);
        std::fs::create_dir_all(&dir).unwrap();
        let out = realhires::paths::abspath(&dir.join(format!("{:02}.flac", i + 1)).to_string_lossy());
        let src = format!("sine=frequency={}:sample_rate=8000:duration={secs}", 220 + 20 * i);
        let meta = [format!("title={title}"), format!("artist={artist}"), format!("album={album}"), format!("track={}", i + 1)];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        if let Some((_, text)) = lyrics.iter().find(|(t, _)| t == title) {
            std::fs::write(realhires::lyrics::sidecar(&out, ".lrc"), text).unwrap();
        }
        paths.push(out);
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == songs.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    (p, paths)
}

fn now(p: &Player) -> String {
    p.now.as_ref().map(|n| n.path.clone()).unwrap_or_default()
}

/// Items 32 and 33.
#[test]
fn arrow_keys_and_the_full_screen_jacket_231() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-keys231-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let songs = [("Dusk", "Night Band", "Night Album", 30), ("Midnight", "Night Band", "Night Album", 30), ("Dawn", "Night Band", "Night Album", 30)];
    let (mut p, list) = player(&ctx, &tmp, &songs, &[]);
    p.play_list(list.clone(), Some(&list[0]), "Night Album");
    run_until(&ctx, &mut p, "playback", |p| p.engine.position().is_some());
    p.set_volume(0.5);
    let away = pos2(W - 40.0, 60.0); // over the page, away from any jacket
    settle(&ctx, &mut p, 2);

    // ---- item 32: → the next song, ← the one before, ↑ ↓ the volume
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowRight)]);
    assert_eq!(now(&p), list[1], "→ plays the next song");
    // held down: the key's repeats (egui marks a press of a key still down as one) skip no further
    run(&ctx, &mut p, vec![key(Key::ArrowRight)]);
    run(&ctx, &mut p, vec![key(Key::ArrowRight), key(Key::ArrowRight)]);
    run(&ctx, &mut p, vec![Event::Key { key: Key::ArrowRight, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
    settle(&ctx, &mut p, 1);
    assert_eq!(now(&p), list[2], "a held → skips one song");
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowLeft)]);
    assert_eq!(now(&p), list[1], "← plays the song before (the song had just begun)");
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowLeft)]);
    assert_eq!(now(&p), list[0], "← again, the one before that");
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowUp)]);
    assert!((p.state.volume - 0.55).abs() < 1e-9, "↑ turns it up a step: {}", p.state.volume);
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowDown), key_with(Key::ArrowDown, Modifiers::NONE, true)]);
    assert!((p.state.volume - 0.45).abs() < 1e-9, "↓ (held: on and on) turns it down: {}", p.state.volume);
    // with a modifier they are not the player's (Alt+← is Back, Cmd/Ctrl+→ the next song as before)
    keys_at(&ctx, &mut p, away, vec![key_with(Key::ArrowUp, Modifiers::SHIFT, false), key_with(Key::ArrowLeft, Modifiers::ALT, false)]);
    assert_eq!(now(&p), list[0], "Shift+↑ and Alt+← leave the song alone");
    assert!((p.state.volume - 0.45).abs() < 1e-9, "and the volume");
    // while a text field has the keys: its own
    #[allow(deprecated)]
    let search = egui::Id::new("player-search");
    ctx.memory_mut(|m| m.request_focus(search));
    settle(&ctx, &mut p, 1);
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowRight), key(Key::ArrowUp)]);
    assert_eq!(now(&p), list[0], "typing in the search box");
    assert!((p.state.volume - 0.45).abs() < 1e-9, "typing in the search box");
    ctx.memory_mut(|m| m.surrender_focus(search));
    settle(&ctx, &mut p, 1);
    // a widget given the keyboard with Tab: egui moves it on with the arrows (a slider steps)
    keys_at(&ctx, &mut p, away, vec![key(Key::Tab)]);
    assert!(ctx.memory(|m| m.focused()).is_some(), "Tab gives a widget the keyboard");
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowRight)]);
    assert_eq!(now(&p), list[0], "a widget has the keyboard");
    let focused = ctx.memory(|m| m.focused()).expect("a widget still has the keyboard");
    ctx.memory_mut(|m| m.surrender_focus(focused));
    settle(&ctx, &mut p, 1);
    // the Quality Check page keeps its own keys (↑ ↓ choose a file there)
    p.go(Page::Quality);
    settle(&ctx, &mut p, 2);
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowRight), key(Key::ArrowDown)]);
    assert_eq!(now(&p), list[0], "on Quality Check");
    assert!((p.state.volume - 0.45).abs() < 1e-9, "on Quality Check");
    p.go(Page::Albums);
    settle(&ctx, &mut p, 2);
    keys_at(&ctx, &mut p, away, vec![key(Key::ArrowRight)]);
    assert_eq!(now(&p), list[1], "and on the other pages again");

    // ---- Now Playing: with the pointer over the jacket, ← / → turn it and play nothing else
    p.go(Page::NowPlaying);
    p.np_songs = false;
    settle(&ctx, &mut p, 3);
    let cover = p.np_hits.cover.expect("Now Playing's cover");
    keys_at(&ctx, &mut p, cover.center(), vec![key(Key::ArrowRight)]);
    assert!(p.np_songs, "→ over the jacket turns it");
    assert_eq!(now(&p), list[1], "and plays no other song");
    keys_at(&ctx, &mut p, cover.center(), vec![key(Key::ArrowLeft)]);
    assert!(!p.np_songs && now(&p) == list[1], "← turns it back");

    // ---- item 33: the full-screen player's jacket
    p.toggle_full_screen();
    let texts = settle(&ctx, &mut p, 3);
    let fs_cover = p.full_screen.as_ref().and_then(|f| f.hits.cover).expect("the full-screen cover");
    assert_eq!(p.jacket.painted, Some(fs_cover), "the jacket is drawn in the full-screen player's square");
    assert_eq!(p.jacket.shows, "cover");
    assert!(texts.iter().any(|t| t.0 == "Midnight"), "the song's title at the bottom left");
    keys_at(&ctx, &mut p, fs_cover.center(), vec![key(Key::ArrowRight)]);
    let texts = settle(&ctx, &mut p, 2);
    assert!(p.np_songs && p.jacket.shows == "songs", "→ over the cover turns it: {}", p.jacket.shows);
    assert!(p.full_screen.is_some() && now(&p) == list[1], "still in full screen, the same song");
    for title in ["Dusk", "Midnight", "Dawn"] {
        let shown = texts.iter().filter(|t| t.0 == title && t.2.is_positive()).any(|t| fs_cover.contains_rect(t.2));
        assert!(shown, "the back lists {title:?}");
    }
    keys_at(&ctx, &mut p, fs_cover.center(), vec![key(Key::ArrowLeft)]);
    assert!(!p.np_songs && p.jacket.shows == "cover", "← turns it back");
    // a sideways drag across it, and a sideways scroll over it
    drag(&ctx, &mut p, fs_cover.center(), -fs_cover.width() * 0.6);
    assert!(p.np_songs, "a drag turns it");
    drag(&ctx, &mut p, fs_cover.center(), fs_cover.width() * 0.6);
    assert!(!p.np_songs, "and back");
    sideways(&ctx, &mut p, fs_cover.center(), -120.0);
    assert!(p.np_songs, "a sideways scroll turns it");
    sideways(&ctx, &mut p, fs_cover.center(), 120.0);
    assert!(!p.np_songs && p.full_screen.is_some());
    // a click on the cover opens the Cover window, over the full-screen player, as before
    assert!(p.cover_win.is_none());
    click(&ctx, &mut p, fs_cover.center());
    assert!(p.cover_win.is_some() && p.full_screen.is_some(), "the Cover window over full screen");
    p.cover_win = None;
    settle(&ctx, &mut p, 2);
    // away from the cover the arrows are the player's in full screen too
    let side = pos2(12.0, H / 2.0);
    keys_at(&ctx, &mut p, side, vec![key(Key::ArrowRight), key(Key::ArrowUp)]);
    assert_eq!(now(&p), list[2], "→ in full screen");
    assert!((p.state.volume - 0.5).abs() < 1e-9, "↑ in full screen: {}", p.state.volume);
    // the album's name on the back opens the album, leaving full screen
    keys_at(&ctx, &mut p, fs_cover.center(), vec![key(Key::ArrowRight)]);
    settle(&ctx, &mut p, 2);
    let album = p.jacket.links.iter().find(|(_, l)| *l == crate::pages::Link::Album).map(|(r, _)| *r).expect("the album's name on the back");
    click(&ctx, &mut p, album.center());
    assert!(p.full_screen.is_none(), "the link leaves full screen");
    assert!(matches!(p.page, Page::Album(_)), "and opens the album: {:?}", p.page);

    drop(p);
    std::env::remove_var("REALHIRES_NO_ANIMATION");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 1bu: synced lyrics start at the top after a song change.
#[test]
fn synced_lyrics_start_at_the_top_after_a_song_change_231() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-lyrics231-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let lrc = |name: &str| -> String { (0..120).map(|i| format!("[{:02}:{:02}.00]{name} line {i}\n", i / 60, i % 60)).collect() };
    let (a_lrc, b_lrc) = (lrc("Ash"), lrc("Birch"));
    let songs = [("Ash", "Tree Band", "Trees", 125), ("Birch", "Tree Band", "Trees", 125)];
    let (mut p, list) = player(&ctx, &tmp, &songs, &[("Ash", &a_lrc), ("Birch", &b_lrc)]);
    let (a, b) = (list[0].clone(), list[1].clone());
    let pause = |p: &mut Player| {
        if p.is_playing() {
            p.toggle_play();
        }
    };
    // which of `name`'s lines are in the lyrics' view, and whether line 0 is where the
    // current line is kept (the start)
    let view = |p: &Player, texts: &Texts, name: &str| -> (Vec<usize>, bool) {
        let lrect = p.np_hits.lyrics_rect.expect("the lyrics");
        let shown: Vec<usize> = (0..120).filter(|i| texts.iter().any(|t| t.0 == format!("{name} line {i}") && lrect.contains_rect(t.1))).collect();
        let first = texts.iter().find(|t| t.0 == format!("{name} line 0")).map(|t| t.1);
        let mid = p.np_hits.lyrics_mid.expect("the line kept level");
        (shown, first.is_some_and(|r| (r.center().y - mid).abs() < 20.0 && lrect.contains_rect(r)))
    };

    p.play_list(list.clone(), Some(&a), "Trees");
    run_until(&ctx, &mut p, "playback", |p| p.engine.position().is_some());
    pause(&mut p);
    p.go(Page::NowPlaying);
    p.np_tab = NpTab::Lyrics;
    let texts = settle(&ctx, &mut p, 4);
    assert!(view(&p, &texts, "Ash").1, "Ash starts at the top");
    // the current line is followed
    p.seek(60.0);
    let texts = settle(&ctx, &mut p, 40);
    let (shown, top) = view(&p, &texts, "Ash");
    assert!(shown.contains(&60) && !shown.contains(&0) && !top, "line 60 followed: {shown:?}");

    // ---- the next song while the view still glides to a new line
    p.seek(90.0);
    run(&ctx, &mut p, vec![]); // the glide to line 90 begins
    p.next();
    run_until(&ctx, &mut p, "the next song", |p| p.now.as_ref().is_some_and(|n| n.path == b));
    pause(&mut p);
    let texts = settle(&ctx, &mut p, 40);
    let (shown, top) = view(&p, &texts, "Birch");
    assert!(top, "Birch starts at the top, although Ash's view was still gliding: {shown:?}");

    // ---- a song that changed while the view was not drawn (in the full-screen player)
    p.seek(80.0);
    let texts = settle(&ctx, &mut p, 40);
    no_lyrics_label(&p, &texts);
    assert!(view(&p, &texts, "Birch").0.contains(&80), "line 80 followed");
    p.toggle_full_screen();
    if let Some(fs) = p.full_screen.as_mut() {
        fs.lyrics = true;
    }
    let texts = settle(&ctx, &mut p, 10);
    no_lyrics_label(&p, &texts);
    p.play_list(list.clone(), Some(&a), "Trees");
    run_until(&ctx, &mut p, "Ash again", |p| p.now.as_ref().is_some_and(|n| n.path == a));
    pause(&mut p);
    settle(&ctx, &mut p, 10);
    p.leave_full_screen();
    let texts = settle(&ctx, &mut p, 40);
    assert_eq!(p.page, Page::NowPlaying);
    let (shown, top) = view(&p, &texts, "Ash");
    assert!(top, "back on Now Playing, Ash starts at the top, not where Birch was: {shown:?}");

    // ---- the same song played again
    p.seek(70.0);
    let texts = settle(&ctx, &mut p, 40);
    assert!(view(&p, &texts, "Ash").0.contains(&70));
    p.play_list(vec![a.clone()], Some(&a), "Again");
    run_until(&ctx, &mut p, "the song again", |p| p.engine.position().is_some_and(|x| x < 5.0));
    pause(&mut p);
    let texts = settle(&ctx, &mut p, 40);
    let (shown, top) = view(&p, &texts, "Ash");
    assert!(top, "played again, it starts at the top: {shown:?}");

    // ---- Previous after the first seconds: back to the start of the song, and of its lyrics
    p.seek(70.0);
    let texts = settle(&ctx, &mut p, 40);
    assert!(view(&p, &texts, "Ash").0.contains(&70));
    p.previous();
    let texts = settle(&ctx, &mut p, 40);
    let (shown, top) = view(&p, &texts, "Ash");
    assert!(top, "Previous goes back to the first line: {shown:?}");

    drop(p);
    std::env::remove_var("REALHIRES_NO_ANIMATION");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Item 34: a featured artist is a link of its own.
#[test]
fn featured_artists_are_links_of_their_own_231() {
    use crate::leaderboard::Link as StatsLink;
    use crate::pages::Link;
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-feat231-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    // the user's field, written without spaces around "feat.", and a featured artist in
    // full-width brackets
    let night = "25時、ナイトコードで。feat.朝比奈まふゆ&暁山瑞希&初音ミク";
    let rain = "Drake（feat. Rihanna）";
    let songs = [("Night Code", night, "Night", 3), ("Rain", rain, "Weather", 3), ("Solo", "初音ミク", "Solo", 3)];
    let (mut p, list) = player(&ctx, &tmp, &songs, &[]);
    let four = ["25時、ナイトコードで。", "朝比奈まふゆ", "暁山瑞希", "初音ミク"];
    let names: Vec<String> = p.lib.artists.iter().map(|g| g.name.clone()).collect();
    for n in four.iter().chain(&["Drake", "Rihanna"]) {
        assert!(names.iter().any(|x| x == n), "{n:?} has a page among {names:?}");
    }
    assert!(!names.iter().any(|x| x.contains("feat")), "no page for a whole field: {names:?}");
    // Your Stats, Most Played and the calendar: each artist of the field its own link
    let spans = p.artist_spans(night, night, None);
    let linked: Vec<(&str, Option<StatsLink>)> = spans.iter().map(|(a, b, l)| (&night[*a..*b], l.clone())).collect();
    let want: Vec<(&str, Option<StatsLink>)> = four.iter().map(|n| (*n, Some(StatsLink::Open(Page::Group("artists", n.to_string()))))).collect();
    assert_eq!(linked, want);
    let spans = p.artist_spans(rain, rain, None);
    assert_eq!(spans.iter().map(|(a, b, _)| &rain[*a..*b]).collect::<Vec<_>>(), ["Drake", "Rihanna"]);
    // Now Playing: four links, and a click on a featured one opens its page
    p.play_list(vec![list[0].clone()], Some(&list[0]), "Night");
    run_until(&ctx, &mut p, "playback", |p| p.engine.position().is_some());
    p.go(Page::NowPlaying);
    settle(&ctx, &mut p, 3);
    let artists: Vec<String> = p.np_hits.links.iter().filter_map(|(_, l)| if let Link::Artist(n) = l { Some(n.clone()) } else { None }).collect();
    assert_eq!(artists, four, "a link per artist on Now Playing");
    let mizuki = p.np_hits.links.iter().find(|(_, l)| *l == Link::Artist("暁山瑞希".into())).map(|(r, _)| *r).unwrap();
    click(&ctx, &mut p, mizuki.center());
    assert_eq!(p.page, Page::Group("artists", "暁山瑞希".into()), "the featured artist's page");

    drop(p);
    std::env::remove_var("REALHIRES_NO_ANIMATION");
    let _ = std::fs::remove_dir_all(&tmp);
}
