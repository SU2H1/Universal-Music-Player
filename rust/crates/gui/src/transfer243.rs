//! 2.43 / Android 1.6: songs, playlists, lyrics files, likes and dislikes copied to a phone (the
//! tests of the app's two sides, headlessly; `transfer243.rs` of the core tests what they share).
//! Everything runs on 127.0.0.1.
//!
//! * The computer (a 1024 x 768 window): the Network page lists the phone under Phones and not
//!   under Players to control; its page pairs with the phone's code, says how many songs are not
//!   there, sends what is ticked with Copy to Phone, and then says that everything is there.
//! * The phone (412 x 915): the switch on its Network page, the code, and what a computer sends
//!   ends up in its library, playlists, likes and dislikes, its own kept.

use egui::{pos2, vec2, Event, Pos2, Rect, Vec2};
use realhires::musiclib::Track;
use realhires::remote::{self, Hub};
use realhires::settings::Settings;
use realhires::transfer::{self, Arrival, Order, Receive};
use realhires::{i18n, musiclib, netshare, playerstate};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::phonesend::View;
use crate::player::{Page, Player};

const DESKTOP: Vec2 = vec2(1024.0, 768.0);
const PHONE: Vec2 = vec2(412.0, 915.0);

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
}

struct Screen {
    ctx: egui::Context,
    size: Vec2,
}

type Texts = Vec<(String, Rect)>;

impl Screen {
    fn new(size: Vec2) -> Screen {
        Screen { ctx: egui::Context::default(), size }
    }

    /// The texts of a frame, those outside their clip rectangle left out.
    fn run(&self, p: &mut Player, events: Vec<Event>) -> Texts {
        fn walk(shape: &egui::Shape, clip: Rect, out: &mut Texts) {
            match shape {
                egui::Shape::Text(t) => {
                    let r = t.visual_bounding_rect();
                    if clip.intersects(r) {
                        out.push((t.galley.text().to_string(), r));
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), events, ..Default::default() };
        let out = self.ctx.run_ui(raw, |ui| p.ui(ui));
        let mut v = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
        out.drop_without_applying_deltas();
        v
    }

    fn until(&self, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
            self.run(p, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Frames until a text starting with `text` is on the page; where it is.
    fn wait(&self, p: &mut Player, text: &str) -> Rect {
        let t0 = Instant::now();
        loop {
            let left = if self.size == DESKTOP { 240.0 } else { 0.0 };
            let texts = self.run(p, vec![]);
            if let Some((_, r)) = texts.iter().rev().find(|(t, r)| t.starts_with(text) && r.left() > left) {
                return *r;
            }
            assert!(t0.elapsed() < Duration::from_secs(60), "{text:?} never shown: {:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn shows(&self, p: &mut Player, text: &str) -> bool {
        self.run(p, vec![]);
        self.run(p, vec![]).iter().any(|(t, _)| t.contains(text))
    }

    fn click(&self, p: &mut Player, at: Pos2) {
        let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        self.run(p, vec![Event::PointerMoved(at)]);
        self.run(p, vec![button(true)]);
        self.run(p, vec![button(false)]);
        self.run(p, vec![Event::PointerMoved(pos2(2.0, self.size.y - 2.0))]);
    }

    /// `press()` of exactly this text (a hint may begin with it too).
    fn press_exact(&self, p: &mut Player, text: &str) {
        self.wait(p, text);
        let r = self.run(p, vec![]).into_iter().find(|(t, r)| t == text && r.left() > 240.0).unwrap().1;
        self.click(p, r.center());
    }

    fn press(&self, p: &mut Player, text: &str) {
        let r = self.wait(p, text);
        self.click(p, r.center());
    }
}

fn song(dir: &Path, n: usize, title: &str, album: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.flac")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration=2", 300 + 60 * n);
    let meta = [format!("title={title}"), "artist=Desk Band".into(), format!("album={album}"), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&path);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    path
}

fn settings(folder: &Path) -> Settings {
    let mut cfg = Settings::default();
    cfg.library_folders = vec![folder.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    cfg
}

#[test]
fn the_computer_copies_what_is_not_on_the_phone_243() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-transfer243a-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let one = song(&music.join("Desk Album"), 1, "One", "Desk Album");
    let two = song(&music.join("Desk Album"), 2, "Two", "Desk Album");
    let three = song(&music.join("Other"), 1, "Three", "Other");
    std::fs::write(music.join("Other").join("01 Three.lrc"), "[00:00.50]three\n").unwrap();

    // ---- the phone (the core's server): it has song One, a playlist and a like of its own
    let store = tmp.join("phone");
    std::fs::create_dir_all(&store).unwrap();
    let there = store.join("one.flac").to_string_lossy().into_owned();
    std::fs::copy(&one, &there).unwrap();
    let hub = Hub::new("Pixel", vec![]);
    hub.set_control(false);
    let track = Track { path: there.clone(), title: "One".into(), artist: "Desk Band".into(), album: "Desk Album".into(), track: 1, duration: 2.0, ..Default::default() };
    hub.set_songs(remote::Songs::new(&[track]));
    hub.inbox().set(Some(Receive {
        folder: store.clone(),
        extensions: [".flac".to_string()].into(),
        playlists: vec![("Evening".into(), vec![there.clone()])],
        disliked: vec![there.clone()],
        ..Default::default()
    }));
    let cfg = remote::Config { port: 0, ssdp_port: 0, announce: false, udn: netshare::udn_for("transfer-phone"), covers: Some(tmp.join("rc")) };
    let server = remote::Server::start(cfg, hub.clone()).unwrap();

    // ---- the computer
    let screen = Screen::new(DESKTOP);
    let mut p = Player::new(&screen.ctx, settings(&music), vec![]);
    screen.until(&mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    p.new_playlist("evening", &[two.clone(), one.clone()]);
    p.toggle_like(&one); // (disliked on the phone: it keeps its own mark)
    p.toggle_like(&two);
    p.toggle_dislike(&three);
    p.net.search_target = Some(([127, 0, 0, 1], 9).into());
    p.state.network_places = vec![format!("http://127.0.0.1:{}/description.xml", server.port)];
    p.go(Page::Network(String::new()));
    screen.wait(&mut p, "Not paired yet");
    assert!(screen.shows(&mut p, "No player to control was found"), "a phone that only receives songs is no player to control");
    screen.press(&mut p, "Pixel");
    assert!(matches!(&p.page, Page::Network(k) if crate::phonesend::is_phone_key(k).is_some()));

    // ---- pairing
    screen.wait(&mut p, "Pair this computer with Pixel once");
    let location = crate::phonesend::is_phone_key(match &p.page { Page::Network(k) => k, _ => unreachable!() }).unwrap().to_string();
    let field = screen.wait(&mut p, "123456");
    screen.click(&mut p, field.center());
    screen.run(&mut p, vec![Event::Text(hub.new_code())]);
    let button = screen.run(&mut p, vec![]).into_iter().find(|(t, _)| t == "Pair").unwrap().1;
    screen.click(&mut p, button.center());

    // ---- what is not there
    screen.wait(&mut p, "1 of your 3 songs are on the phone. 2 are not (");
    assert!(p.state.remote_links[0].phone);
    assert!(screen.shows(&mut p, "2 songs (") && screen.shows(&mut p, "1 playlist · 1 like · 1 dislike"), "everything is ticked: {:?}", p.phones.views[&location].picked);
    // 2.48: the artists come first; the tick on a card is about all of its missing songs
    assert_eq!(p.phones.views[&location].view, View::Artists);
    screen.wait(&mut p, "2 songs · ");
    let ticked = |p: &Player| {
        let mut v: Vec<&str> = p.phones.views[&location].picked.iter().map(|s| if *s == two { "Two" } else { "Three" }).collect();
        v.sort_unstable();
        v.join(" ")
    };
    let circle = |p: &mut Player, name: &str| {
        screen.run(p, vec![]);
        let at = p.phones.views[&location].ticks.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no tick on {name}")).1.center();
        screen.click(p, at);
    };
    circle(&mut p, "Desk Band");
    assert_eq!(ticked(&p), "");
    circle(&mut p, "Desk Band");
    assert_eq!(ticked(&p), "Three Two");
    // the artist opens to the albums with their songs, and a song is ticked off and on again
    screen.press(&mut p, "Desk Band");
    screen.wait(&mut p, "1 of 3 songs on the phone");
    assert!(screen.shows(&mut p, "Other") && screen.shows(&mut p, "Desk Album") && !screen.shows(&mut p, "One"));
    // (its playlist still brings it, so it goes all the same)
    screen.press(&mut p, "Two");
    assert_eq!(ticked(&p), "Three");
    screen.press(&mut p, "Two");
    screen.press(&mut p, "Other"); // (an album's row is its tick box)
    assert_eq!(ticked(&p), "Two");
    // the search in it, and Select All of what shows
    p.phones.views.get_mut(&location).unwrap().type_query("three");
    screen.run(&mut p, vec![]);
    assert!(!screen.shows(&mut p, "Two") && screen.shows(&mut p, "Three"));
    screen.press(&mut p, "Select All");
    assert_eq!(ticked(&p), "Three Two");
    // all songs: those on the phone say so and have no tick; opening left the filter alone
    p.phones.views.get_mut(&location).unwrap().type_query("");
    screen.press(&mut p, "All songs (3)");
    screen.press(&mut p, "One");
    assert_eq!(ticked(&p), "Three Two");
    screen.wait(&mut p, "On the phone");
    // the albums; the view is remembered
    screen.press_exact(&mut p, "Albums");
    assert_eq!(p.state.phone_view, "albums");
    assert!(p.phones.views[&location].open.is_none());
    screen.wait(&mut p, "Desk Band · 1 of 2 songs on the phone");
    screen.press(&mut p, "On the phone (1)");
    assert!(!screen.shows(&mut p, "Other") && screen.shows(&mut p, "Desk Album"));
    assert!({ screen.run(&mut p, vec![]); p.phones.views[&location].ticks.is_empty() }, "nothing to tick on what is there");
    screen.press(&mut p, "Not on the phone (2)");
    circle(&mut p, "Other");
    assert_eq!(ticked(&p), "Two");
    p.phones.views.get_mut(&location).unwrap().type_query("two"); // (a song's title finds its album)
    screen.run(&mut p, vec![]);
    assert!(!screen.shows(&mut p, "Other"));
    screen.press(&mut p, "Desk Album");
    assert!(p.phones.views[&location].query.is_empty());
    screen.press(&mut p, "Two");
    assert_eq!(ticked(&p), "");
    p.phones.views.get_mut(&location).unwrap().close();
    assert_eq!(p.phones.views[&location].query, "two", "the search is there again");
    p.phones.views.get_mut(&location).unwrap().type_query("no such song");
    screen.wait(&mut p, "Nothing matches the search.");
    p.phones.views.get_mut(&location).unwrap().type_query("");
    // the songs
    screen.press_exact(&mut p, "Songs");
    screen.wait(&mut p, "Desk Band · Desk Album");
    screen.press(&mut p, "Three");
    assert_eq!(ticked(&p), "Three");
    screen.press(&mut p, "Select None");
    // the playlists
    screen.press_exact(&mut p, "Playlists");
    screen.wait(&mut p, "On the phone, gains 1 song");
    screen.press(&mut p, "Select None");
    assert_eq!(p.phones.views.get_mut(&location).unwrap().totals().songs, 0);
    screen.press(&mut p, "evening");
    assert_eq!(p.phones.views.get_mut(&location).unwrap().totals().songs, 1, "a playlist brings its missing songs");
    screen.press_exact(&mut p, "Artists");
    screen.press(&mut p, "Select All");
    // the songs without their lyrics files, and with them again
    screen.press(&mut p, "Copy lyrics files too (.lrc, .txt)");
    assert!(p.state.phone_songs_only && playerstate::load(None).phone_songs_only);
    screen.press(&mut p, "Copy lyrics files too (.lrc, .txt)");
    assert!(!p.state.phone_songs_only);

    // ---- copied
    screen.press(&mut p, "Copy to Phone");
    screen.wait(&mut p, "2 songs were copied to Pixel.");
    screen.wait(&mut p, "1 lyrics file · 1 playlist · 1 like · 1 dislike");
    assert!(store.join("Other").join("01 Three.flac").is_file() && store.join("Desk Album").join("02 Two.flac").is_file());
    assert_eq!(std::fs::read_to_string(store.join("Other").join("01 Three.lrc")).unwrap(), "[00:00.50]three\n");
    let at = |place: &str| realhires::paths::abspath(&store.join(place).to_string_lossy());
    let arrivals = hub.inbox().take_arrivals();
    let two_there = arrivals.iter().find_map(|a| if let Arrival::Playlist(n, s) = a { (n == "evening").then(|| s.clone()) } else { None }).unwrap();
    assert_eq!(two_there.iter().map(|s| realhires::paths::abspath(s)).collect::<Vec<_>>(), [at("Desk Album/02 Two.flac"), at("one.flac")]);
    let marks = arrivals.iter().find_map(|a| if let Arrival::Marks(l, d) = a { Some((l.len(), d.len())) } else { None }).unwrap();
    assert_eq!(marks, (1, 1), "the phone keeps its mark of One");
    // the row at the sidebar's foot shows it on other pages, and a click comes back
    p.go(Page::Albums);
    assert!(p.jobs().iter().any(|j| j.kind == crate::jobs::JobKind::Transfer && j.text.contains("2 songs were copied to Pixel.")));
    p.go(Page::Network(crate::phonesend::phone_key(&location)));
    screen.press(&mut p, "Done");
    screen.wait(&mut p, "All 3 songs of your library are on the phone.");
    let t = p.phones.views.get_mut(&location).unwrap().totals();
    assert_eq!(t, Default::default(), "nothing is left to copy");

    // ---- a playlist made since is offered at once; the pairing removed there asks for a new one
    p.new_playlist("Morning", &[three.clone()]);
    screen.press_exact(&mut p, "Playlists");
    screen.wait(&mut p, "Not on the phone (1)");
    screen.wait(&mut p, "New on the phone, 1 song");
    // (a month's For You playlist is there to choose, but the phone's app makes its own)
    let t = |p: &mut Player| p.phones.views.get_mut(&location).unwrap().totals().lists;
    assert_eq!(t(&mut p), 1);
    p.new_playlist(&crate::foryou::monthly_name("2026-12"), &[three.clone()]);
    screen.wait(&mut p, "For You · December 2026");
    assert_eq!(t(&mut p), 1);
    screen.press(&mut p, "For You · December 2026");
    assert_eq!(t(&mut p), 2);
    let id = hub.paired()[0].id.clone();
    hub.forget(&id);
    screen.press(&mut p, "Look Again");
    screen.wait(&mut p, "Pixel no longer accepts this computer. Pair them again.");
    server.stop();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn the_phone_receives_songs_playlists_and_marks_243() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-transfer243b-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let one = song(&music, 1, "One", "Desk Album");
    let pc = tmp.join("pc");
    let two = song(&pc.join("Desk Album"), 2, "Two", "Desk Album");
    let screen = Screen::new(PHONE);
    let mut p = Player::new(&screen.ctx, settings(&music), vec![]);
    screen.until(&mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    p.new_playlist("Evening", &[one.clone()]);
    p.toggle_dislike(&one);
    p.net.search_target = Some(([127, 0, 0, 1], 9).into());
    p.remote.config = Some(remote::Config { port: 0, ssdp_port: 0, announce: false, udn: netshare::udn_for("this-phone"), covers: Some(tmp.join("rc")) });

    // ---- off until it is turned on, on the phone's Network page
    p.go(Page::Network(String::new()));
    screen.wait(&mut p, "Songs from a computer");
    assert!(!p.remote_serves() && p.remote.server.is_none());
    screen.press(&mut p, "Receive songs over Wi-Fi");
    assert!(p.scanner.cfg.receive_songs && realhires::settings::load(None).receive_songs);
    screen.until(&mut p, "the phone to receive", |p| p.remote.server.is_some() && p.remote.hub.as_ref().is_some_and(|h| h.inbox().is_open()));
    screen.wait(&mut p, "Songs are saved in");
    screen.press(&mut p, "Pair a Computer…");
    let (code, _) = p.remote.hub.as_ref().unwrap().code().expect("a code");
    screen.wait(&mut p, &format!("{} {}", &code[..3], &code[3..]));
    // everything stays inside the phone's width
    for (t, r) in screen.run(&mut p, vec![]) {
        assert!(r.right() <= PHONE.x + 1.0, "{t:?} runs to {}", r.right());
    }

    // ---- a computer pairs, asks and sends
    let base = format!("http://127.0.0.1:{}", p.remote.server.as_ref().unwrap().port);
    let player = remote::describe(&format!("{base}/description.xml")).unwrap();
    assert!(player.receives && !player.plays);
    let (token, _, _) = remote::pair(&base, &code, "Office PC", "uuid:office").unwrap();
    screen.wait(&mut p, "Office PC is paired and can copy songs to this phone now.");
    let inv = transfer::inventory(&base, &token).unwrap();
    assert_eq!((inv.songs.len(), inv.playlists.len(), inv.disliked.len()), (1, 1, 1));
    screen.until(&mut p, "Android to be told", |p| p.receive_told().is_some_and(|(on, title, text)| on && !title.is_empty() && text == "Office PC is connected."));
    let mine: Vec<Track> = [(&one, 1, "One"), (&two, 2, "Two")]
        .map(|(path, n, title)| Track {
            path: path.clone(),
            title: title.into(),
            artist: "Desk Band".into(),
            album: "Desk Album".into(),
            track: n,
            duration: 2.0,
            size: std::fs::metadata(path).unwrap().len() as i64,
            ..Default::default()
        })
        .to_vec();
    let there = transfer::compare(&mine, &inv.songs);
    assert_eq!(there.len(), 1);
    let order = Order {
        songs: vec![mine[1].clone()],
        playlists: vec![("evening".into(), vec![two.clone(), one.clone()]), ("New".into(), vec![two.clone()])],
        liked: vec![two.clone(), one.clone()],
        there,
        folders: vec![pc.to_string_lossy().into_owned()],
        ..Default::default()
    };
    let (sum, result) = transfer::send(&base, &token, &order, &Default::default(), &mut |_| {});
    assert_eq!((sum.songs, sum.playlists, result), (1, 2, Ok(())));
    // the phone says so at once, before the app has drawn a frame
    let inv = transfer::inventory(&base, &token).unwrap();
    assert_eq!((inv.songs.len(), inv.playlists.len(), inv.liked.len(), inv.disliked.len()), (2, 2, 1, 1));

    // ---- it is in the app
    let got = realhires::paths::abspath(&music.join("Desk Album").join("02 Two.flac").to_string_lossy());
    screen.until(&mut p, "the song in the library", |p| p.lib.tracks.iter().any(|t| t.path == got && t.title == "Two"));
    let list = |p: &Player, name: &str| p.state.playlists.iter().find(|l| l.name == name).map(|l| l.songs.clone());
    assert_eq!(list(&p, "Evening"), Some(vec![got.clone(), one.clone()]), "the computer's order, its name kept");
    assert_eq!(list(&p, "New"), Some(vec![got.clone()]));
    screen.wait(&mut p, "From Office PC: 1 song was saved.");
    assert_eq!(p.state.playlists.len(), 2);
    assert_eq!((p.state.liked.clone(), p.state.disliked.clone()), (vec![got.clone()], vec![one.clone()]));
    assert_eq!(playerstate::load(None).liked, vec![got], "kept in player.json");

    // ---- 2.55: on a low screen the page scrolls to the news of a pairing
    let low = Screen { ctx: screen.ctx.clone(), size: vec2(PHONE.x, 520.0) };
    assert!(!low.shows(&mut p, "Pair a Computer…"), "it stands below what shows");
    let code = p.remote.hub.as_ref().unwrap().new_code();
    remote::pair(&base, &code, "Laptop", "uuid:laptop").unwrap();
    low.wait(&mut p, "Laptop is paired and can copy songs to this phone now.");

    // ---- turned off: the server stops and Android is told
    p.set_receive(false);
    screen.until(&mut p, "the server to stop", |p| p.remote.server.is_none() && p.receive_told().is_some_and(|t| !t.0));
    assert!(remote::describe(&format!("{base}/description.xml")).is_err());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
