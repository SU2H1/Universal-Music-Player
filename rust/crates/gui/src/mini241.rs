//! 2.41, the mini player (the tests; `miniplayer.rs`), headlessly and as eframe runs it: the big
//! window's passes in 1024 x 768 or 1280 x 840, and the mini player's own passes through the
//! callback the big window leaves for it.
//!
//! * it opens from Now Playing in every layout, and from the playback bar where there is room;
//! * its window stays on top, has no title bar, and opens inside the big window's corner;
//! * the cover, the title, the artists and the lyric line of now, following the song by itself;
//! * Play/Pause, Next, Previous, a click on the position, Space, Show the player, Close;
//! * all of it goes on while the big window is minimised;
//! * opened in the full-screen player, it leaves full screen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect, ViewportCommand, ViewportId, ViewportInfo, WindowLevel};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};

use crate::miniplayer::{bar_has_room, line_at, MiniLyrics, SIZE};
use crate::player::{Page, Player};

type Callback = Arc<egui::DeferredViewportUiCallback>;

fn isolate(tmp: &Path) {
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
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
    std::env::remove_var(realhires::genremap::ENV);
}

/// The app with its two windows.
struct App {
    ctx: egui::Context,
    p: Player,
    size: egui::Vec2,
    minimized: bool,
    /// the mini player's window, as the big window's last pass left it
    mini: Option<(egui::ViewportBuilder, Callback)>,
    /// every window after the big window's last pass
    windows: Vec<ViewportId>,
    /// what the big window was told
    told: Vec<ViewportCommand>,
}

fn texts_of(out: &egui::FullOutput) -> Vec<String> {
    fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    v
}

impl App {
    fn infos(&self) -> egui::ViewportIdMap<ViewportInfo> {
        let at = Rect::from_min_size(pos2(100.0, 50.0), self.size);
        let info = ViewportInfo { minimized: Some(self.minimized), occluded: Some(false), outer_rect: (!self.minimized).then_some(at), ..Default::default() };
        let mut m: egui::ViewportIdMap<ViewportInfo> = std::iter::once((ViewportId::ROOT, info)).collect();
        if self.mini.is_some() {
            m.insert(mini_id(), ViewportInfo { minimized: Some(false), ..Default::default() });
        }
        m
    }

    /// A pass of the big window: `logic()` and then `ui()`, as eframe calls them.
    fn frame(&mut self, events: Vec<Event>) -> Vec<String> {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), viewports: self.infos(), events, ..Default::default() };
        let ctx = self.ctx.clone();
        let p = &mut self.p;
        let mut out = ctx.run_ui(raw, |ui| {
            p.logic(ui.ctx());
            p.ui(ui);
        });
        self.mini = out.viewport_output.get(&mini_id()).and_then(|v| Some((v.builder.clone(), v.viewport_ui_cb.clone()?)));
        self.windows = out.viewport_output.keys().copied().collect();
        self.told.extend(out.viewport_output.get_mut(&ViewportId::ROOT).map(|v| std::mem::take(&mut v.commands)).unwrap_or_default());
        let t = texts_of(&out);
        out.drop_without_applying_deltas();
        t
    }

    /// A pass of the mini player's window.
    fn mini_frame(&mut self, events: Vec<Event>) -> Vec<String> {
        let (_, cb) = self.mini.clone().expect("the mini player is open");
        let raw = egui::RawInput {
            viewport_id: mini_id(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            viewports: self.infos(),
            events,
            ..Default::default()
        };
        let out = self.ctx.clone().run_ui(raw, |ui| cb(ui));
        let t = texts_of(&out);
        out.drop_without_applying_deltas();
        t
    }

    fn settle(&mut self) -> Vec<String> {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        self.settle();
    }

    /// A click in the mini player, and what the big window's next passes make of it.
    fn mini_click(&mut self, at: Pos2) {
        self.mini_frame(vec![]);
        self.mini_frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.mini_frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        self.settle();
    }

    fn mini_button(&mut self, name: &str) -> Pos2 {
        self.mini_frame(vec![]);
        let hits = self.p.mini_hits();
        hits.buttons.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no {name}: {hits:?}")).1.center()
    }

    fn playing(&self) -> String {
        self.p.now.as_ref().map(|n| n.path.clone()).unwrap_or_default()
    }

    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut App) -> bool) {
        let t0 = Instant::now();
        while !done(self) {
            assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn mini_id() -> ViewportId {
    crate::miniplayer::id(1.0)
}

fn start(name: &str, size: egui::Vec2) -> (PathBuf, Vec<String>, App) {
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-mini241-{name}-{}", std::process::id()));
    isolate(&tmp);
    let dir = tmp.join("Music").join("Weather");
    std::fs::create_dir_all(&dir).unwrap();
    let mut songs = vec![];
    for (n, title) in ["Cold Rain", "Blue Moon", "Warm Wind"].iter().enumerate() {
        let path = realhires::paths::abspath(&dir.join(format!("0{} {title}.flac", n + 1)).to_string_lossy());
        let src = format!("sine=frequency={}:sample_rate=8000:duration=120", 300 + 50 * n);
        let meta = [format!("title={title}"), "artist=Ben Brook".into(), "album=Weather".into(), format!("track={}", n + 1)];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&path);
        assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        songs.push(path);
    }
    std::fs::write(Path::new(&songs[0]).with_extension("lrc"), "[00:00.00]First line of the rain\n[01:00.00]Second line of the rain\n").unwrap();
    std::fs::write(Path::new(&songs[2]).with_extension("txt"), "Words without times\n").unwrap();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    let p = Player::new(&ctx, cfg, vec![]);
    let mut app = App { ctx, p, size, minimized: false, mini: None, windows: vec![], told: vec![] };
    app.wait("the library", |a| a.p.lib.tracks.len() == 3 && !a.p.library_updating());
    (tmp, songs, app)
}

fn has(texts: &[String], text: &str) -> bool {
    texts.iter().any(|t| t == text)
}

#[test]
fn the_line_of_now_242() {
    i18n::set_thread_language("English");
    let l = MiniLyrics::Synced(vec![(2000, "One".into()), (4000, " ".into()), (6000, "Two".into())]);
    // before the first line: that line, not sung yet
    assert_eq!(line_at(&l, 0.0), ("One".into(), false, Some(Duration::from_millis(2001))));
    assert_eq!(line_at(&l, 2.5), ("One".into(), true, Some(Duration::from_millis(1501))));
    assert_eq!(line_at(&l, 4.0), ("…".into(), true, Some(Duration::from_millis(2001))));
    assert_eq!(line_at(&l, 100.0), ("Two".into(), true, None));
    assert_eq!(line_at(&MiniLyrics::Synced(vec![]), 1.0).0, "…");
    assert_eq!(line_at(&MiniLyrics::None, 1.0), ("This song has no lyrics".into(), false, None));
    assert_eq!(line_at(&MiniLyrics::Plain, 1.0), ("This song's lyrics are not synced".into(), false, None));
    assert_eq!(line_at(&MiniLyrics::Instrumental, 1.0), ("Instrumental".into(), false, None));
    assert!(bar_has_room(800.0, 300.0) && !bar_has_room(544.0, 300.0));
}

#[test]
fn the_mini_player_242() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, songs, mut a) = start("play", vec2(1280.0, 840.0));
    // the playback bar's button opens it, with nothing playing yet
    a.settle();
    assert!(a.mini.is_none());
    let bar = a.p.mini.bar.expect("the playback bar has room for the button");
    a.click(bar.center());
    let (window, _) = a.mini.clone().expect("the button opened the mini player");
    assert_eq!(window.window_level, Some(WindowLevel::AlwaysOnTop));
    assert_eq!((window.decorations, window.resizable), (Some(false), Some(false)));
    let at = Rect::from_min_size(window.position.expect("a place"), SIZE);
    assert!(Rect::from_min_size(pos2(100.0, 50.0), a.size).contains_rect(at), "inside the big window: {at:?}");
    assert!(has(&a.mini_frame(vec![]), "Nothing is playing"));

    // a song with synced lyrics
    a.p.play_list(songs.clone(), Some(&songs[0]), "Weather");
    a.wait("the song", |a| a.p.is_playing() && a.p.engine.position().unwrap_or(0.0) > 0.0);
    a.settle();
    let t = a.mini_frame(vec![]);
    assert!(has(&t, "Cold Rain") && has(&t, "Ben Brook") && has(&t, "First line of the rain"), "{t:?}");
    for (name, r) in &a.p.mini_hits().buttons {
        assert!(Rect::from_min_size(Pos2::ZERO, SIZE).contains_rect(*r), "{name} is inside: {r:?}");
    }
    // the window keeps its place while it is open
    assert_eq!(a.mini.as_ref().unwrap().0.position, window.position);
    // and the logo it opened with (another `Arc` would be set again in every pass)
    let logo = |b: &egui::ViewportBuilder| b.icon.clone().expect("the app's logo");
    assert!(std::sync::Arc::ptr_eq(&logo(&a.mini.as_ref().unwrap().0), &logo(&window)));

    // a click on the position: the other line
    let seek = a.p.mini_hits().seek.unwrap();
    a.mini_click(pos2(seek.left() + seek.width() * 0.75, seek.center().y));
    a.wait("the jump", |a| (85.0..100.0).contains(&a.p.engine.position().unwrap_or(0.0)));
    a.settle();
    assert!(has(&a.mini_frame(vec![]), "Second line of the rain"));

    // Pause and Play, and Space
    let play = a.mini_button("play");
    a.mini_click(play);
    assert!(!a.p.is_playing(), "paused");
    for pressed in [true, false] {
        a.mini_frame(vec![Event::Key { key: egui::Key::Space, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
    a.settle();
    assert!(a.p.is_playing(), "Space plays on");

    // the big window minimised: the mini player goes on, its buttons too
    a.minimized = true;
    let t = a.settle();
    assert!(t.is_empty(), "the hidden window draws nothing: {t:?}");
    let next = a.mini_button("next");
    a.mini_click(next);
    assert_eq!(a.playing(), songs[1]);
    let t = a.mini_frame(vec![]);
    assert!(has(&t, "Blue Moon") && has(&t, "This song has no lyrics"), "{t:?}");
    let next = a.mini_button("next");
    a.mini_click(next);
    let t = a.mini_frame(vec![]);
    assert!(has(&t, "Warm Wind") && has(&t, "This song's lyrics are not synced"), "{t:?}");
    a.wait("the start of the song", |a| a.p.engine.position().is_some_and(|s| s < 3.0));
    let previous = a.mini_button("previous");
    a.mini_click(previous);
    assert_eq!(a.playing(), songs[1]);

    // Show the player: the big window comes back
    a.told.clear();
    let show = a.mini_button("show");
    a.mini_click(show);
    assert!(a.told.contains(&ViewportCommand::Minimized(false)) && a.told.contains(&ViewportCommand::Focus), "{:?}", a.told);
    a.minimized = false;
    assert!(a.mini.is_some(), "it stays open");

    // another text size: a window of its own, at that size
    a.p.scanner.cfg.text_size = 125;
    a.settle();
    let ids: Vec<ViewportId> = [1.0, 1.25].map(crate::miniplayer::id).to_vec();
    assert!(a.mini.is_none() && a.windows.contains(&ids[1]) && !a.windows.contains(&ids[0]), "{:?}", a.windows);
    a.p.scanner.cfg.text_size = 100;
    a.settle();
    assert!(a.mini.is_some());

    // Close, and the song goes on
    let close = a.mini_button("close");
    a.mini_click(close);
    assert!(a.mini.is_none() && !a.p.mini.open);
    assert!(a.p.is_playing(), "the song goes on");
    drop(a);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Every layout has the button: on Now Playing also in a narrow window, where the playback bar
/// has no room for it, and in the full-screen player, which it leaves.
#[test]
fn every_layout_opens_the_mini_player_242() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, songs, mut a) = start("layouts", vec2(1024.0, 768.0));
    a.p.play_list(songs.clone(), Some(&songs[0]), "Weather");
    for style in realhires::layout::STYLES {
        a.p.change_layout("style", realhires::json::Value::Str(style.to_string()));
        for size in [vec2(1024.0, 768.0), vec2(1280.0, 840.0)] {
            a.size = size;
            a.p.go(Page::NowPlaying);
            a.settle();
            let b = a.p.mini.now_playing.unwrap_or_else(|| panic!("{style}: Now Playing's button"));
            assert!(!b.intersects(a.p.fs_buttons.now_playing.unwrap()), "{style}: beside Full screen");
            a.click(b.center());
            assert!(a.mini.is_some(), "{style} at {size:?}: opened");
            assert!(has(&a.mini_frame(vec![]), "Cold Rain"), "{style}");
            a.click(b.center());
            assert!(a.mini.is_none(), "{style} at {size:?}: closed");
        }
        let bar = a.p.mini.bar.unwrap_or_else(|| panic!("{style}: the playback bar's button at 1280"));
        a.click(bar.center());
        assert!(a.mini.is_some(), "{style}: opened from the bar");
        // it lies clear of the button that closes it again (the window is at 100, 50)
        let at = Rect::from_min_size(a.mini.as_ref().unwrap().0.position.unwrap(), SIZE).translate(-vec2(100.0, 50.0));
        assert!(!at.intersects(bar), "{style}: {at:?} over {bar:?}");
        a.click(bar.center());
        assert!(a.mini.is_none());
        a.p.toggle_full_screen();
        a.settle();
        let b = a.p.full_screen.as_ref().unwrap().hits.button("mini").expect("the full-screen player's button");
        a.click(b.center());
        assert!(a.mini.is_some() && a.p.full_screen.is_none(), "{style}: opened, full screen left");
        a.p.toggle_mini();
        a.settle();
    }
    drop(a);
    let _ = std::fs::remove_dir_all(&tmp);
}
