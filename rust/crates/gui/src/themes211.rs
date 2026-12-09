//! 2.11 the themes' layouts in the egui player (the tests; Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens.
//!
//! * The full-screen player (every layout): the playback bar's and Now Playing's buttons
//!   open it; the cover, the source, the title and artists, the controls, Up Next, the
//!   lyrics (greyed out without lyrics; with them, the cover and Up Next go), Playback info
//!   over it, Esc and the links leave it.
//! * The Mainstream layout: choosing its style switches to its theme and puts the bar at the
//!   bottom; the icon rail with Library, Search, Folders, +, the pinned and the most played
//!   covers (Unpin from a right-click), Quality Check and Settings; New Playlist with a
//!   picture of its own and Playlist Cover…; the Library page's chips; every Library entry
//!   still reachable; back to Standard gives the sidebar its width again and keeps the theme;
//!   `docs/layouts/mainstream.json` imports as Mainstream.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// (title, artist, album, genre)
const SONGS: [(&str, &str, &str, &str); 4] = [
    ("Apple Pie", "Ann Archer", "Autumn", "Folk"),
    ("Blue Moon", "Ben Brook", "Breeze", "Folk"),
    ("Cold Rain", "Ben Brook", "Breeze", "Folk"),
    ("Chapter One", "Nora Reads", "The Long Story", "Spoken Word"),
];

fn song(dir: &Path, n: usize, (title, artist, album, genre): (&str, &str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=20", 300 + 40 * n);
    let meta = [format!("title={title}"), format!("artist={artist}"), format!("album={album}"), format!("genre={genre}")];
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
    std::env::remove_var(realhires::genremap::ENV);
}

struct Drawn {
    texts: Vec<(String, Rect)>,
    /// the AccessKit nodes (label, rect)
    nodes: Vec<(String, Rect)>,
}

impl Drawn {
    fn shows(&self, text: &str) -> bool {
        self.texts.iter().any(|(s, _)| s == text)
    }
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Drawn {
    fn walk(shape: &egui::Shape, out: &mut Drawn) {
        match shape {
            egui::Shape::Text(t) => out.texts.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut d = Drawn { texts: vec![], nodes: vec![] };
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut d));
    if let Some(update) = &out.platform_output.accesskit_update {
        for (_, node) in &update.nodes {
            if let (Some(label), Some(b)) = (node.label(), node.bounds()) {
                d.nodes.push((label.to_string(), Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32))));
            }
        }
    }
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
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    click_with(ctx, p, at, PointerButton::Primary);
    settle(ctx, p);
}

fn key(ctx: &egui::Context, p: &mut Player, k: egui::Key) {
    run(ctx, p, vec![Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::Key { key: k, physical_key: None, pressed: false, repeat: false, modifiers: Default::default() }]);
    settle(ctx, p);
}

/// Right-click at `at` and click `entry` in its menu.
fn from_menu_at(ctx: &egui::Context, p: &mut Player, at: Pos2, entry: &str) {
    settle(ctx, p);
    click_with(ctx, p, at, PointerButton::Secondary);
    let mut found = None;
    for _ in 0..4 {
        if let Some((_, r)) = run(ctx, p, vec![]).nodes.into_iter().find(|(l, _)| l == entry) {
            found = Some(r.center());
            break;
        }
    }
    let found = found.unwrap_or_else(|| panic!("no {entry:?} in the menu at {at:?}"));
    click(ctx, p, found);
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn start(name: &str) -> (std::path::PathBuf, Vec<String>, egui::Context, Player) {
    realhires::i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-themes211-{name}-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    // Cold Rain has synced lyrics
    std::fs::write(Path::new(&files[2]).with_extension("lrc"), "[00:00.00]First line of the rain\n[00:08.00]Second line of the rain\n").unwrap();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    (tmp, files, ctx, p)
}

fn fs_hits(p: &Player) -> crate::fullscreen::FsHits {
    p.full_screen.as_ref().expect("in full screen").hits.clone()
}

#[test]
fn full_screen_player_211() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (_tmp, files, ctx, mut p) = start("fs");
    let breeze = p.lib.album_of(&files[1]).unwrap().key.clone();
    // played from the album's page: "Playing from" opens it
    p.go(Page::Album(breeze.clone()));
    p.play_list(vec![files[1].clone(), files[2].clone()], Some(&files[1]), "Breeze");
    assert_eq!(p.queue_page, Some(Page::Album(breeze.clone())));
    p.go(Page::Library);
    settle(&ctx, &mut p);
    let bar = p.fs_buttons.bar.expect("the playback bar has the full-screen button");
    click(&ctx, &mut p, bar.center());
    assert!(p.full_screen.is_some(), "the playback bar's button opened full screen");
    let d = settle(&ctx, &mut p);
    assert!(d.shows("Playing from") && d.shows("Breeze") && d.shows("Blue Moon") && d.shows("Ben Brook"), "{:?}", d.texts);
    assert!(!d.shows("Your Stats"), "no page behind it");
    let h = fs_hits(&p);
    assert!(h.cover.is_some() && h.seek.is_some() && h.transport.is_some());
    for b in ["exit", "up_next", "lyrics", "info"] {
        assert!(h.button(b).is_some(), "{b} is drawn");
    }
    // the layout: the source at the top left, the song at the bottom left, the controls in the
    // middle at the bottom, the rest at the bottom right, the cover in the middle
    let (source, title, transport, cover) = (h.source.unwrap(), h.title.unwrap(), h.transport.unwrap(), h.cover.unwrap());
    assert!(source.left() < 100.0 && source.top() < 100.0, "{source:?}");
    assert!(title.left() < 100.0 && title.top() > H - 160.0, "{title:?}");
    assert!((transport.center().x - W / 2.0).abs() < 2.0 && transport.top() > H - 160.0, "{transport:?}");
    assert!(h.button("info").unwrap().left() > W * 0.7 && h.button("info").unwrap().top() > H - 160.0);
    assert!((cover.center().x - W / 2.0).abs() < 2.0 && cover.width() > 300.0, "{cover:?}");
    // Up Next: the queue at the right
    click(&ctx, &mut p, h.button("up_next").unwrap().center());
    let panel = fs_hits(&p).up_next_panel.expect("the queue is shown");
    assert!(panel.left() > W / 2.0);
    let d = settle(&ctx, &mut p);
    assert!(d.shows("Up Next") && d.shows("Cold Rain"), "{:?}", d.texts);
    let at = fs_hits(&p).button("up_next").unwrap().center();
    click(&ctx, &mut p, at);
    assert!(fs_hits(&p).up_next_panel.is_none());
    // no lyrics for this song: the microphone does nothing
    click(&ctx, &mut p, h.button("lyrics").unwrap().center());
    assert!(fs_hits(&p).lyrics.is_none());
    // Playback info opens over it; Esc closes it first, then leaves full screen
    click(&ctx, &mut p, h.button("info").unwrap().center());
    assert!(p.info.is_some() && p.full_screen.is_some());
    key(&ctx, &mut p, egui::Key::Escape);
    assert!(p.info.is_none() && p.full_screen.is_some(), "Esc closed Playback info only");
    key(&ctx, &mut p, egui::Key::Escape);
    assert!(p.full_screen.is_none(), "Esc left full screen");
    assert_eq!(p.page, Page::Library);
    // the source is a link to the album (leaving full screen)
    click(&ctx, &mut p, bar.center());
    let at = fs_hits(&p).source.unwrap().center();
    click(&ctx, &mut p, at);
    assert!(p.full_screen.is_none() && p.page == Page::Album(breeze.clone()), "{:?}", p.page);
    // Now Playing has the button too; the artist is a link to the artist
    p.go(Page::NowPlaying);
    settle(&ctx, &mut p);
    let at = p.fs_buttons.now_playing.expect("Now Playing's button").center();
    click(&ctx, &mut p, at);
    assert!(p.full_screen.is_some());
    let (_, artist) = fs_hits(&p).artists.into_iter().next().expect("the artist is a link");
    let at = fs_hits(&p).artists[0].0.center();
    click(&ctx, &mut p, at);
    assert!(p.full_screen.is_none(), "{artist:?}");
    assert!(matches!(&p.page, Page::Group("artists", n) if n == "Ben Brook"), "{:?}", p.page);
    // the title opens the album; the cover opens the Cover window over the full-screen view
    click(&ctx, &mut p, bar.center());
    let at = fs_hits(&p).title.unwrap().center();
    click(&ctx, &mut p, at);
    assert!(p.full_screen.is_none() && p.page == Page::Album(breeze.clone()));
    click(&ctx, &mut p, bar.center());
    let at = fs_hits(&p).cover.unwrap().center();
    click(&ctx, &mut p, at);
    assert!(p.cover_win.is_some() && p.full_screen.is_some(), "the Cover window over full screen");
    key(&ctx, &mut p, egui::Key::Escape);
    run_until(&ctx, &mut p, "the Cover window to close", |p| p.cover_win.is_none() || !p.cover_win.as_ref().unwrap().busy);
    p.cover_win = None;
    // a song with lyrics: the microphone fills the middle with them; the cover and Up Next go
    p.play_list(vec![files[1].clone(), files[2].clone()], Some(&files[2]), "Breeze");
    let d = settle(&ctx, &mut p);
    assert!(d.shows("Cold Rain"));
    let at = fs_hits(&p).button("lyrics").unwrap().center();
    click(&ctx, &mut p, at);
    run_until(&ctx, &mut p, "the lyrics in the middle", |p| p.full_screen.as_ref().is_some_and(|f| f.hits.lyrics.is_some()));
    let d = settle(&ctx, &mut p);
    let h = fs_hits(&p);
    assert!(h.cover.is_none() && h.button("up_next").is_none() && h.up_next_panel.is_none(), "the cover and Up Next are hidden");
    let line = d.texts.iter().find(|(t, _)| t == "First line of the rain").map(|(_, r)| *r).expect("the lyrics are shown");
    assert!((line.center().x - W / 2.0).abs() < 40.0, "centred: {line:?}");
    // pressed again: the cover is back
    click(&ctx, &mut p, h.button("lyrics").unwrap().center());
    assert!(fs_hits(&p).cover.is_some() && fs_hits(&p).lyrics.is_none());
    let at = fs_hits(&p).button("exit").unwrap().center();
    click(&ctx, &mut p, at);
    assert!(p.full_screen.is_none(), "the exit button left full screen");
}

#[test]
fn mainstream_layout_211() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, files, ctx, mut p) = start("ms");
    settle(&ctx, &mut p);
    assert!(p.rail.rect.is_none() && p.layout_ui.sidebar_rect.is_some(), "the standard sidebar first");
    // ---- choosing the style: its theme, the bar at the bottom, kept in player.json
    p.change_layout("bar", realhires::json::Value::Str("top".into()));
    p.set_style("mainstream");
    assert_eq!(p.state.layout.style, "mainstream");
    assert_eq!(p.state.layout.bar, "bottom");
    assert_eq!(p.scanner.cfg.theme, "Mainstream", "its theme is chosen");
    let saved = playerstate::load(None);
    assert_eq!((saved.layout.style.as_str(), saved.layout.bar.as_str()), ("mainstream", "bottom"));
    let d = settle(&ctx, &mut p);
    let rail = p.rail.rect.expect("the rail is shown");
    assert!((rail.width() - realhires::layout::RAIL_WIDTH as f32).abs() < 1.5 && rail.left() < 1.0, "{rail:?}");
    assert!(p.layout_ui.sidebar_rect.is_none(), "no sidebar");
    for k in ["library", "search", "folders", "new_playlist", "quality", "settings"] {
        let r = p.rail.hit(k).unwrap_or_else(|| panic!("{k} is on the rail"));
        assert!(rail.contains(r.center()), "{k} at {r:?} on the rail");
    }
    // the foot is at the bottom of the rail
    assert!(p.rail.hit("settings").unwrap().bottom() > rail.bottom() - 60.0);
    // ---- the rail's icons
    let at = p.rail.hit("folders").unwrap().center();
    click(&ctx, &mut p, at);
    assert!(matches!(p.page, Page::Folders(None)));
    let at = p.rail.hit("settings").unwrap().center();
    click(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Settings);
    let at = p.rail.hit("quality").unwrap().center();
    click(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Quality);
    let at = p.rail.hit("library").unwrap().center();
    click(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Library);
    // every Library entry is on the Library page (every page stays reachable)
    let d = settle(&ctx, &mut p);
    for (_, name) in realhires::layout::LIBRARY {
        assert!(d.shows(name), "{name} is on the Library page: {:?}", d.texts.iter().map(|t| &t.0).collect::<Vec<_>>());
    }
    // Search: the top bar's box
    let at = p.rail.hit("search").unwrap().center();
    click(&ctx, &mut p, at);
    #[allow(deprecated)]
    let search = egui::Id::new("player-search");
    assert!(ctx.memory(|m| m.has_focus(search)), "the rail's Search goes to the top bar's box");
    run(&ctx, &mut p, vec![Event::Text("Cold".into())]);
    assert_eq!(p.search, "Cold");
    run_until(&ctx, &mut p, "the search results", |p| p.page == Page::Search);
    assert_eq!(p.search_query, "Cold");
    p.search.clear();
    p.go(Page::Library);
    // ---- the covers: the pinned first, then the most played
    let autumn = p.lib.album_of(&files[0]).unwrap().key.clone();
    let breeze = p.lib.album_of(&files[1]).unwrap().key.clone();
    p.set_pinned("album", &autumn, true);
    p.set_pinned("artist", "Ann Archer", true);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    for (i, f) in files[1..3].iter().enumerate() {
        let t = p.lib.track(f).unwrap().clone();
        for k in 0..3 {
            assert!(p.history.as_ref().unwrap().add_play(&t, now - 3600.0 * (i * 3 + k + 1) as f64, t.duration));
        }
    }
    p.history_gen += 1;
    settle(&ctx, &mut p);
    let covers: Vec<String> = p.rail.hits.iter().map(|h| h.0.clone()).filter(|k| k.contains(':')).collect();
    assert_eq!(covers, [format!("album:{autumn}"), "artist:ann archer".into(), format!("album:{breeze}"), "artist:ben brook".into()]);
    let at = p.rail.hit(&format!("album:{breeze}")).unwrap().center();
    click(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Album(breeze.clone()));
    let at = p.rail.hit("artist:ann archer").unwrap().center();
    click(&ctx, &mut p, at);
    assert!(matches!(&p.page, Page::Group("artists", n) if n == "Ann Archer"), "{:?}", p.page);
    // Unpin from its right-click: an album never played leaves the rail
    let at = p.rail.hit(&format!("album:{autumn}")).unwrap().center();
    from_menu_at(&ctx, &mut p, at, "Unpin");
    assert!(!p.state.is_pinned("album", &autumn));
    assert!(p.rail.hit(&format!("album:{autumn}")).is_none());
    // ---- +: a playlist with a picture of its own
    let at = p.rail.hit("new_playlist").unwrap().center();
    click(&ctx, &mut p, at);
    assert!(p.pl_covers.win.as_ref().is_some_and(|w| w.playlist.is_none()), "New Playlist with a cover");
    p.pl_covers.win.as_mut().unwrap().name = "Road Trip".into();
    let pic = tmp.join("wide.png");
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=300x200", "-frames:v", "1"])
        .arg(&pic)
        .status()
        .unwrap()
        .success());
    p.choose_playlist_picture(&tmp.join("missing.png"));
    assert!(!p.pl_covers.win.as_ref().unwrap().message.is_empty(), "a file that is no picture is refused");
    p.choose_playlist_picture(&pic);
    assert_eq!(p.pl_covers.win.as_ref().unwrap().choice, "picture");
    settle(&ctx, &mut p);
    let at = p.pl_covers.win.as_ref().unwrap().buttons["ok"].center();
    click(&ctx, &mut p, at);
    assert!(p.pl_covers.win.is_none(), "created");
    let id = p.state.playlists.iter().find(|l| l.name == "Road Trip").expect("the playlist").id.clone();
    assert_eq!(p.page, Page::Playlist(id.clone()));
    let file = realhires::plcover::cover_file(&id);
    assert!(file.starts_with(&tmp), "next to player.json: {file:?}");
    assert_eq!(image::image_dimensions(&file).unwrap(), (600, 600), "made square");
    assert!(p.playlist_own_cover(&id).is_some());
    // Playlist Cover… in its menu (every layout): back to its songs' covers
    p.go(Page::Playlists);
    let d = settle(&ctx, &mut p);
    let card = d.texts.iter().rev().find(|(t, _)| t == "Road Trip").unwrap().1;
    from_menu_at(&ctx, &mut p, card.center(), "Playlist Cover…");
    assert!(p.pl_covers.win.as_ref().is_some_and(|w| w.playlist.as_deref() == Some(id.as_str()) && w.choice == "picture"));
    settle(&ctx, &mut p);
    let at = p.pl_covers.win.as_ref().unwrap().buttons["songs"].center();
    click(&ctx, &mut p, at);
    let at = p.pl_covers.win.as_ref().unwrap().buttons["ok"].center();
    click(&ctx, &mut p, at);
    assert!(p.pl_covers.win.is_none() && !realhires::plcover::has_cover(&id) && p.playlist_own_cover(&id).is_none());
    // ---- the Library page's chips
    p.go(Page::Library);
    settle(&ctx, &mut p);
    assert_eq!(p.rail.chip_hits.iter().map(|c| c.0).collect::<Vec<_>>(), ["all", "music", "albums", "artists", "audiobook"]);
    let chip = |p: &Player, k: &str| p.rail.chip_hits.iter().find(|c| c.0 == k).unwrap().1.center();
    let at = chip(&p, "audiobook");
    click(&ctx, &mut p, at);
    let d = settle(&ctx, &mut p);
    assert!(d.shows("Chapter One") && !d.shows("Apple Pie"), "the audiobooks: {:?}", d.texts.iter().map(|t| &t.0).collect::<Vec<_>>());
    let at = chip(&p, "music");
    click(&ctx, &mut p, at);
    let d = settle(&ctx, &mut p);
    assert!(d.shows("Apple Pie") && d.shows("Cold Rain") && !d.shows("Chapter One"), "the music");
    let at = chip(&p, "albums");
    click(&ctx, &mut p, at);
    let d = settle(&ctx, &mut p);
    assert!(d.shows("Autumn") && d.shows("Breeze") && d.shows("The Long Story"));
    let at = chip(&p, "artists");
    click(&ctx, &mut p, at);
    let d = settle(&ctx, &mut p);
    assert!(d.shows("Ann Archer") && d.shows("Nora Reads"));
    let at = chip(&p, "all");
    click(&ctx, &mut p, at);
    let d = settle(&ctx, &mut p);
    assert!(d.shows("Song Map") && d.shows("Your Stats"), "the whole Library page again");
    // ---- the full-screen player in this layout too
    let at = p.fs_buttons.bar.expect("the bar's button").center();
    click(&ctx, &mut p, at);
    assert!(p.full_screen.is_some());
    key(&ctx, &mut p, egui::Key::Escape);
    assert!(p.full_screen.is_none());
    // ---- back to Standard: the sidebar at its width, the theme kept (interchangeable)
    p.set_style("standard");
    settle(&ctx, &mut p);
    assert!(p.rail.rect.is_none());
    let side = p.layout_ui.sidebar_rect.expect("the sidebar is back");
    assert!((side.width() - p.state.layout.sidebar_width as f32).abs() < 1.5, "{side:?}");
    assert_eq!(p.scanner.cfg.theme, "Mainstream");
    assert!(!realhires::layout::Layout::from_json(&p.state.layout.to_json()).mainstream());
    // ---- the layout file in the repository imports as Mainstream, with its theme
    p.set_theme("Light");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/layouts/mainstream.json");
    assert!(p.import_layout_path(&file), "{}", p.layout_ui.message);
    assert!(p.state.layout.mainstream() && p.scanner.cfg.theme == "Mainstream");
}
