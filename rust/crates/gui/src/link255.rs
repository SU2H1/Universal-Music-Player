//! 2.55 / Android 1.9.0: a computer's library from any network, by a code (`linkctl.rs`; the
//! tests, Rust app only), headlessly and on 127.0.0.1, without iroh's servers.
//!
//! * The computer (a 1024 x 768 window; the phone is the core's `link::Node`): Show a Code… on the
//!   Network page asks once to be let through the firewall, the phone types the code, and then it
//!   uses the library, which is still shared with nobody else, and controls the player; the next
//!   start lets it in again by itself, and Remove shuts it out.
//! * The phone (412 x 915; the computer is the core's servers and its node): the code is typed on
//!   the Network page and the library is there; the next start opens it again, also when another
//!   program has taken the port of its door; a pairing removed on the computer is said and made
//!   again by a new code.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::connlib::Data;
use realhires::link::{Admitted, Config, Node, Offered};
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::{self, PlayerState};
use realhires::remote::{self, Hub, Link, Offer, Songs};
use realhires::settings::Settings;
use realhires::{connlib, i18n};

use crate::firewall::Firewall;
use crate::phonelibrary::Stand;
use crate::phonelibrary253::{at, free_udp_port, hit, isolate, phone, row, run, run_until, settle, shows, song, tap, tap_hit, tap_row, type_into, Texts, W};
use crate::player::{Page, Player};
use crate::webinfo232::Metered;

fn config(dir: &Path, name: &str) -> Config {
    Config { key: dir.join(format!("{name}.key")), idle: Duration::from_secs(60), internet: false, proton: None, relay: None }
}

// ------------------------------------------------------------------------- the computer ---

const DESK: egui::Vec2 = vec2(1024.0, 768.0);

pub(crate) fn desk(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
    fn walk(shape: &egui::Shape, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), DESK)), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

pub(crate) fn desk_until(ctx: &egui::Context, p: &mut Player, what: &str, mut done: impl FnMut(&mut Player, &Texts) -> bool) -> Texts {
    let t0 = Instant::now();
    loop {
        let t = desk(ctx, p, vec![]);
        if done(p, &t) {
            return t;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {:?}", t.iter().map(|(t, _)| t).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn click(ctx: &egui::Context, p: &mut Player, text: &str) {
    let seen = |t: &Texts| t.iter().rev().find(|(s, r)| s == text && r.top() > 60.0 && r.bottom() < DESK.y).map(|(_, r)| r.center());
    let mut place: Option<Pos2> = None;
    desk_until(ctx, p, text, |_, t| {
        let now = seen(t);
        let still = now.is_some() && now == place;
        place = now;
        still
    });
    let place = place.unwrap();
    desk(ctx, p, vec![Event::PointerMoved(place)]);
    for pressed in [true, false] {
        desk(ctx, p, vec![Event::PointerButton { pos: place, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    desk(ctx, p, vec![Event::PointerMoved(pos2(5.0, DESK.y - 5.0))]);
}

/// "ABCD EFGH" on the page.
fn code_in(t: &Texts) -> Option<String> {
    let is = |s: &str| s.len() == 9 && s.as_bytes()[4] == b' ' && s.bytes().enumerate().all(|(i, c)| i == 4 || c.is_ascii_uppercase() || c.is_ascii_digit());
    t.iter().map(|(s, _)| s).find(|s| is(s) && *s != "ABCD EFGH").cloned() // (not the hint in the box for another computer's)
}

pub(crate) struct Asked {
    open: Arc<AtomicBool>,
    says_yes: Arc<AtomicBool>,
    times: Arc<AtomicUsize>,
}

pub(crate) fn firewall(open: bool, says_yes: bool) -> (Firewall, Asked) {
    let a = Asked { open: Arc::new(open.into()), says_yes: Arc::new(says_yes.into()), times: Default::default() };
    let (open, open2, yes, times) = (a.open.clone(), a.open.clone(), a.says_yes.clone(), a.times.clone());
    let ask = move || {
        times.fetch_add(1, Ordering::SeqCst);
        if yes.load(Ordering::SeqCst) {
            open2.store(true, Ordering::SeqCst);
        }
        open2.load(Ordering::SeqCst)
    };
    (Firewall { allowed: Arc::new(move || Some(open.load(Ordering::SeqCst))), ask: Arc::new(ask) }, a)
}

pub(crate) fn computer(ctx: &egui::Context, tmp: &Path, cfg: &Settings, wall: Firewall) -> Player {
    let mut p = Player::new(ctx, cfg.clone(), vec![]);
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    p.play_on.target = p.net.search_target;
    p.net.config = Some(netshare::Config { name: String::new(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-pc"), covers: Some(tmp.join("pc-covers")) });
    p.remote.config = Some(remote::Config { port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("rc")) });
    p.link.config = Some(config(tmp, "pc"));
    p.link.firewall = wall;
    p
}

#[test]
fn a_phone_is_let_in_by_a_code_from_any_network_255() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-link255a-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&tmp.join("Music"), i + 1, t, "Desk Album", 3)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    cfg.share_name = "Office PC".into();
    assert!(!cfg.share_library && !cfg.remote_control, "as the app is installed");
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let (wall, asked) = firewall(false, true);
    let mut p = computer(&ctx, &tmp, &cfg, wall);
    desk_until(&ctx, &mut p, "the library", |p, _| p.lib.tracks.len() == 2 && !p.library_updating());
    assert!(p.net.server.is_none() && p.remote.server.is_none(), "nothing runs before a device is paired");

    // ---- Show a Code…: one question of the firewall, then the code
    p.go(Page::Network(String::new()));
    desk_until(&ctx, &mut p, "the page", |_, t| shows(t, "Your devices"));
    click(&ctx, &mut p, "Show a Code…");
    let t = desk_until(&ctx, &mut p, "the code", |_, t| code_in(t).is_some());
    assert_eq!(asked.times.load(Ordering::SeqCst), 1);
    assert!(shows(&t, "On the phone, open Network in this app and type this code. It works for 10 more minutes, once."), "{t:?}");

    // ---- typed on the phone: it is paired, and what it needs is on
    let node = Arc::new(Node::new(config(&tmp, "phone")));
    let typing = std::thread::spawn({
        let (node, code) = (node.clone(), code_in(&t).unwrap());
        move || node.pair(&code, "My Phone", "uuid:phone")
    });
    let t = desk_until(&ctx, &mut p, "the pairing", |p, t| {
        shows(t, "My Phone is paired. It can use this library and control this player from anywhere while this app is open.") && p.net.server.is_some() && p.remote.server.is_some()
    });
    assert!(code_in(&t).is_none() && shows(&t, "My Phone") && shows(&t, "Paired on "), "{t:?}");
    let got = typing.join().unwrap().unwrap();
    assert_eq!((got.name.as_str(), got.id.as_str()), ("Office PC", netshare::udn_for("office-remote").as_str()));
    assert!(p.scanner.cfg.remote_control && realhires::settings::load(None).remote_control);
    assert!(!p.scanner.cfg.share_library, "nothing is shared on the local network");
    assert!(p.net.server.as_ref().unwrap().is_private() && !p.remote.server.as_ref().unwrap().is_private());
    assert_eq!(playerstate::load(None).remote_paired.iter().map(|p| p.key.clone()).collect::<Vec<_>>(), [node.key()]);

    // ---- the phone uses the library through its door, and controls the player
    let port = node.reach(&got.key, 0).unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let library = |ctx: &egui::Context, p: &mut Player, when: &str| {
        let (base, token, said) = (base.clone(), got.token.clone(), Arc::new(std::sync::Mutex::new(String::new())));
        let last = said.clone();
        let ask = std::thread::spawn(move || {
            let t0 = Instant::now();
            loop {
                match remote::library(&base, &token, None, "") {
                    Err(e) if (e == connlib::OPENING || remote::unreachable(&e) || e == realhires::link::NOT_OFFERED) && t0.elapsed() < Duration::from_secs(45) => {
                        *said.lock().unwrap() = e;
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    other => return other,
                }
            }
        });
        let t0 = Instant::now();
        desk_until(ctx, p, when, |_, _| {
            assert!(t0.elapsed() < Duration::from_secs(55), "no library {when}: {}", last.lock().unwrap());
            ask.is_finished()
        });
        ask.join().unwrap()
    };
    let snap = library(&ctx, &mut p, "after the pairing").unwrap().expect("the library");
    assert_eq!((snap.name.as_str(), snap.songs.len()), ("Office PC", 2));
    let song = format!("{base}/media/{}.flac", netshare::song_hash(&songs[0].path));
    let mut door = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(door, "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n", song.trim_start_matches(&base)).unwrap();
    let mut answer = vec![];
    door.read_to_end(&mut answer).unwrap();
    assert!(answer.starts_with(b"HTTP/1.1 200") && answer.ends_with(&std::fs::read(&songs[0].path).unwrap()), "the whole song");
    assert_eq!(remote::status(&base, &got.token).unwrap().name, "Office PC");

    // ---- a computer paired on the local network does not get the library: it is not shared there
    let near = format!("http://127.0.0.1:{}", p.remote.server.as_ref().unwrap().port);
    let (token, _, _) = remote::pair(&near, &p.remote.hub.clone().unwrap().new_code(), "Studio Mac", "uuid:mac").unwrap();
    assert_eq!(remote::library(&near, &token, None, "").unwrap_err(), connlib::NOT_SHARED);
    assert!(remote::status(&near, &token).is_ok());

    // ---- Settings → Network has the same, and lists the Mac apart from the phone
    p.settings_group = crate::pages::settings_tab_of("Network");
    p.go(Page::Settings);
    desk_until(&ctx, &mut p, "the settings", |_, t| t.iter().filter(|(s, _)| s == "My Phone").count() == 1 && shows(t, "Paired on "));

    // ---- sharing it with the local network too, and not any more
    p.scanner.cfg.share_library = true;
    desk_until(&ctx, &mut p, "sharing", |p, _| p.net.server.as_ref().is_some_and(|s| !s.is_private()) && p.remote.hub.as_ref().unwrap().offer().is_some());
    p.scanner.cfg.share_library = false;
    desk_until(&ctx, &mut p, "private again", |p, _| p.net.server.as_ref().is_some_and(|s| s.is_private()));
    p.scanner.cfg.remote_control = false;
    desk_until(&ctx, &mut p, "both private", |p, _| p.remote.server.as_ref().is_some_and(|s| s.is_private()));
    assert_eq!(library(&ctx, &mut p, "when nothing is shared").unwrap().unwrap().songs.len(), 2, "the phone still has it");

    // ---- the app is closed and opened again: nothing to do for the user
    p.on_exit();
    drop(p);
    let (wall, asked) = firewall(false, false);
    let mut p = computer(&ctx, &tmp, &cfg, wall);
    assert_eq!(library(&ctx, &mut p, "after a restart").unwrap().unwrap().songs.len(), 2);

    // ---- a firewall that keeps them out is said, and can be asked again; a code works either way
    p.go(Page::Network(String::new()));
    desk_until(&ctx, &mut p, "the warning", |_, t| shows(t, "Windows Firewall may keep your paired devices out."));
    assert_eq!(asked.times.load(Ordering::SeqCst), 0, "not asked without a click");
    click(&ctx, &mut p, "Show a Code…");
    desk_until(&ctx, &mut p, "a code", |_, t| code_in(t).is_some());
    assert_eq!(asked.times.load(Ordering::SeqCst), 1);
    click(&ctx, &mut p, "Cancel");
    desk_until(&ctx, &mut p, "no code", |_, t| code_in(t).is_none() && shows(t, "Show a Code…"));
    asked.says_yes.store(true, Ordering::SeqCst);
    click(&ctx, &mut p, "Let Them In…");
    desk_until(&ctx, &mut p, "the rule", |_, t| !shows(t, "Windows Firewall may keep"));
    assert!(asked.open.load(Ordering::SeqCst));

    // ---- Remove: it is let in no more, and nothing runs for it
    click(&ctx, &mut p, "Remove");
    desk_until(&ctx, &mut p, "the end of it", |p, t| !shows(t, "My Phone") && p.net.server.is_none());
    assert_eq!(p.state.remote_paired.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Studio Mac"]);
    let ask = std::thread::spawn({
        let (base, token) = (base.clone(), got.token.clone());
        move || remote::library(&base, &token, None, "")
    });
    desk_until(&ctx, &mut p, "the refusal", |_, _| ask.is_finished());
    let e = ask.join().unwrap().unwrap_err();
    assert!(e == remote::NOT_PAIRED || e == realhires::link::NO_ANSWER, "{e}");
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

// ---------------------------------------------------------------------------- the phone ---

/// The computer with the songs: the core's servers and node, and what its app does between.
struct Pc {
    hub: Arc<Hub>,
    remote: remote::Server,
    media: netshare::Server,
    node: Node,
}

impl Pc {
    fn new(tmp: &Path, songs: &[Track]) -> Pc {
        let hub = Hub::new("Office PC", vec![]);
        hub.set_songs(Songs::new(songs));
        hub.set_linked_only(true);
        let cfg = netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-media"), covers: Some(tmp.join("pc-covers")) };
        let media = netshare::Server::start_private(cfg, Library::new(songs, &[], &Titles::default())).unwrap();
        let mut state = PlayerState::default();
        state.set_liked(&songs[0].path, true);
        hub.set_offer(Some(Offer { generation: 1, media_port: media.port, data: Data::of(&state), history: None, ..Default::default() }));
        let cfg = remote::Config { port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("pc-rc")) };
        Pc { remote: remote::Server::start_private(cfg, hub.clone()).unwrap(), hub, media, node: Node::new(config(tmp, "pc")) }
    }

    fn let_in(&self) {
        let keys: Vec<String> = self.hub.paired().into_iter().map(|p| p.key).collect();
        self.node.serve(&keys, self.remote.port, self.media.port);
    }

    fn code(&self) -> String {
        let hub = self.hub.clone();
        self.node.offer(move |a| Admitted { token: hub.admit(&a.name, &a.id, &a.key), name: hub.name(), id: netshare::udn_for("office-remote"), key: String::new() });
        let t0 = Instant::now();
        loop {
            match self.node.offered() {
                Offered::Code(c, _) => return c,
                other => assert!(other == Offered::Preparing && t0.elapsed() < Duration::from_secs(20), "{other:?}"),
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Frames until `done`, while the computer lets its paired devices in as its app does.
fn until(ctx: &egui::Context, p: &mut Player, pc: &Pc, what: &str, done: impl Fn(&mut Player) -> bool) {
    run_until(ctx, p, what, |p| {
        pc.let_in();
        done(p)
    });
}

fn typed(ctx: &egui::Context, p: &mut Player, code: &str) {
    tap_hit(ctx, p, "link_code");
    type_into(ctx, p, crate::linkctl::code_id(), code);
    let t = settle(ctx, p);
    tap(ctx, p, at(&t, "Connect").center());
}

#[test]
fn a_code_brings_a_computers_library_to_the_phone_255() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-link255b-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 3)).collect();
    let pc = Pc::new(&tmp, &songs);
    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    p.link.config = Some(config(&tmp, "phone"));

    // ---- the Network page of a phone without a computer: what to do, and the box
    p.go(Page::Network(String::new()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "To use your computer's library on this phone, from anywhere"), "{t:?}");
    assert!(hit(&p, "link_code").bottom() < 400.0, "near the top: {:?}", hit(&p, "link_code"));
    typed(&ctx, &mut p, "ABC");
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "The code has eight letters and digits."), "{t:?}");

    // ---- the code of the computer: typed once, and its library is open
    p.link.typed.clear();
    let code = pc.code().replace(' ', "").to_lowercase();
    typed(&ctx, &mut p, &code);
    until(&ctx, &mut p, &pc, "the library", |p| p.connlib.is_connected());
    assert_eq!(p.page, Page::Library);
    assert_eq!(p.lib.tracks.len(), 3);
    let link = p.state.remote_links[0].clone();
    assert_eq!((p.state.remote_links.len(), link.name.as_str(), link.key.clone(), link.phone), (1, "Office PC", pc.node.key(), false));
    assert_eq!(p.state.connected_library, link.location);
    assert!(link.location.starts_with("http://127.0.0.1:"));
    let location = link.location.clone();
    assert_eq!(p.library_stand(&location), Stand::InUse);
    assert_eq!(p.link_trouble(), "");
    let first = p.lib.tracks[0].path.clone();
    assert!(p.state.is_liked(&first) && first.starts_with(location.trim_end_matches("description.xml")), "{first}");
    p.play_list(vec![first.clone()], None, "Desk Album");
    until(&ctx, &mut p, &pc, "its song", |p| p.is_playing() && p.engine.position().is_some_and(|x| x > 0.3));
    assert!(p.engine.last_error.is_empty(), "{}", p.engine.last_error);

    // ---- its row on the Network page, like any other computer's; another one can be added
    p.go(Page::Network(String::new()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Office PC's library") && shows(&t, "This phone's library") && shows(&t, "Add a Computer…"), "{t:?}");
    assert!(p.phone.hit("link_code").is_none() && !t.iter().any(|(s, _)| s.contains("127.0.0.1")), "{t:?}");
    assert!(t.iter().filter(|(s, _)| !s.trim().is_empty()).all(|(_, r)| r.right() <= W), "{t:?}");
    tap(&ctx, &mut p, at(&t, "Add a Computer…").center());
    settle(&ctx, &mut p);
    assert!(p.phone.hit("link_code").is_some());
    let own_key = "library:own".to_string();
    tap_row(&ctx, &mut p, &own_key);
    until(&ctx, &mut p, &pc, "the phone's library", |p| p.connlib.connected.is_none() && p.lib.tracks.len() == 1 && p.lib.tracks[0].path == own.path);
    // (2.55.1: the connection ends with it, long before the minute without use)
    let left = Instant::now();
    until(&ctx, &mut p, &pc, "the end of the connection", |p| p.link.way(&link.key).is_none());
    assert!(left.elapsed() < Duration::from_secs(30), "{:?}", left.elapsed());

    // ---- one tap, and it is in use again
    p.go(Page::Network(String::new()));
    settle(&ctx, &mut p);
    let key = format!("library:{location}");
    assert!(row(&p, &key).bottom() < 400.0);
    tap_row(&ctx, &mut p, &key);
    until(&ctx, &mut p, &pc, "the library again", |p| p.connlib.is_connected());

    // ---- the app is opened again while another program has the port of its door
    p.save_state();
    p.on_exit();
    let cfg = p.scanner.cfg.clone();
    drop(p);
    let port = realhires::upnp::split_url(&location).unwrap().1;
    let t0 = Instant::now();
    let taken = loop {
        match std::net::TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => break l,
            Err(e) => assert!(t0.elapsed() < Duration::from_secs(20), "{e}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    p.play_on.target = p.net.search_target;
    p.link.config = Some(config(&tmp, "phone"));
    until(&ctx, &mut p, &pc, "the library at the start", |p| p.connlib.is_connected());
    let moved = p.state.remote_links[0].location.clone();
    assert!(moved != location && p.state.connected_library == moved, "{moved}");
    assert!(p.lib.tracks.iter().all(|t| t.path.starts_with(moved.trim_end_matches("description.xml"))));
    drop(taken);

    // ---- found on the local network too: it is still asked through its door
    p.remote.players = vec![remote::Player { location: "http://192.0.2.7:52101/description.xml".into(), name: "Office PC".into(), udn: netshare::udn_for("office-remote"), plays: true, ..Default::default() }];
    assert_eq!(p.library_computers(), [(moved.clone(), "Office PC".to_string())]);
    p.link_moved("http://192.0.2.7:52101/description.xml");
    p.connect_library("http://192.0.2.7:52101/description.xml");
    assert_eq!((p.state.remote_links[0].location.as_str(), p.connlib.connecting()), (moved.as_str(), None));

    // ---- the pairing is removed on the computer: said, and made again by a new code
    pc.hub.forget(&pc.hub.paired()[0].id.clone());
    pc.hub.admit("Another", "uuid:another", &Node::new(config(&tmp, "another")).key());
    until(&ctx, &mut p, &pc, "the refusal", |p| p.connlib.connected.as_ref().is_some_and(|c| c.error == remote::NOT_PAIRED));
    p.go(Page::Network(String::new()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Office PC no longer accepts this phone. Pair them again."), "{t:?}");
    tap(&ctx, &mut p, at(&t, "Pair Again…").center());
    settle(&ctx, &mut p);
    let code = pc.code();
    typed(&ctx, &mut p, &code);
    until(&ctx, &mut p, &pc, "the new pairing", |p| p.connlib.connected.as_ref().is_some_and(|c| c.error.is_empty()) && p.lib.tracks.len() == 3 && !p.link.pairing);
    assert_eq!(p.state.remote_links.len(), 1);
    assert_ne!(p.state.remote_links[0].token, link.token);

    // ---- Forget This Computer: this phone's own library, and the box for a code again
    let at_home = p.state.remote_links[0].location.clone();
    p.remote_forget(&at_home);
    until(&ctx, &mut p, &pc, "its own library", |p| p.lib.tracks.len() == 1 && p.lib.tracks[0].path == own.path);
    p.go(Page::Network(String::new()));
    settle(&ctx, &mut p);
    assert!(p.phone.hit("link_code").is_some() && p.state.remote_links == Vec::<Link>::new());
    p.on_exit();
    run(&ctx, &mut p, vec![]);
    drop(p);
    pc.node.stop_serving();
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.58 / Android 1.11 (the user's "Let's implement that" to a data saver, 2026-12-26): on mobile
/// data the computer's songs come smaller, and Playback info says so; with the setting off, or on
/// Wi-Fi, they come as they are.
#[test]
fn a_computers_songs_come_smaller_on_mobile_data_258() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-link255c-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 3)).collect();
    for t in &songs {
        // (noise, as large as music; the sine of `song()` is smaller than any Opus of it)
        let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "anoisesrc=d=8:c=pink:r=48000:a=0.05", "-ac", "2", "-sample_fmt", "s32", &t.path];
        assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    }
    let pc = Pc::new(&tmp, &songs);
    let ctx = egui::Context::default();
    let (mut p, _) = phone(&ctx, &tmp);
    p.link.config = Some(config(&tmp, "phone"));
    p.go(Page::Network(String::new()));
    settle(&ctx, &mut p);
    let code = pc.code();
    typed(&ctx, &mut p, &code);
    until(&ctx, &mut p, &pc, "the library", |p| p.connlib.is_connected());
    let path = |p: &Player, title: &str| p.lib.tracks.iter().find(|t| t.title == title).unwrap().path.clone();
    let mut came = |p: &mut Player, title: &str| -> bool {
        let song = path(p, title);
        settle(&ctx, p); // (the app looks at the network in every frame)
        p.play_list(vec![song.clone()], None, "Desk Album");
        until(&ctx, p, &pc, title, |p| p.engine.position().is_some_and(|x| x > 0.3) && p.output_info().is_some_and(|o| o.path == song));
        assert!(p.engine.last_error.is_empty(), "{}", p.engine.last_error);
        p.output_info().unwrap().facts.smaller
    };

    let _wifi_again = Metered;
    Metered::on(true);
    assert!(came(&mut p, "One"), "on mobile data");
    p.open_info();
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Data saver") && t.iter().any(|(s, _)| s.contains("Opus · 256 kbps")), "{t:?}");
    p.info = None;
    p.scanner.cfg.save_mobile_data = false;
    assert!(!came(&mut p, "Two"), "turned off");
    p.scanner.cfg.save_mobile_data = true;
    Metered::on(false);
    assert!(!came(&mut p, "Three"), "on Wi-Fi");
    p.open_info();
    assert!(!shows(&settle(&ctx, &mut p), "Data saver"));
    p.on_exit();
    run(&ctx, &mut p, vec![]);
    drop(p);
    pc.node.stop_serving();
    let _ = std::fs::remove_dir_all(&tmp);
}
