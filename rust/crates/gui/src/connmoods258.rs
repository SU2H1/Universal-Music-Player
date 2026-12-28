//! 2.58 / Android 1.11.0: the moods and the profiles of a computer whose library is in use
//! (`connlib.rs`; the tests, Rust app only), after the user's asks of 2026-12-26: "I would like
//! mood changes to be transferred to pc" and "If there are profiles on PC, you should be able to
//! select them"; headlessly and on 127.0.0.1.
//!
//! * The phone (412 x 915): Who's Listening on …? the first time the library is opened, Kid's
//!   likes and moods in place of those of the profile in use on the computer, a mood changed here
//!   sent as Kid's, the choice kept for the next time, another one from the picture beside
//!   Disconnect; a computer of an older version says why its moods cannot be changed.
//! * The computer: what it offers and what it does with the changes, those of a profile that is not
//!   in use included.

use std::collections::HashMap;
use std::sync::Arc;

use realhires::connlib::{Change, Data};
use realhires::moods::{self, Mood};
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::{self, PlayerState};
use realhires::profiles::{self, Profiles, FIRST};
use realhires::remote::{self, Hub, Offer};
use realhires::settings::Settings;
use realhires::i18n;

use crate::phonelibrary253::{at, free_udp_port, hit, isolate, pair, phone, run_until, serve, settle, shows, song, tap, tap_row, W};
use crate::player::{NameAction, Page, Player};

fn mood(name: &str, bpm: i64) -> Mood {
    Mood { mood: name.into(), bpm, ..Default::default() }
}

/// The computer: Parent's profile is in use, and Kid has a profile too.  (Kid's lists are read of the
/// computer's own files, which are this process's: `profiles::peek_state()`.)
pub(crate) struct Office {
    pub(crate) hub: Arc<Hub>,
    pub(crate) offer: Offer,
    pub(crate) kid: String,
    pub(crate) kid_file: std::path::PathBuf,
    pub(crate) media: netshare::Server,
}

pub(crate) fn office(tmp: &std::path::Path, songs: &[Track]) -> Office {
    let media = netshare::Server::start(
        netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-media"), covers: Some(tmp.join("pc-covers")) },
        Library::new(songs, &[], &Titles::default()),
    )
    .unwrap();
    let mut list = Profiles::default();
    list.set_enabled(true, "Parent", 1.0);
    let kid = list.add("Kid", &Settings::default(), 2.0).unwrap();
    let mut parent = PlayerState::default();
    parent.set_liked(&songs[0].path, true);
    parent.save_own_mood(None, "Study", false).unwrap();
    let mut kids = PlayerState::default();
    kids.set_liked(&songs[1].path, true);
    let kid_file = profiles::profile_dir(&kid).join(playerstate::FILE_NAME);
    playerstate::save(&kids, Some(&kid_file)).unwrap();
    let analysed: Arc<HashMap<String, Mood>> = Arc::new([(songs[0].path.clone(), mood("Sad", 80)), (songs[1].path.clone(), mood("Happy", 120))].into());
    let hub = Hub::new("Office PC (Universal Music Player)", vec![]);
    hub.set_songs(remote::Songs::new(songs));
    let offer = Offer {
        generation: 1,
        media_port: media.port,
        data: Data::of(&parent),
        history: None,
        moods: Some([analysed.clone(), analysed]),
        profiles: list.profiles.clone(),
        profile: FIRST.into(),
        instrumental: None,
        songs_generation: 1,
    };
    hub.set_offer(Some(offer.clone()));
    Office { hub, offer, kid, kid_file, media }
}

/// The profile in use is process-wide: the first again when the test ends, passed or not.
struct FirstAgain;

impl Drop for FirstAgain {
    fn drop(&mut self) {
        profiles::set_active(FIRST);
    }
}

#[test]
fn a_phone_chooses_its_profile_and_changes_moods_of_a_computers_songs_258() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connmoods258a-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 3)).collect();
    let code = |i: usize| netshare::song_hash(&songs[i].path);
    let Office { hub, offer, kid, kid_file, media: _media } = office(&tmp, &songs);
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();

    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    p.state.remote_links = vec![link];
    p.state.set_song_mood(&[own.path.clone()], "Chill");
    p.save_state();

    // ---- the first time its library is opened here: whose is it?
    p.go(Page::Network(String::new()));
    settle(&ctx, &mut p);
    tap_row(&ctx, &mut p, &format!("library:{location}"));
    run_until(&ctx, &mut p, "the library", |p| p.connlib.is_connected());
    let t = settle(&ctx, &mut p);
    assert!(p.connlib.picker && shows(&t, "Who's Listening on Office PC?") && shows(&t, "Parent") && shows(&t, "Kid"), "{t:?}");
    assert!(shows(&t, "Add Profile") && !shows(&t, "Manage Profiles"), "the others are the computer's: {t:?}");
    assert!(p.state.is_liked(&p.lib.tracks.iter().find(|t| t.title == "One").unwrap().path.clone()), "until then, the lists of the one in use there");
    tap(&ctx, &mut p, at(&t, "Kid").center());
    run_until(&ctx, &mut p, "Kid's lists", |p| p.connlib.connected.as_ref().is_some_and(|c| c.profile == kid));
    assert!(!p.connlib.picker);
    let path = |p: &Player, title: &str| p.lib.tracks.iter().find(|t| t.title == title).unwrap().path.clone();
    let (one, two) = (path(&p, "One"), path(&p, "Two"));
    assert!(p.state.is_liked(&two) && !p.state.is_liked(&one));
    assert!(p.state.own_moods.is_empty(), "Study is Parent's");
    assert_eq!(p.state.remote_links[0].profile, kid);

    // ---- the moods the computer found; a change here goes there, as Kid's
    assert_eq!((p.moods.map[&one].mood.as_str(), p.moods.map[&two].bpm), ("Sad", 120));
    assert!(!p.moods.map.contains_key(&own.path), "the phone's own songs are not here");
    assert_eq!(p.mood_page_songs("mood", "Happy"), [two.clone()]);
    p.go(Page::AllSongs);
    let t = settle(&ctx, &mut p);
    let more = egui::pos2(W - 34.0, at(&t, "One").bottom()); // (its ⋯)
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Add to Playlist or Mood…").center());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Moods") && shows(&t, "New Mood…"), "{t:?}");
    tap(&ctx, &mut p, at(&t, "Happy").center());
    let mut both = p.mood_page_songs("mood", "Happy");
    both.sort();
    let mut want = vec![one.clone(), two.clone()];
    want.sort();
    assert_eq!(both, want, "seen at once");
    p.new_mood("Homework", false, &[two.clone()]).unwrap();
    let mut got: Vec<(String, Vec<Change>)> = vec![];
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while got.iter().map(|(_, c)| c.len()).sum::<usize>() < 3 {
        assert!(std::time::Instant::now() < until, "{got:?}");
        settle(&ctx, &mut p);
        got.extend(hub.take_changes());
    }
    assert!(got.iter().all(|(whose, _)| *whose == kid), "{got:?}");
    let all: Vec<Change> = got.into_iter().flat_map(|(_, c)| c).collect();
    assert!(all.iter().any(|c| matches!(c, Change::SongMoods { code: c, choices } if *c == code(0) && choices.contains(&"Happy".to_string()) && !choices.contains(&"not:Sad".to_string()))), "{all:?}");
    assert!(all.iter().any(|c| matches!(c, Change::OwnMood { old: None, name, auto: false } if name == "Homework")), "{all:?}");
    // (the computer saves them, and its next answer has them)
    let paths = hub.songs();
    profiles::change_state(&kid, |st| realhires::connlib::apply(&all, st, &|c: &str| paths.path_of(c).map(str::to_string)).changed).unwrap();
    let on_disk = playerstate::load(Some(&kid_file));
    assert_eq!(on_disk.own_moods.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["Homework"]);
    assert!(on_disk.song_moods[&songs[0].path].contains(&"Happy".to_string()));
    run_until(&ctx, &mut p, "the computer's answer", |p| p.moods.analysed.get(&one).is_some_and(|m| m.by == moods::BY_YOU));
    p.moods_changed(); // (the next change of any mood: the choices are not lost)
    assert_eq!(p.moods.map[&one].by, moods::BY_YOU);
    assert!(p.moods.map[&two].moods().any(|m| m == "Homework"), "{:?}", p.moods.map[&two]);

    // ---- the phone's own moods and lists are left alone, and come back with Disconnect
    let kept = playerstate::load(None);
    assert_eq!(kept.song_moods.keys().collect::<Vec<_>>(), [&own.path]);
    assert!(kept.own_moods.is_empty() && kept.liked.is_empty());
    p.disconnect_library();
    settle(&ctx, &mut p);
    assert_eq!(p.state.song_moods.keys().collect::<Vec<_>>(), [&own.path]);
    assert!(p.state.own_moods.is_empty() && !p.moods.map.contains_key(&one));

    // ---- the next time: Kid's at once, without a question; another one from the picture
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the library again", |p| p.connlib.is_connected());
    settle(&ctx, &mut p);
    assert!(!p.connlib.picker && p.connlib.connected.as_ref().unwrap().profile == kid);
    let pic = p.connlib.profile_button.expect("Kid's picture beside Disconnect");
    assert!(pic.right() <= hit(&p, "connected_button").left() && pic.right() < W);
    tap(&ctx, &mut p, pic.center());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Who's Listening on Office PC?"), "{t:?}");
    let back = p.phone.page_hits.iter().find(|(k, _)| *k == "back").unwrap().1;
    tap(&ctx, &mut p, back.center()); // Back: Kid's still
    settle(&ctx, &mut p);
    assert!(!p.connlib.picker && p.state.remote_links[0].profile == kid);
    let pic = p.connlib.profile_button.unwrap();
    tap(&ctx, &mut p, pic.center());
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Parent").center());
    run_until(&ctx, &mut p, "Parent's lists", |p| p.connlib.connected.as_ref().is_some_and(|c| c.profile == FIRST));
    assert!(p.state.is_liked(&one) && !p.state.is_liked(&two));
    assert_eq!(p.state.own_moods.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["Study"]);

    // ---- a new profile there, made from the phone: the phone's own once that computer has it
    let pic = p.connlib.profile_button.unwrap();
    tap(&ctx, &mut p, pic.center());
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Add Profile").center());
    settle(&ctx, &mut p);
    assert!(p.name_dialog.take().is_some() && p.connlib.picker);
    assert_eq!(p.apply_name(NameAction::NewConnectedProfile, "kid"), Err("There is already a profile called “kid”.".into()));
    p.apply_name(NameAction::NewConnectedProfile, " Guest ").unwrap();
    let mut asked = vec![];
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while asked.is_empty() {
        assert!(std::time::Instant::now() < until);
        settle(&ctx, &mut p);
        asked.extend(hub.take_changes().into_iter().flat_map(|(_, c)| c));
    }
    assert_eq!(asked, [Change::NewProfile { name: "Guest".into() }]);
    assert_eq!(p.connlib.connected.as_ref().unwrap().profile, FIRST, "not before it is there");
    let mut list = Profiles { enabled: true, profiles: offer.profiles.clone(), ..Default::default() };
    let guest = list.add("Guest", &Settings::default(), 3.0).unwrap();
    hub.set_offer(Some(Offer { generation: 5, profiles: list.profiles.clone(), ..offer.clone() }));
    run_until(&ctx, &mut p, "Guest's lists", |p| p.connlib.connected.as_ref().is_some_and(|c| c.profile == guest));
    assert!(!p.connlib.picker && p.state.remote_links[0].profile == guest && p.state.liked.is_empty());

    // ---- a computer of an older version, without profiles and moods: said, and nothing changes
    hub.set_offer(Some(Offer { generation: 9, moods: None, profiles: vec![], profile: String::new(), ..offer.clone() }));
    run_until(&ctx, &mut p, "the older version", |p| p.connlib.connected.as_ref().is_some_and(|c| !c.tells_moods));
    settle(&ctx, &mut p);
    assert!(p.connlib.profile_button.is_none() && p.moods.map.is_empty());
    hub.take_changes();
    p.set_song_mood(&[one.clone()], "Happy");
    let t = settle(&ctx, &mut p);
    let (_, note) = t.iter().find(|(s, _)| s == "The moods of Office PC's songs can be changed here once it has version 2.58.0 or newer.").unwrap_or_else(|| panic!("{t:?}")).clone();
    assert!(note.left() > 0.0 && note.right() < W && note.height() > 20.0, "whole, on two lines: {note:?}");
    tap(&ctx, &mut p, note.center());
    assert!(p.lcd_note.is_none() && p.page == Page::Library, "a tap takes it away, and only that");
    assert!(p.state.song_moods.is_empty() && hub.take_changes().is_empty());
    // (Android 1.12.1: Properties, the tooltip and the Library page say it too, instead of "Not
    // analysed yet", until it is updated)
    let older = "Office PC needs version 2.58.0 or newer";
    let facts = |p: &Player| p.connected_song_facts(&one).iter().find(|(k, _)| *k == "Mood (estimated)").unwrap().1.clone();
    assert_eq!((facts(&p), crate::moodpages::mood_tip(&one), p.moods_library_entry().count), (older.into(), older.into(), older.into()));
    hub.set_offer(Some(Offer { generation: 10, moods: Some(Default::default()), profiles: vec![], profile: String::new(), ..offer }));
    run_until(&ctx, &mut p, "the newer version", |p| p.connlib.connected.as_ref().is_some_and(|c| c.tells_moods));
    assert_eq!((facts(&p), p.moods_library_entry().count), ("Not analysed yet".into(), "Not analysed yet".into()));
    p.disconnect_library();
    p.on_exit();
    drop(p);
    server.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_computer_keeps_what_a_phone_changed_for_each_profile_258() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _first = FirstAgain;
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connmoods258b-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&tmp.join("Music"), i + 1, t, "Desk Album", 3)).collect();
    let code = |i: usize| netshare::song_hash(&songs[i].path);
    let store = moods::MoodStore::open(None).unwrap();
    for (i, (name, bpm)) in [("Sad", 80), ("Happy", 120)].iter().enumerate() {
        store.put(&songs[i].path, 1, 1, &mood(name, *bpm)).unwrap();
    }
    drop(store);
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    cfg.share_library = true;
    cfg.remote_control = true;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    p.play_on.target = p.net.search_target;
    p.net.config = Some(netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-pc"), covers: Some(tmp.join("pc-covers")) });
    p.remote.config = Some(remote::Config { port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("rc")) });
    run_until(&ctx, &mut p, "the library and its servers", |p| p.lib.tracks.len() == 2 && !p.library_updating() && p.library_offer().is_some() && p.remote.hub.as_ref().is_some_and(|h| h.songs().path_of(&code(0)).is_some()));

    // ---- without profiles: none are told; the moods are
    let offer = p.library_offer().unwrap();
    assert!(offer.profiles.is_empty() && offer.profile.is_empty());
    assert_eq!(offer.moods.as_ref().unwrap()[0].len(), 2);
    let first = offer.generation;
    assert_eq!(p.library_offer().unwrap().generation, first, "nothing changed");

    // ---- a mood changed on the phone: saved, shown, and told on
    p.apply_library_changes("", &[Change::OwnMood { old: None, name: "Study".into(), auto: false }, Change::SongMoods { code: code(0), choices: vec!["Study".into(), "not:Sad".into()] }]);
    assert_eq!(p.moods.map[&songs[0].path].moods().collect::<Vec<_>>(), ["Study"]);
    let kept = playerstate::load(None).song_moods[&songs[0].path].clone();
    assert_eq!(kept[..2], ["Study".to_string(), "not:Sad".to_string()], "{kept:?}");
    let offer = p.library_offer().unwrap();
    assert_ne!(offer.generation, first);
    p.go(Page::Mood("mood", "Study".into()));
    p.apply_library_changes("", &[Change::OwnMood { old: Some("Study".into()), name: "Exam".into(), auto: false }]);
    assert_eq!(p.page, Page::Mood("mood", "Exam".into()), "the page follows the new name");
    assert_eq!(p.moods.map[&songs[0].path].moods().collect::<Vec<_>>(), ["Exam"]);
    p.apply_library_changes("", &[Change::DeleteOwnMood { name: "Exam".into() }]);
    assert!(p.page == Page::Moods && p.state.own_moods.is_empty());

    // ---- a phone makes a profile here: profiles are on then, and the one in use stays in use
    let was = p.state.clone();
    for _ in 0..2 {
        p.apply_library_changes("", &[Change::NewProfile { name: "Guest".into() }]); // (the second time it is there)
    }
    assert!(p.profiles.list.enabled && p.profile_in_use() == FIRST && p.state == was);
    assert_eq!(Profiles::load(None).profiles.iter().skip(1).map(|p| p.name.clone()).collect::<Vec<_>>(), ["Guest"]);

    // ---- two more: a phone's changes go to the one it says, in use here or not
    let kid = p.profiles.list.add("Kid", &p.scanner.cfg.clone(), 2.0).unwrap();
    let offer = p.library_offer().unwrap();
    assert_eq!((offer.profiles.len(), offer.profile.as_str()), (3, FIRST));
    let before = (offer.generation, p.state.clone());
    let play = realhires::stats::Play { path: code(1), started: 1000.0, seconds: 3.0, duration: 3.0, title: "Two".into(), ..Default::default() };
    p.apply_library_changes(&kid, &[Change::Like { code: code(1), on: true }, Change::SongMoods { code: code(1), choices: vec!["Chill".into(), "not:Happy".into()] }, Change::Plays(vec![play])]);
    let kids = playerstate::load(Some(&profiles::profile_dir(&kid).join(playerstate::FILE_NAME)));
    assert_eq!((kids.liked.clone(), kids.song_moods.keys().cloned().collect::<Vec<_>>()), (vec![songs[1].path.clone()], vec![songs[1].path.clone()]));
    assert_eq!(p.state, before.1, "the lists in use here are left alone");
    let h = p.history.as_ref().unwrap();
    assert_eq!((h.plays_of(&profiles::plays_key(&kid), 0.0, None).len(), h.plays(0.0, None).len()), (1, 0));
    p.apply_library_changes(FIRST, &[Change::Like { code: code(0), on: true }]);
    assert!(p.state.is_liked(&songs[0].path));
    // one that is gone: nothing changes
    let was = p.state.clone();
    p.apply_library_changes("gone", &[Change::Like { code: code(1), on: true }]);
    assert_eq!(p.state, was);
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// On a computer the question is a window; its X keeps the lists that are shown.
#[test]
fn a_computer_asks_too_whose_library_it_is_258() {
    use crate::closebuttons::{close_whos_listening, run, run_until, settle};
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connmoods258c-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 3)).collect();
    let office = office(&tmp, &songs);
    let server = serve(&office.hub, 0, &tmp);
    let link = pair(&office.hub, &server);
    let location = link.location.clone();
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    p.play_on.target = p.net.search_target;
    p.state.remote_links = vec![link];
    settle(&ctx, &mut p);
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the library", |p| p.connlib.is_connected());
    close_whos_listening(&ctx, &mut p, "Who's Listening on Office PC?");
    assert!(!p.connlib.picker);
    assert_eq!(p.state.remote_links[0].profile, FIRST, "the lists that are shown");
    // the bar above the pages: whose they are, and the way to choose again
    let d = settle(&ctx, &mut p);
    assert!(d.texts.iter().any(|(t, _)| t == "Profile: Parent…"), "{:?}", d.texts);
    // its songs' moods are in their menus, one's own or several chosen
    p.go(Page::AllSongs);
    let d = settle(&ctx, &mut p);
    let row = d.texts.iter().rev().find(|(t, r)| t == "One" && r.left() > 200.0).unwrap().1.center();
    for several in [false, true] {
        if several {
            p.selected_songs.extend(p.lib.tracks.iter().map(|t| t.path.clone()));
        }
        for pressed in [true, false] {
            run(&ctx, &mut p, vec![egui::Event::PointerMoved(row), egui::Event::PointerButton { pos: row, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() }]);
        }
        let d = settle(&ctx, &mut p);
        assert!(d.texts.iter().any(|(t, _)| t == "Add to Mood"), "{several}: {:?}", d.texts);
        egui::Popup::close_all(&ctx);
        settle(&ctx, &mut p);
    }
    p.connlib.picker = true;
    settle(&ctx, &mut p);
    let kid = p.connlib.tiles.iter().find(|(id, _)| *id == office.kid).unwrap().clone();
    p.choose_connected_profile(&kid.0);
    run_until(&ctx, &mut p, "Kid's lists", |p| p.connlib.connected.as_ref().is_some_and(|c| c.profile == kid.0));
    let d = settle(&ctx, &mut p);
    assert!(d.texts.iter().any(|(t, _)| t == "Profile: Kid…"), "{:?}", d.texts);
    p.disconnect_library();
    p.on_exit();
    drop(p);
    server.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}
