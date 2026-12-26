//! Issue #13 item 31 in the player (the test), headlessly: where the system has a web view
//! (`webview::fake::AVAILABLE`), Watch Music Video opens the Music Video window instead of the
//! browser beside the song playing; the window has a place for the page inside it, the page
//! hides while another window lies over it, a second song's search takes the window over, Open
//! in Browser hands the page to the browser and closes it, and Esc closes it too.  2.54: a song's
//! own video takes the place of its cover instead, on Now Playing and in the full-screen player.
//! 2.57 (what is heard, the small window, video files): `video257.rs`.
//! The real view is tested by `tests/webview_window.rs`.

use egui::{pos2, vec2, Event, PointerButton, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::time::{Duration, Instant};

use crate::player::{NpMode, Page, Player};
use crate::videowin::{Heard, Where};
use crate::web::fake;
use crate::webview::{Said, Show};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// One frame, as `GuiApp::ui()` draws it: the texts, and where the page goes.
pub fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> (Vec<(String, Rect)>, Option<Rect>) {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let mut page = None;
    let out = ctx.run_ui(raw, |ui| {
        p.ui(ui);
        page = p.video_win.as_ref().and_then(|w| w.page);
        p.place_video(ui.ctx(), None);
    });
    let mut v = vec![];
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    (v, page)
}

pub fn settle(ctx: &egui::Context, p: &mut Player) -> (Vec<(String, Rect)>, Option<Rect>) {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

pub fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// A player with these songs of Band, 30 seconds each, playing into a timer that it has for itself
/// (as bit-perfect playback has a device); the first has synced lyrics.
pub fn player(name: &str, titles: &[&str]) -> (std::path::PathBuf, egui::Context, Player, Vec<String>) {
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let files: Vec<String> = titles
        .iter()
        .enumerate()
        .map(|(n, t)| {
            let out = music.join(format!("{t}.flac")).to_string_lossy().into_owned();
            let (title, track) = (format!("title={t}"), format!("track={}", n + 1));
            let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=sample_rate=8000:duration=30", "-metadata", &title, "-metadata", "artist=Band", "-metadata", "album=One", "-metadata", &track, &out];
            assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
            realhires::paths::abspath(&out)
        })
        .collect();
    std::fs::write(music.join(format!("{}.lrc", titles[0])), "[00:01.00]First line\n[00:20.00]Second line\n").unwrap();
    let ctx = egui::Context::default();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.bit_perfect = true;
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == titles.len() && !p.library_updating());
    (tmp, ctx, p, files)
}

pub fn done(tmp: std::path::PathBuf, p: Player) {
    i18n::set_thread_language("en");
    crate::webview::fake::AVAILABLE.with(|a| a.set(false));
    std::env::remove_var(realhires::trash::TRASH_ENV);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

pub fn shown(t: &[(String, Rect)], s: &str) -> bool {
    t.iter().any(|(x, _)| x == s)
}

pub fn at(t: &[(String, Rect)], s: &str) -> Rect {
    t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("no {s:?} in {t:?}")).1
}

pub fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

pub fn escape(ctx: &egui::Context, p: &mut Player) {
    run(ctx, p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
}

pub fn window() -> Rect {
    Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))
}

#[test]
fn video_31_plays_inside_the_player_where_the_system_can() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, ctx, mut p, files) = player("video31", &["Alpha", "Bravo"]);

    // ---- without a web view (Linux): the browser, no window
    let opened = fake::opened().len();
    p.watch_music_video(&files[0]);
    assert_eq!(fake::opened().len(), opened + 1);
    assert!(p.video_win.is_none());

    // ---- with one: the window, beside the song, which plays on (2.57)
    crate::webview::fake::AVAILABLE.with(|a| a.set(true));
    p.play_list(files.clone(), Some(&files[0]), "All Songs");
    run_until(&ctx, &mut p, "the song playing", |p| p.is_playing() && p.engine.position().unwrap_or(0.0) > 0.2);
    assert!(p.engine.has_output());
    p.watch_music_video(&files[0]);
    let (t, page) = settle(&ctx, &mut p);
    assert_eq!(fake::opened().len(), opened + 1, "no browser");
    assert!(p.is_playing() && p.engine.has_output() && !p.engine.is_silent(), "the song plays on");
    assert!(!shown(&t, "Hear the Video"), "no video is chosen yet: {t:?}");
    assert!(shown(&t, "Music Video") && shown(&t, "Open in Browser") && shown(&t, "Alpha — Band"), "{t:?}");
    let page = page.expect("a place for the page");
    assert!(window().contains_rect(page), "{page:?}");
    assert!(page.width() > 700.0 && page.height() > 400.0, "{page:?}");
    assert!(at(&t, "Open in Browser").bottom() < page.top(), "nothing of the window lies under the page");
    assert!(!p.video_win.as_ref().unwrap().covered);

    // ---- another window of the player over it: the page hides, and comes back
    p.show_log();
    settle(&ctx, &mut p);
    assert!(p.video_win.as_ref().unwrap().covered, "the log lies over the page");
    p.log_win = None;
    settle(&ctx, &mut p);
    assert!(!p.video_win.as_ref().unwrap().covered);

    // ---- another song's search takes the window over, and that song plays
    p.watch_music_video(&files[1]);
    let (t, _) = settle(&ctx, &mut p);
    assert!(shown(&t, "Bravo — Band") && p.is_playing() && p.now.as_ref().unwrap().path == files[1]);
    let search = p.music_video_url(&files[1]).unwrap();
    assert_eq!(p.video_win.as_ref().unwrap().shown(), Show::Address(search.clone()));

    // ---- Open in Browser: the song pauses and leaves the sound device to the browser (the user's
    // report of 2026-12-25: bit-perfect playback kept it, so a video had no sound)
    click(&ctx, &mut p, at(&t, "Open in Browser").center());
    assert!(p.video_win.is_none());
    assert_eq!(fake::opened().last(), Some(&search));
    assert!(!p.is_playing() && !p.engine.has_output());

    // ---- Esc closes it, and the song plays on; Play and Pause leave it open
    p.watch_music_video(&files[1]);
    settle(&ctx, &mut p);
    assert!(p.is_playing() && p.engine.has_output(), "it took its device back");
    escape(&ctx, &mut p);
    assert!(p.video_win.is_none() && p.is_playing());
    p.watch_music_video(&files[1]);
    settle(&ctx, &mut p);
    p.toggle_play();
    settle(&ctx, &mut p);
    assert!(p.video_win.is_some() && !p.is_playing());
    p.toggle_play();
    assert!(p.video_win.is_some() && p.is_playing());

    // ---- 2.54: a video chosen in the search is shown in place of the cover, and stays the song's
    p.watch_music_video(&files[1]);
    let (t, _) = settle(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Show in Place of the Cover").center());
    assert_eq!(p.video_win.as_ref().unwrap().place, Where::Window, "greyed out on the search");
    p.video_win.as_mut().unwrap().url = "https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=RD1".into();
    let (t, _) = settle(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Show in Place of the Cover").center());
    assert!(p.video_in_cover(&files[1]) && p.page == Page::NowPlaying);
    assert_eq!(p.state.video_urls.get(&files[1]).map(String::as_str), Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));

    // ---- Japanese
    i18n::set_thread_language("日本語");
    for s in ["Music Video", "Open in Browser", "Show in Place of the Cover", "Back to the Cover", "The video is shown again once nothing lies over it.", "This video plays only on YouTube's own page."] {
        assert_ne!(i18n::tr(s), s);
    }
    done(tmp, p);
}

/// 2.54 (the user's ask of 2026-12-25: "allow user to watch music video within the player, it
/// should replace jacket").
#[test]
fn a_songs_own_video_takes_the_place_of_its_cover_254() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, ctx, mut p, files) = player("video254", &["Alpha", "Bravo", "Charlie"]);
    crate::webview::fake::AVAILABLE.with(|a| a.set(true));
    let [alpha, _, charlie] = [&files[0], &files[1], &files[2]];
    let code = r#"<iframe width="560" height="315" src="https://www.youtube.com/embed/dQw4w9WgXcQ?si=a&amp;start=43" title="YouTube video player" allowfullscreen></iframe>"#;
    p.set_video_url(charlie, code).unwrap();
    p.set_video_url(alpha, "https://player.vimeo.com/video/1").unwrap();

    // ---- a song that is not the one playing: it plays (2.57), and Now Playing shows it with the
    // video where its cover is; the songs that were to come still are
    p.play_list(files.clone(), Some(alpha), "All Songs");
    run_until(&ctx, &mut p, "the song playing", |p| p.is_playing() && p.engine.position().unwrap_or(0.0) > 0.2);
    p.go(Page::AllSongs);
    p.watch_music_video(charlie);
    let (t, page) = settle(&ctx, &mut p);
    assert!(p.page == Page::NowPlaying && p.now.as_ref().unwrap().path == *charlie);
    assert!(p.is_playing() && p.engine.has_output() && !p.engine.is_silent());
    assert_eq!(p.queue.as_ref().unwrap().up_next(5).first(), Some(&files[1]), "Bravo still follows");
    let page = page.expect("the video's place");
    let wide = |r: Rect| (r.width() / r.height() - 16.0 / 9.0).abs() < 0.03;
    assert!(window().contains_rect(page) && wide(page) && page.width() > 480.0, "{page:?}");
    assert_eq!(p.np_hits.cover, Some(page));
    let title = t.iter().find(|(s, r)| s == "Charlie" && r.top() > page.bottom()).expect("the title under it").1;
    assert!(title.top() < page.bottom() + 40.0 && (title.center().x - page.center().x).abs() < 2.0, "{title:?} {page:?}");
    assert!(at(&t, "Back to the Cover").bottom() < page.top() && at(&t, "Open in Browser").bottom() < page.top());
    assert!(!p.video_win.as_ref().unwrap().covered, "nothing lies over it");
    let Show::Page(html) = p.video_win.as_ref().unwrap().shown() else { panic!("YouTube's player for other sites") };
    assert!(html.contains("videoId: 'dQw4w9WgXcQ'") && html.contains("start: 43,") && html.contains("lang=\"en\"") && !html.contains("{id}"), "{html}");

    // ---- another window over it: it hides
    p.show_log();
    settle(&ctx, &mut p);
    assert!(p.video_win.as_ref().unwrap().covered);
    p.log_win = None;
    settle(&ctx, &mut p);
    assert!(!p.video_win.as_ref().unwrap().covered);

    // ---- its owner lets it play on YouTube only: YouTube's own page of it, and a line that says so
    p.video_win.as_ref().unwrap().tell.send(Heard::Said(Said::Refused(150))).unwrap();
    let (t, page) = settle(&ctx, &mut p);
    assert!(shown(&t, "This video plays only on YouTube's own page."), "{t:?}");
    // (from the second of the song: 43 is its first)
    let Show::Address(url) = p.video_win.as_ref().unwrap().shown() else { panic!("YouTube's page") };
    let start: u32 = url.strip_prefix("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=").and_then(|t| t.strip_suffix('s')).unwrap().parse().unwrap();
    assert!((43..43 + 30).contains(&start), "{url}");
    assert!(window().contains_rect(page.unwrap()) && !wide(page.unwrap()), "room for the page around it: {page:?}");

    // ---- Watch Music Video again, or Back to the Cover, or Esc: the cover
    let (button, _) = p.np_hits.video.unwrap();
    click(&ctx, &mut p, button.center());
    let (t, _) = settle(&ctx, &mut p);
    assert!(p.video_win.is_none() && !shown(&t, "Back to the Cover") && p.now.as_ref().unwrap().path == *charlie);
    let cover = p.np_hits.cover.unwrap();
    assert!((cover.width() - cover.height()).abs() < 0.5);
    let (button, _) = p.np_hits.video.unwrap();
    click(&ctx, &mut p, button.center());
    let (t, _) = settle(&ctx, &mut p);
    assert!(p.video_in_cover(charlie) && !p.video_win.as_ref().unwrap().refused, "asked again: the owner may allow it now");
    click(&ctx, &mut p, at(&t, "Back to the Cover").center());
    assert!(p.video_win.is_none());
    p.watch_music_video(charlie);
    settle(&ctx, &mut p);
    escape(&ctx, &mut p);
    assert!(p.video_win.is_none() && p.page == Page::NowPlaying);

    // ---- Next while a video is shown plays the next song, with its cover
    p.watch_music_video(charlie);
    settle(&ctx, &mut p);
    p.next();
    assert!(p.video_win.is_none() && p.is_playing() && p.now.as_ref().unwrap().path == files[1]);

    // ---- beside synced lyrics, also when Lyrics only was on: it comes back with the cover's end
    p.play_list(files.clone(), Some(alpha), "All Songs");
    p.lyrics_wide = true;
    run_until(&ctx, &mut p, "the song playing", |p| p.is_playing());
    settle(&ctx, &mut p);
    assert_eq!(p.np_mode(), NpMode::Wide);
    p.watch_music_video(alpha);
    let (_, page) = settle(&ctx, &mut p);
    let (page, lyrics) = (page.expect("the video beside the lyrics"), p.np_hits.lyrics_rect.expect("the lyrics"));
    assert_eq!(p.np_mode(), NpMode::Halves);
    assert!(page.right() < lyrics.left() && page.height() >= 200.0 && window().contains_rect(page), "{page:?} {lyrics:?}");
    assert_eq!(p.video_win.as_ref().unwrap().shown(), Show::Address("https://player.vimeo.com/video/1".into()));
    p.close_video();
    assert_eq!(p.np_mode(), NpMode::Wide);
    p.watch_music_video(alpha);
    p.toggle_lyrics_wide();
    assert!(p.video_win.is_none() && p.np_mode() == NpMode::Wide, "Lyrics only: no room for a video");
    p.lyrics_wide = false;

    // ---- the full-screen player: in its cover's place too, beside the lyrics and alone
    p.watch_music_video(alpha);
    p.toggle_full_screen();
    let (t, page) = settle(&ctx, &mut p);
    assert!(p.full_screen.is_some() && window().contains_rect(page.expect("in full screen")) && shown(&t, "Back to the Cover"));
    assert!(!p.video_win.as_ref().unwrap().covered);
    escape(&ctx, &mut p);
    assert!(p.video_win.is_none() && p.full_screen.is_some(), "the video first");
    p.watch_music_video(charlie);
    let (_, page) = settle(&ctx, &mut p);
    assert!(p.full_screen.is_some() && page.expect("without lyrics").width() > 600.0, "{page:?}");
    // the address taken away: the cover
    p.set_video_url(charlie, "").unwrap();
    assert!(p.video_win.is_none());

    // ---- the songs go to a device chosen in Settings, the video to the computer's default one
    p.scanner.cfg.output_device = "FiiO".into();
    p.watch_music_video(alpha);
    p.video_win.as_ref().unwrap().tell.send(Heard::Output("Speakers".into())).unwrap();
    let (t, _) = settle(&ctx, &mut p);
    let note = "The video is heard on Speakers, this computer's default output.";
    assert!(!shown(&t, note), "the song is heard: {t:?}");
    p.hear_video(true);
    let (t, _) = settle(&ctx, &mut p);
    assert!(shown(&t, "The video is heard on Speakers, this computer's default output."), "{t:?}");
    done(tmp, p);
}
