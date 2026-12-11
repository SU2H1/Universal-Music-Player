//! 2.28: a picture per profile (the first letter, a premade one, or the user's own, kept
//! beside profiles.json) and each profile's stats (`Library::plays_of()`,
//! `profiles::state_of()`).

use std::sync::Mutex;

use realhires::musiclib::{Library, Track};
use realhires::playerstate::{self, PlayerState};
use realhires::profiles::{self, Profiles, FIRST, OWN_PICTURE, PICTURE_PX};
use realhires::settings::Settings;

/// The tests set process-wide paths and the profile in use.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn fresh(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rhr-profiles228-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A wide picture made by FFmpeg (the profile's picture is made square from it).
fn picture(dir: &std::path::Path) -> Vec<u8> {
    let out = dir.join("wide.png");
    let ok = realhires::probe::command(&realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=120x60", "-frames:v", "1"])
        .arg(&out)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(ok, "FFmpeg made the test picture");
    std::fs::read(out).unwrap()
}

fn png_size(png: &[u8]) -> (u32, u32) {
    let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    (be(16), be(20))
}

#[test]
fn premade_and_own_pictures_are_kept_and_cleaned_up() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = fresh("pictures");
    let file = dir.join("profiles.json");
    std::env::set_var(profiles::ENV, &file);
    std::env::set_var(playerstate::PLAYER_ENV, dir.join("player.json"));

    let mut list = Profiles::default();
    list.set_enabled(true, "Kaito", 1.0);
    let mika = list.add("Mika", &Settings::default(), 2.0).unwrap();
    assert!(list.profiles.iter().all(|p| p.picture.is_empty()), "the first letter, as before 2.28");

    // a premade picture is kept in profiles.json
    assert!(list.set_picture(FIRST, "star"));
    assert!(!list.set_picture("nobody", "star"));
    list.save(Some(&file)).unwrap();
    let back = Profiles::load(Some(&file));
    assert_eq!(back.get(FIRST).unwrap().picture, "star");
    assert_eq!(back.get(&mika).unwrap().picture, "");
    // a picture the app does not know is the first letter
    let text = std::fs::read_to_string(&file).unwrap().replace("\"star\"", "\"../../etc\"");
    std::fs::write(&file, text).unwrap();
    assert_eq!(Profiles::load(Some(&file)).get(FIRST).unwrap().picture, "");
    // every premade picture can be chosen
    for (key, _) in profiles::PREMADE {
        assert!(list.set_picture(&mika, key));
        assert_eq!(list.get(&mika).unwrap().picture, key);
    }

    // the user's own picture: square, beside profiles.json, the chosen file only read
    let data = picture(&dir);
    assert_eq!(profiles::save_picture(&mika, b"not a picture"), Err(profiles::UNREADABLE_PICTURE.to_string()));
    let saved = profiles::save_picture(&mika, &data).unwrap();
    assert_eq!(saved, dir.join(profiles::PICTURES_FOLDER).join(format!("{mika}.png")));
    assert_eq!(saved, profiles::picture_file(&mika));
    assert_eq!(png_size(&std::fs::read(&saved).unwrap()), (PICTURE_PX, PICTURE_PX));
    assert!(dir.join("wide.png").is_file());
    assert!(list.set_picture(&mika, OWN_PICTURE));
    list.save(Some(&file)).unwrap();
    assert_eq!(Profiles::load(Some(&file)).get(&mika).unwrap().picture, OWN_PICTURE);
    // another picture deletes the own one
    assert!(list.set_picture(&mika, "moon"));
    assert!(!saved.exists());
    // so does deleting the profile
    profiles::save_picture(&mika, &data).unwrap();
    list.set_picture(&mika, OWN_PICTURE);
    assert!(list.remove(&mika));
    profiles::delete_files(&mika, None).unwrap();
    assert!(!profiles::picture_file(&mika).exists());
    // ids that are not folder names never reach the disk
    assert!(profiles::save_picture("../x", &data).is_err());

    std::env::remove_var(profiles::ENV);
    std::env::remove_var(playerstate::PLAYER_ENV);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn any_profiles_plays_and_state_can_be_read() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = fresh("stats");
    std::env::set_var(playerstate::PLAYER_ENV, dir.join("player.json"));
    profiles::set_active(FIRST);
    let mut list = Profiles::default();
    list.set_enabled(true, "Kaito", 1.0);
    let mika = list.add("Mika", &Settings::default(), 2.0).unwrap();

    let mut first = PlayerState::default();
    first.set_liked("/m/a.flac", true);
    profiles::save_state(&first).unwrap();
    profiles::set_active(&mika);
    let mut theirs = PlayerState::default();
    theirs.set_liked("/m/b.flac", true);
    theirs.set_liked("/m/c.flac", true);
    theirs.create_playlist("Mix", &["/m/b.flac".to_string()], 3.0);
    profiles::save_state(&theirs).unwrap();

    let lib = Library::open(Some(&dir.join("library.sqlite"))).unwrap();
    let t = |p: &str| Track { path: p.into(), title: "Song".into(), artist: "Ann".into(), duration: 200.0, ..Default::default() };
    assert!(lib.add_play(&t("/m/b.flac"), 2000.0, 60.0));
    assert!(lib.add_play(&t("/m/c.flac"), 2500.0, 60.0));
    profiles::set_active(FIRST);
    assert!(lib.add_play(&t("/m/a.flac"), 1000.0, 120.0));

    // the first profile is in use; Mika's plays and state are still there to read
    assert_eq!(profiles::plays_key(FIRST), "");
    assert_eq!(profiles::plays_key(&mika), mika);
    assert_eq!(lib.plays(0.0, None).len(), 1);
    assert_eq!(lib.plays_of("", 0.0, None).len(), 1);
    let mikas = lib.plays_of(&profiles::plays_key(&mika), 0.0, None);
    assert_eq!(mikas.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), ["/m/b.flac", "/m/c.flac"]);
    assert_eq!(lib.plays_of(&mika, 2200.0, None).len(), 1);
    assert_eq!(profiles::state_of(FIRST).liked, ["/m/a.flac"]);
    let st = profiles::state_of(&mika);
    assert_eq!((st.liked.len(), st.playlists.len()), (2, 1));
    assert!(profiles::state_of("nobody").liked.is_empty());

    std::env::remove_var(playerstate::PLAYER_ENV);
    let _ = std::fs::remove_dir_all(&dir);
}
