//! 2.50.3 (the user's report "Mac is rescanning the entire library for moods and such"): lyrics,
//! information, a cover or ReplayGain tags written into a song leave its audio as it is, so its
//! moods and measured loudness stay, as its Quality Check result does, and the library folder's
//! analysis for the other computers follows its new size.  The song is made with FFmpeg (skipped
//! without it).

use realhires::lyrics::{self, Lyrics};
use realhires::moods::{Mood, MoodStore};
use realhires::musiclib::{Library, Track};
use realhires::replaygain::{LoudnessStore, Measured};
use realhires::rgscan::{self, Gains};
use realhires::settings::{Settings, LYRICS_SAVE_CHOICES};
use realhires::{librarydata, probe, store, tagedit};

#[test]
fn a_song_whose_tags_change_keeps_its_moods_and_loudness() {
    let dir = std::env::temp_dir().join(format!("rhr-keepanalyses-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let music = dir.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
    std::env::set_var("REALHIRES_LIBRARY", dir.join("library.sqlite"));
    std::env::set_var("REALHIRES_LOGS", dir.join("logs"));
    let song = realhires::paths::abspath(&music.join("a.flac").to_string_lossy());
    let make = |pitch: u32| {
        probe::command(probe::tool("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("sine=frequency={pitch}:duration=2"), "-metadata", "title=Old", &song])
            .status()
            .is_ok_and(|s| s.success())
    };
    if !make(440) {
        eprintln!("ffmpeg not installed; skipped");
        return;
    }
    let cfg = Settings { lyrics_save_as: LYRICS_SAVE_CHOICES[1].to_string(), ..Default::default() };
    let (moods, loudness, lib) = (MoodStore::open(None).unwrap(), LoudnessStore::open(None).unwrap(), Library::open(None).unwrap());
    let track = || {
        let (size, mtime_ns) = store::stat(&song).unwrap();
        Track { path: song.clone(), size, mtime_ns, duration: 2.0, ..Default::default() }
    };
    let measured = Measured { lufs: -14.5, peak_db: Some(-1.0), duration: 2.0 };
    let first = track();
    moods.put(&song, first.size, first.mtime_ns, &Mood { bpm: 101, ..Default::default() }).unwrap();
    loudness.put(&song, first.size, first.mtime_ns, Some(&measured)).unwrap();

    let songs = [song.clone()];
    let picture = dir.join("cover.png").to_string_lossy().into_owned();
    assert!(probe::command(probe::tool("ffmpeg")).args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=green:s=40x30:d=1", "-frames:v", "1", &picture]).status().unwrap().success());
    let picture = std::fs::read(&picture).unwrap();
    let root = librarydata::clean_root(&music.to_string_lossy());
    let on_drive = || librarydata::collect_analysis(None, Some(lib.connection()), &root);
    type Step<'a> = (&'a str, Box<dyn Fn() + 'a>);
    let steps: [Step; 5] = [
        ("lyrics", Box::new(|| {
            let found = Lyrics { synced: "[00:00.50]la la la".into(), plain: "la la la".into(), ..Default::default() };
            let o = lyrics::save_lyrics(&song, &found, &cfg, None, false);
            assert_eq!(o.written, songs, "{}", o.message);
        })),
        ("information", Box::new(|| assert!(tagedit::save_tags(&songs, &vec![("title".to_string(), "A longer title".to_string())], Some(&cfg), |_, _, _| {})[0].ok))),
        ("a cover", Box::new(|| assert!(tagedit::set_cover(&songs, &picture, "", Some(&cfg), |_, _, _| {})[0].ok))),
        ("no cover", Box::new(|| assert!(tagedit::remove_cover(&songs, Some(&cfg), |_, _, _| {})[0].ok))),
        ("ReplayGain", Box::new(|| {
            let gains = Gains { track_gain: -3.5, track_peak: Some(0.9), album_gain: None, album_peak: None };
            assert!(rgscan::write_all(&[(song.clone(), Some(gains), Some(measured))], Some(&cfg), |_, _, _| {})[0].ok);
        })),
    ];
    for (what, write) in steps {
        let (before, shared) = (track(), on_drive());
        std::thread::sleep(std::time::Duration::from_millis(20)); // (a file system's clock is coarse)
        write();
        let now = track();
        assert_ne!((before.size, before.mtime_ns), (now.size, now.mtime_ns), "{what}: the file is another one now");
        assert!(moods.todo(&[now.clone()]).is_empty(), "{what}: its moods are not analysed again");
        assert!(loudness.todo(&[now.clone()]).is_empty(), "{what}: its loudness is not measured again");
        assert_eq!((moods.get(&song).unwrap().bpm, loudness.get(&song).unwrap().lufs), (101, -14.5), "{what}");
        // the other computers find the row by the file's size: the folder's analysis is written again
        let again = on_drive();
        assert_ne!(again.signature, shared.signature, "{what}");
        assert_eq!(again.tables.iter().map(|(_, rows)| rows.len()).collect::<Vec<_>>(), [1, 1], "{what}");
        assert!(librarydata::adds(&again, &shared, &root) || now.size == before.size, "{what}");
        assert!(!librarydata::adds(&again, &again, &root), "{what}");
    }

    // another recording under the same name is analysed
    assert!(make(880));
    assert_eq!((moods.todo(&[track()]).len(), loudness.todo(&[track()]).len()), (1, 1));
    // ... also when its tags are written before the analysis comes to it
    assert!(tagedit::save_tags(&songs, &vec![("title".to_string(), "New".to_string())], Some(&cfg), |_, _, _| {})[0].ok);
    assert_eq!((moods.todo(&[track()]).len(), loudness.todo(&[track()]).len()), (1, 1));
    let _ = std::fs::remove_dir_all(&dir);
}
