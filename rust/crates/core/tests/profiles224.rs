//! 2.24 (issue #13 item 8): profiles over one library (`realhires::profiles`): off until
//! turned on, the data there was becomes the first profile, names, personal settings, each
//! profile's own player.json with the computer's shared parts, its own plays in the one
//! library.sqlite, its own folder, and deleting a profile.

use std::sync::Mutex;

use realhires::musiclib::{Library, Track};
use realhires::playerstate::{self, PlayerState};
use realhires::profiles::{self, NameProblem, Profiles, FIRST};
use realhires::settings::Settings;

/// The tests set the process-wide profile in use and the place of player.json.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A new, empty folder for one test.
fn fresh(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rhr-profiles224-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn track(path: &str) -> Track {
    Track { path: path.into(), title: "Song".into(), artist: "Ann".into(), duration: 200.0, ..Default::default() }
}

#[test]
fn turned_on_names_settings_and_off_again() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = fresh("list");
    let file = dir.join("profiles.json");
    let mut list = Profiles::load(Some(&file));
    assert!(!list.enabled && list.profiles.is_empty(), "off until turned on");
    assert_eq!(list.in_use(), FIRST);

    list.set_enabled(true, "  Kaito  ", 100.0);
    assert!(list.enabled);
    assert_eq!(list.profiles.len(), 1, "the data there was becomes the first profile");
    assert_eq!((list.profiles[0].id.as_str(), list.profiles[0].name.as_str()), (FIRST, "Kaito"));

    let mut cfg = Settings::default();
    cfg.theme = "Dark".into();
    cfg.text_size = 120;
    cfg.discord_status = true;
    cfg.library_folders = vec!["/music".into()];
    let mika = list.add("Mika", &cfg, 200.0).unwrap();
    assert_ne!(mika, FIRST);
    assert!(mika.chars().all(|c| c.is_ascii_alphanumeric()) && mika.len() == 12);
    assert_ne!(list.get(&mika).unwrap().colour, list.profiles[0].colour, "a colour of its own");
    assert_eq!(list.add("mika", &cfg, 1.0), Err(NameProblem::Taken("mika".into())), "names in any case");
    assert_eq!(list.add(" ", &cfg, 1.0), Err(NameProblem::Empty));
    assert_eq!(list.rename(&mika, "Mika"), Ok("Mika".into()), "its own name is fine");
    assert_eq!(list.rename(&mika, "KAITO"), Err(NameProblem::Taken("KAITO".into())));
    assert_eq!(list.rename(&mika, "Mika S."), Ok("Mika S.".into()));
    assert_eq!(list.get(&mika).unwrap().initial(), "M");

    // a new profile starts with the look of the one in use; then each keeps its own
    let theirs = list.settings_for(&mika, &Settings::default());
    assert_eq!((theirs.theme.as_str(), theirs.text_size), ("Dark", 120));
    assert!(!theirs.discord_status, "nobody's songs are shown on Discord until they turn it on");
    assert!(theirs.library_folders.is_empty(), "only the personal settings come from the profile");
    cfg.theme = "Light".into();
    list.keep_settings(FIRST, &cfg);
    let back = list.settings_for(FIRST, &Settings { theme: "Dark".into(), library_folders: vec!["/x".into()], ..Default::default() });
    assert_eq!((back.theme.as_str(), back.library_folders.clone()), ("Light", vec!["/x".to_string()]));

    list.last = mika.clone();
    assert_eq!(list.in_use(), mika);
    list.save(Some(&file)).unwrap();
    let again = Profiles::load(Some(&file));
    assert_eq!(again, list, "kept in profiles.json");

    list.set_enabled(false, "", 300.0);
    assert_eq!(list.in_use(), FIRST, "off: the first profile");
    assert_eq!(list.profiles.len(), 2, "the others are kept");
    list.set_enabled(true, "Someone", 400.0);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(list.profiles[0].name, "Kaito", "turned on again: the same profiles");

    assert!(!list.remove(FIRST), "the first profile stays");
    list.last = mika.clone();
    assert!(list.remove(&mika));
    assert_eq!((list.profiles.len(), list.in_use()), (1, FIRST));

    for i in 0..profiles::MAX_PROFILES {
        let _ = list.add(&format!("P{i}"), &cfg, 1.0);
    }
    assert_eq!(list.profiles.len(), profiles::MAX_PROFILES);
    assert_eq!(list.add("One more", &cfg, 1.0), Err(NameProblem::TooMany));
}

#[test]
fn each_profile_has_its_own_state_plays_and_folder() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = fresh("files");
    std::env::set_var(playerstate::PLAYER_ENV, dir.join("player.json"));
    std::env::remove_var(realhires::recap::RECAPS_ENV);
    profiles::set_active(FIRST);

    // the first profile's player.json is the one there always was
    let mut first = PlayerState::default();
    first.set_liked("/m/a.flac", true);
    first.network_places = vec!["http://192.168.1.5:52100/description.xml".into()];
    profiles::save_state(&first).unwrap();
    assert_eq!(profiles::player_path(), dir.join("player.json"));
    assert!(profiles::other_dir().is_none());

    let mut list = Profiles::default();
    list.set_enabled(true, "Kaito", 1.0);
    let mika = list.add("Mika", &Settings::default(), 2.0).unwrap();
    profiles::set_active(&mika);
    let own = dir.join("profiles").join(&mika);
    assert_eq!(profiles::other_dir(), Some(own.clone()));
    assert_eq!(profiles::player_path(), own.join("player.json"));
    assert_eq!(realhires::recap::default_path(), own.join("recaps.json"));
    assert_eq!(realhires::scrobble::path(), own.join("scrobbling.json"));
    assert_eq!(realhires::plcover::cover_dir(), own.join("playlist-covers"));
    assert_eq!(realhires::genremap::path(), dir.join("genremap.json"), "the genre map is shared");

    let mut st = profiles::load_state();
    assert!(st.liked.is_empty(), "a new profile starts with nothing of its own");
    assert_eq!(st.network_places, first.network_places, "the computer's places are shared");
    st.set_liked("/m/b.flac", true);
    st.create_playlist("Mika's Mix", &["/m/b.flac".to_string()], 3.0);
    st.network_places.push("http://192.168.1.9:52100/description.xml".into());
    profiles::save_state(&st).unwrap();
    assert!(own.join("player.json").is_file());

    profiles::set_active(FIRST);
    let back = profiles::load_state();
    assert_eq!(back.liked, ["/m/a.flac"], "the first profile's likes are untouched");
    assert!(back.playlists.is_empty());
    assert_eq!(back.network_places.len(), 2, "a place added in another profile is the computer's");
    profiles::set_active(&mika);
    let theirs = profiles::load_state();
    assert_eq!((theirs.liked.clone(), theirs.playlists.len()), (vec!["/m/b.flac".to_string()], 1));

    // the plays: one library, each profile's own history
    let lib = Library::open(Some(&dir.join("library.sqlite"))).unwrap();
    profiles::set_active(FIRST);
    assert!(lib.add_play(&track("/m/a.flac"), 1000.0, 120.0));
    profiles::set_active(&mika);
    assert!(lib.add_play(&track("/m/b.flac"), 2000.0, 60.0));
    assert!(lib.add_play(&track("/m/a.flac"), 3000.0, 60.0));
    assert_eq!(lib.plays(0.0, None).len(), 2);
    assert_eq!(lib.song_plays("/m/a.flac"), (1, Some(3000.0)));
    assert_eq!(lib.first_play(), Some(2000.0));
    assert_eq!(lib.recently_played(10), ["/m/a.flac", "/m/b.flac"]);
    profiles::set_active(FIRST);
    assert_eq!(lib.plays(0.0, None).iter().map(|p| p.started).collect::<Vec<_>>(), [1000.0]);
    assert_eq!(lib.song_plays("/m/a.flac"), (1, Some(1000.0)));
    // a song moved on disk keeps every profile's plays
    assert_eq!(lib.rename_path("/m/a.flac", "/m/a2.flac"), 2, "one play of each profile");
    assert_eq!(lib.song_plays("/m/a2.flac").0, 1);
    profiles::set_active(&mika);
    assert_eq!(lib.song_plays("/m/a2.flac").0, 1);
    // clearing a history clears only that profile's
    assert_eq!(lib.clear_history(), 2);
    profiles::set_active(FIRST);
    assert_eq!(lib.plays(0.0, None).len(), 1);
    // an older version's plays (no profile column value) are the first profile's
    lib.connection()
        .execute("INSERT INTO plays (path, started, seconds, duration) VALUES ('/m/c.flac', 5000.0, 30.0, 200.0)", [])
        .unwrap();
    assert_eq!(lib.plays(0.0, None).len(), 2);

    // deleting a profile deletes its folder and its plays, nothing else
    profiles::set_active(&mika);
    assert!(lib.add_play(&track("/m/b.flac"), 6000.0, 60.0));
    profiles::set_active(FIRST);
    assert_eq!(profiles::delete_files(&mika, Some(&lib)).unwrap(), 1);
    assert!(!own.exists());
    assert_eq!(lib.plays(0.0, None).len(), 2);
    assert!(dir.join("player.json").is_file());
    assert_eq!(profiles::delete_files(FIRST, Some(&lib)).unwrap(), 0, "never the first profile's");
    assert!(dir.join("player.json").is_file());
    std::env::remove_var(playerstate::PLAYER_ENV);
    let _ = std::fs::remove_dir_all(&dir);
}
