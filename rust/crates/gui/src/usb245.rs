//! 2.45 / Android 1.7: songs, playlists, lyrics files, likes and dislikes copied to a phone over a
//! plain USB cable, both apps one after the other, headlessly (`usb245.rs` of the core tests has
//! what they share).  The phone is `mtp-rs`'s virtual one, a folder.
//!
//! * The phone's app (412 x 915) writes its list with nothing turned on.
//! * The computer (1024 x 768): a phone that is plugged in has a row at the foot of the sidebar; its
//!   page needs no pairing, says what is missing and copies it.
//! * The phone's app, opened again, has the songs, the playlist and the marks, and the note is gone.

use egui::{pos2, vec2, Event, Pos2, Rect, Vec2};
use mtp_rs::virtual_device::{register_virtual_device, unregister_virtual_device, VirtualDeviceConfig, VirtualStorageConfig};
use realhires::netshare::song_hash;
use realhires::phoneusb::{self, Plugged, Tray};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::jobs::JobKind;
use crate::phonesend::{phone_key, usb_location};
use crate::player::{Page, Player};

const DESKTOP: Vec2 = vec2(1024.0, 768.0);
const PHONE: Vec2 = vec2(412.0, 915.0);

/// This app's own files are in `dir` from now on.
fn app_in(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", dir.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, dir.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, dir.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, dir.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, dir.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, dir.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, dir.join("trash"));
    std::env::set_var(realhires::applog::LOGS_ENV, dir.join("logs"));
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

/// Android's name of the storage.
const STORAGE: &str = "/storage/emulated/0";

/// Rewrites the files `<start>*.json` in `dir`, which name songs of the folder `storage`, as if
/// that were a phone's storage, or back from there.  (The phone's app runs on this system here,
/// and a computer must get along with a phone's paths, on Windows above all.)
fn renamed(dir: &Path, start: &str, storage: &Path, songs: &[&str], to_phone: bool) {
    let storage = storage.to_string_lossy();
    let there = |p: &str| format!("{STORAGE}{}", p[storage.len()..].replace('\\', "/"));
    let quoted = |p: &str| p.replace('\\', "\\\\");
    let mut pairs: Vec<(String, String)> = songs.iter().map(|p| (song_hash(p), song_hash(&there(p)))).collect();
    let music = format!("{storage}{}Music", std::path::MAIN_SEPARATOR);
    pairs.extend(songs.iter().copied().chain([music.as_str(), &*storage]).map(|p| (quoted(p), there(p))));
    for e in std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(start)) {
        let mut text = std::fs::read_to_string(e.path()).unwrap();
        for (here, there) in &pairs {
            text = if to_phone { text.replace(here, there) } else { text.replace(there, here) };
        }
        std::fs::write(e.path(), text).unwrap();
    }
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
fn songs_go_to_the_phone_over_a_usb_cable_245() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-usb245-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let (storage, pc_music) = (tmp.join("storage"), tmp.join("pc-music"));
    let phone_music = storage.join("Music");
    let one_there = song(&phone_music.join("Desk Album"), 1, "One", "Desk Album");
    let one = song(&pc_music.join("Desk Album"), 1, "One", "Desk Album");
    let two = song(&pc_music.join("Desk Album"), 2, "Two", "Desk Album");
    let three = song(&pc_music.join("Other"), 1, "Three", "Other");
    std::fs::write(pc_music.join("Other").join("01 Three.lrc"), "[00:00.50]three\n").unwrap();
    let tray = Tray::of(&storage.join("Android").join("media").join(phoneusb::PACKAGE)).unwrap();
    let files = |start: &str| {
        let names = std::fs::read_dir(&tray.dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
        names.filter(|n| n.starts_with(start) && n.ends_with(".json")).count()
    };

    // ---- the phone's app: its list is there with nothing turned on
    app_in(&tmp.join("phone-app"));
    let phone = Screen::new(PHONE);
    let mut p = Player::new(&phone.ctx, settings(&phone_music), vec![]);
    p.tray.trays = Some(vec![tray.clone()]);
    phone.until(&mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.reading_library());
    p.new_playlist("Evening", &[one_there.clone()]);
    p.toggle_dislike(&one_there);
    p.save_state();
    phone.until(&mut p, "the list", |_| files("library-") == 1);
    p.net.search_target = Some(([127, 0, 0, 1], 9).into());
    p.go(Page::Network(String::new()));
    phone.press(&mut p, "Copy songs from a computer");
    phone.wait(&mut p, "Connect this phone to the computer with a USB cable");
    assert!(!p.remote_serves(), "nothing of the network is needed");
    // (the list follows the playlists)
    let list = || std::fs::read_dir(&tray.dir).unwrap().flatten().map(|e| std::fs::read_to_string(e.path()).unwrap_or_default()).collect::<String>();
    phone.until(&mut p, "the playlist in the list", |_| list().contains("Evening"));
    drop(p);
    let at = |place: &[&str]| realhires::paths::abspath(&place.iter().fold(phone_music.clone(), |d, n| d.join(n)).to_string_lossy());
    let (two_there, three_there) = (at(&["Desk Album", "02 Two.flac"]), at(&["Other", "01 Three.flac"]));
    renamed(&tray.dir, "library-", &storage, &[&one_there], true);
    assert!(list().contains("\"/storage/emulated/0/Music/Desk Album/01 One.flac\""), "{}", list());

    // ---- the computer
    let serial = "usb245-gui".to_string();
    let device = register_virtual_device(&VirtualDeviceConfig {
        serial: serial.clone(),
        storages: vec![VirtualStorageConfig { description: "Internal shared storage".into(), capacity: 8 << 30, backing_dir: storage.clone(), read_only: false }],
        ..Default::default()
    });
    app_in(&tmp.join("pc-app"));
    let pc = Screen::new(DESKTOP);
    let mut p = Player::new(&pc.ctx, settings(&pc_music), vec![]);
    p.net.search_target = Some(([127, 0, 0, 1], 9).into());
    pc.until(&mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.reading_library());
    p.new_playlist("evening", &[two.clone(), one.clone()]);
    p.toggle_like(&one); // (disliked on the phone: it keeps its own mark)
    p.toggle_like(&two);
    p.toggle_dislike(&three);
    let has_row = |p: &Player| p.jobs().iter().any(|j| j.kind == JobKind::Phone && j.text == "Copy songs to Pixel 8 Pro");
    assert!(!has_row(&p));
    let plugged = Plugged { key: serial.clone(), name: "Pixel 8 Pro".into() };
    p.phones.set_plugged(vec![plugged.clone()]);
    assert!(has_row(&p));
    pc.run(&mut p, vec![]);
    pc.run(&mut p, vec![]);
    let row = p.job_hits.rows.iter().find(|r| r.0 == JobKind::Phone).expect("the row").1;
    pc.click(&mut p, row.center());
    let location = usb_location(&serial);
    assert!(matches!(&p.page, Page::Network(k) if *k == phone_key(&location)), "{:?}", p.page);
    assert!(!has_row(&p), "it was seen");
    pc.wait(&mut p, "1 of your 3 songs are on the phone. 2 are not (");
    assert!(pc.shows(&mut p, "1 playlist · 1 like · 1 dislike"));
    pc.press(&mut p, "Copy to Phone");
    pc.wait(&mut p, "2 songs were copied to Pixel 8 Pro.");
    pc.wait(&mut p, "1 lyrics file · 1 playlist · 1 like · 1 dislike");
    pc.wait(&mut p, "Now open Universal Music Player on the phone");
    assert_eq!(std::fs::read_to_string(phone_music.join("Other").join("01 Three.lrc")).unwrap(), "[00:00.50]three\n");
    assert_eq!(std::fs::read(phone_music.join("Desk Album").join("02 Two.flac")).unwrap(), std::fs::read(&two).unwrap());
    // before the phone's app was opened, everything counts as there already
    pc.press(&mut p, "Done");
    pc.wait(&mut p, "All 3 songs of your library are on the phone.");
    assert_eq!(p.phones.views.get_mut(&location).unwrap().totals(), Default::default());
    // unplugged, and its place in the Network page
    p.go(Page::Network(String::new()));
    pc.wait(&mut p, "Connected by USB");
    p.phones.set_plugged(vec![]);
    pc.wait(&mut p, "To copy songs, playlists, likes and dislikes to your Android phone, connect it with a USB cable");
    p.go(Page::Network(phone_key(&location)));
    pc.wait(&mut p, "The phone is not connected by USB now");
    p.phones.set_plugged(vec![plugged]);
    pc.wait(&mut p, "All 3 songs of your library are on the phone.");
    drop(p);
    unregister_virtual_device(device.location_id);
    renamed(&tray.dir, "", &storage, &[&one_there, &two_there, &three_there], false);

    // ---- the phone's app, opened again
    app_in(&tmp.join("phone-app"));
    let mut p = Player::new(&phone.ctx, settings(&phone_music), vec![]);
    p.tray.trays = Some(vec![tray.clone()]);
    p.net.search_target = Some(([127, 0, 0, 1], 9).into());
    phone.until(&mut p, "the songs", |p| p.lib.tracks.len() == 3 && !p.reading_library() && !p.state.liked.is_empty());
    let list: Vec<(String, Vec<String>)> = p.state.playlists.iter().map(|l| (l.name.clone(), l.songs.clone())).collect();
    assert_eq!(list, [("Evening".to_string(), vec![two_there.clone(), one_there.clone()])], "the computer's order, its own name");
    assert_eq!(p.state.liked, [two_there]);
    let mut disliked = vec![one_there, three_there];
    disliked.sort();
    assert_eq!(p.state.disliked, disliked);
    phone.until(&mut p, "the note to go", |_| files("from-computer-") == 0);
    assert_eq!(files("library-"), 1);
    p.go(Page::Network(String::new()));
    phone.press(&mut p, "Copy songs from a computer");
    phone.wait(&mut p, "From ");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
