//! 2.58: a paired phone uses its own profile of the computer (the user's ask of 2026-12-26, "If
//! there are profiles on PC, you should be able to select them"), whichever is in use there: the
//! snapshot names the profiles, the lists, moods and plays are those of the one asked for, and its
//! changes are saved as that one's.

use std::collections::HashMap;
use std::sync::Arc;

use realhires::connlib::{self, Change, Data};
use realhires::moods::{self, Mood};
use realhires::musiclib::{Library, Track};
use realhires::playerstate::{self, PlayerState};
use realhires::profiles::{self, Profiles};
use realhires::remote::{self, Hub, Offer};
use realhires::settings::Settings;
use realhires::stats::Play;
use realhires::{netshare, upnp};

#[test]
fn a_phone_uses_its_own_profile_of_the_computer_258() {
    let tmp = std::env::temp_dir().join(format!("rhr-profiles258-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::env::set_var("REALHIRES_PLAYER", tmp.join("player.json"));
    std::env::set_var("REALHIRES_LIBRARY", tmp.join("library.sqlite"));
    std::env::remove_var("REALHIRES_PROFILES");

    let track = |n: &str| Track { path: realhires::paths::abspath(&tmp.join(format!("{n}.flac")).to_string_lossy()), title: n.into(), ..Default::default() };
    let tracks = [track("One"), track("Two")];
    let path = |i: usize| tracks[i].path.clone();
    let code = |i: usize| netshare::song_hash(&tracks[i].path);

    // two people use the computer; the first one's profile is in use
    let mut list = Profiles::default();
    list.set_enabled(true, "Parent", 1.0);
    let kid = list.add("Kid", &Settings::default(), 2.0).unwrap();
    list.set_picture(&kid, profiles::PREMADE[0].0);
    let mut parent = PlayerState::default();
    parent.set_liked(&path(0), true);
    playerstate::save(&parent, None).unwrap();
    let kid_file = profiles::profile_dir(&kid).join(playerstate::FILE_NAME);
    let mut kids = PlayerState::default();
    kids.set_liked(&path(1), true);
    kids.set_song_mood(&[path(1)], "Happy");
    playerstate::save(&kids, Some(&kid_file)).unwrap();
    let lib = Library::open(None).unwrap();
    let play = |i: usize, at: f64| Play { path: path(i), started: at, seconds: 60.0, duration: 60.0, title: tracks[i].title.clone(), ..Default::default() };
    lib.add_plays(&[play(0, 100.0)]);
    lib.add_plays_of(&profiles::plays_key(&kid), &[play(1, 200.0), play(1, 300.0)]);

    let hub = Hub::new("PC", vec![]);
    hub.set_songs(remote::Songs::new(&tracks));
    let analysed: Arc<HashMap<String, Mood>> = Arc::new([(path(0), Mood { mood: "Sad".into(), bpm: 80, ..Default::default() }), (path(1), Mood { mood: "Sad".into(), bpm: 81, ..Default::default() })].into());
    hub.set_offer(Some(Offer {
        generation: 5,
        media_port: 52100,
        data: Data::of(&parent),
        history: None,
        moods: Some([analysed.clone(), analysed]),
        profiles: list.profiles.clone(),
        profile: profiles::FIRST.into(),
        instrumental: None,
        songs_generation: 1,
    }));
    let ssdp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("profiles-test"), covers: Some(tmp.join("covers")) };
    let server = remote::Server::start(cfg, hub.clone()).unwrap();
    let base = format!("http://127.0.0.1:{}", server.port);
    let (token, ..) = remote::pair(&base, &hub.new_code(), "Phone", "uuid:phone").unwrap();

    // without a choice: the lists of the profile in use there, and who there is
    let snap = remote::library(&base, &token, None, "").unwrap().unwrap();
    assert_eq!((snap.generation, snap.profile.as_str(), &snap.liked, snap.plays.len()), (5, profiles::FIRST, &vec![code(0)], 1));
    let names: Vec<(&str, &str)> = snap.profiles.iter().map(|p| (p.name.as_str(), p.picture.as_str())).collect();
    assert_eq!(names, [("Parent", ""), ("Kid", profiles::PREMADE[0].0)]);
    assert_eq!(snap.moods.as_ref().unwrap().shown[&code(1)].mood, "Sad");
    // one that is not there: the same
    assert_eq!(remote::library(&base, &token, Some(5), "gone").unwrap(), None);

    // the other profile's lists, moods and plays
    let snap = remote::library(&base, &token, None, &kid).unwrap().unwrap();
    assert_eq!((snap.profile.as_str(), &snap.liked, snap.plays.len()), (kid.as_str(), &vec![code(1)], 2));
    let m = snap.moods.as_ref().unwrap();
    assert_eq!((m.shown[&code(1)].moods().collect::<Vec<_>>(), m.shown[&code(1)].by, m.choices[&code(1)].len()), (vec!["Sad", "Happy"], moods::BY_YOU, 1));
    assert_ne!(snap.generation, 5);
    assert_eq!(remote::library(&base, &token, Some(snap.generation), &kid).unwrap(), None, "nothing is new");

    // asked again with what is known: the other profile's lists are whole, the songs not sent again
    let mut known = None;
    assert_eq!(remote::library_again(&base, &token, None, &kid, &mut known).unwrap().as_ref(), Some(&snap));
    assert_eq!(remote::library_again(&base, &token, Some(snap.generation), &kid, &mut known).unwrap(), None);
    let of_parent = remote::library(&base, &token, None, "").unwrap();
    assert_eq!(remote::library_again(&base, &token, None, "", &mut known).unwrap(), of_parent);
    assert_eq!(remote::library_again(&base, &token, None, &kid, &mut known).unwrap().as_ref(), Some(&snap));

    // its changes say whose they are, and are saved as that one's (as the app does)
    let changes = [Change::Like { code: code(0), on: true }, Change::Plays(vec![Play { path: code(0), ..play(0, 400.0) }])];
    remote::send_changes(&base, &token, &changes, &snap.profile).unwrap();
    let mut got = hub.take_changes();
    assert_eq!(got, [(kid.clone(), changes.to_vec())]);
    let (whose, changes) = got.remove(0);
    let songs = hub.songs();
    let mut plays = vec![];
    profiles::change_state(&whose, |st| {
        let applied = connlib::apply(&changes, st, &|c: &str| songs.path_of(c).map(str::to_string));
        plays = applied.plays;
        applied.changed
    })
    .unwrap();
    lib.add_plays_of(&profiles::plays_key(&whose), &plays);
    let new = remote::library(&base, &token, Some(snap.generation), &kid).unwrap().expect("it changed");
    let mut liked = new.liked.clone();
    liked.sort();
    let mut both = vec![code(0), code(1)];
    both.sort();
    assert_eq!((liked, new.plays.len()), (both, 3));
    // the profile in use is left as it was
    assert_eq!(remote::library(&base, &token, Some(5), "").unwrap(), None);
    assert_eq!(playerstate::load(None).liked, [path(0)]);
    assert_eq!(lib.plays_of("", 0.0, None).len(), 1);

    // a file that cannot be read now is not replaced by an empty one, and no path is made of an id
    std::fs::write(&kid_file, "{ half").unwrap();
    let broken = std::fs::read(&kid_file).unwrap();
    let refused = profiles::change_state(&kid, |st| {
        st.set_liked(&path(0), true);
        true
    });
    assert!(refused.is_err());
    assert_eq!(std::fs::read(&kid_file).unwrap(), broken);
    assert_eq!(remote::library(&base, &token, Some(new.generation), &kid).unwrap(), None, "nor are the phone's lists");
    assert!(profiles::change_state("../x", |_| true).is_err() && profiles::change_state("", |_| true).is_err());

    // what is no profile of another computer is left out
    let odd = realhires::json::parse(r##"[{"id": "../up", "name": "x"}, {"id": "ab12", "name": " A  B ", "colour": "red", "picture": "own"}, 7]"##).unwrap();
    let odd = profiles::shared_from(Some(&odd));
    assert_eq!(odd.len(), 1);
    assert!(odd.iter().all(|p| p.id == "ab12" && p.name == "A B" && p.colour.starts_with('#') && p.picture.is_empty()));
    assert!(upnp::is_local_url(&format!("{base}/description.xml")));
    server.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}
