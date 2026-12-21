//! 2.22 (issue #13 item 20): the yearly recap (`realhires::recap`): the period from
//! 1 January to 2 December, out from 2 December on; its numbers, top lists, longest streak,
//! biggest day and top month; every year with plays made once (only the newest left for its
//! pop-up); kept in its file with its look and sections, never made again.

use realhires::recap::{self, Recap};
use realhires::stats::{self, LocalParts, Play};

fn local(ts: f64) -> LocalParts {
    stats::local_parts(ts)
}

/// A play of `secs` seconds at noon of the local day.
fn play(path: &str, title: &str, artist: &str, album: &str, genre: &str, (y, m, d): (i32, u32, u32), secs: f64) -> Play {
    Play {
        path: path.into(),
        started: stats::local_midnight(y, m, d) + 43200.0,
        seconds: secs,
        duration: 240.0,
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        album_artist: artist.into(),
        genre: genre.into(),
        ..Default::default()
    }
}

fn history() -> Vec<Play> {
    let mut v = vec![];
    // 2024: Apple Pie on 3, 4, 5 March (a 3-day streak), Blue Moon on 10 and 11 May
    for d in [3, 4, 5] {
        v.push(play("/m/a.flac", "Apple Pie", "Ann", "Autumn", "Folk", (2024, 3, d), 240.0));
    }
    for d in [10, 11] {
        v.push(play("/m/b.flac", "Blue Moon", "Ben", "Breeze", "Jazz", (2024, 5, d), 240.0));
    }
    // 2025: Blue Moon twice on 1 June (the biggest day), Cold Rain on 2 June, a skip on 3 June
    // (no play, but a day with music), and plays after 2 December that wait for next year
    v.push(play("/m/b.flac", "Blue Moon", "Ben", "Breeze", "Jazz", (2025, 6, 1), 240.0));
    v.push(play("/m/b.flac", "Blue Moon", "Ben", "Breeze", "Jazz", (2025, 6, 1), 240.0));
    v.push(play("/m/c.flac", "Cold Rain", "Ben", "Breeze", "Jazz", (2025, 6, 2), 120.0));
    v.push(play("/m/a.flac", "Apple Pie", "Ann", "Autumn", "Folk", (2025, 6, 3), 5.0));
    v.push(play("/m/a.flac", "Apple Pie", "Ann", "Autumn", "Folk", (2025, 12, 2), 240.0));
    v.push(play("/m/a.flac", "Apple Pie", "Ann", "Autumn", "Folk", (2025, 12, 20), 240.0));
    // 2026: only after 2 December (nothing for its recap)
    v.push(play("/m/a.flac", "Apple Pie", "Ann", "Autumn", "Folk", (2026, 12, 5), 240.0));
    v.sort_by(|a, b| a.started.total_cmp(&b.started));
    v
}

#[test]
fn period_release_and_numbers() {
    let (from, to) = recap::period(2025);
    assert_eq!((from, to), (stats::local_midnight(2025, 1, 1), stats::local_midnight(2025, 12, 2)));
    assert!(!recap::released(2025, to - 1.0) && recap::released(2025, to));
    let now = stats::local_midnight(2026, 12, 10);
    let plays = history();

    let r = recap::make(2025, &plays, &local, now).expect("2025 had plays");
    assert_eq!(r.year, 2025);
    assert_eq!(r.plays, 3, "the skip and the December plays are not counted");
    assert_eq!(r.minutes, 10, "4 + 4 + 2 minutes and the 5 s skip");
    assert_eq!((r.songs, r.artists, r.days), (3, 2, 3));
    assert_eq!((r.streak, r.streak_from.as_str(), r.streak_to.as_str()), (3, "2025-06-01", "2025-06-03"));
    assert_eq!((r.busiest_day.as_str(), r.busiest_minutes), ("2025-06-01", 8));
    assert_eq!((r.top_month, r.top_month_minutes), (6, 10));
    let names = |v: &[recap::Ranked]| v.iter().map(|x| (x.name.clone(), x.plays)).collect::<Vec<_>>();
    assert_eq!(names(&r.top_songs), [("Blue Moon".into(), 2), ("Cold Rain".into(), 1)], "a skip alone is no play");
    assert_eq!((r.top_songs[0].artist.as_str(), r.top_songs[0].minutes), ("Ben", 8));
    assert_eq!(names(&r.top_artists), [("Ben".into(), 3)]);
    assert_eq!(names(&r.top_albums), [("Breeze".into(), 3)]);
    assert_eq!(names(&r.top_genres), [("Jazz".into(), 3)]);
    assert_eq!(r.look, recap::Look::default());
    assert!(recap::SECTIONS.iter().all(|s| r.shows(s)));
    assert!(recap::make(2026, &plays, &local, now).is_none(), "2026's plays are all after 2 December");
    assert!(recap::make(2023, &plays, &local, now).is_none());

    // at most five in each top list
    let many: Vec<Play> = (0..8).map(|i| play(&format!("/m/{i}.flac"), &format!("Song {i}"), "Ann", "Autumn", "Folk", (2024, 1, 10), 240.0)).collect();
    assert_eq!(recap::make(2024, &many, &local, now).unwrap().top_songs.len(), recap::TOP_N);
}

#[test]
fn due_once_newest_unseen_and_kept() {
    let plays = history();
    // on 1 December 2025 only 2024's is out
    let due = recap::due(&[], &plays, &local, stats::local_midnight(2025, 12, 1) + 3600.0);
    assert_eq!(due.iter().map(|r| (r.year, r.seen)).collect::<Vec<_>>(), [(2024, false)]);
    // on 2 December 2025 2025's comes out; 2024's, made already, not again
    let mut have = due;
    have[0].seen = true;
    let due = recap::due(&have, &plays, &local, stats::local_midnight(2025, 12, 2) + 60.0);
    assert_eq!(due.iter().map(|r| (r.year, r.seen)).collect::<Vec<_>>(), [(2025, false)]);
    have.extend(due);
    assert_eq!(recap::unseen(&have), Some(2025));
    // a first start in 2026: both at once, only the newest pops up
    let first = recap::due(&[], &plays, &local, stats::local_midnight(2026, 12, 10));
    assert_eq!(first.iter().map(|r| (r.year, r.seen)).collect::<Vec<_>>(), [(2024, true), (2025, false)], "2026 has no plays in its period");
    assert_eq!(recap::unseen(&first), Some(2025));

    // the file keeps every number, the look and the sections; the history going away changes nothing
    let dir = std::env::temp_dir().join(format!("rhr-recap222-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("recaps.json");
    let mut kept: Vec<Recap> = first.clone();
    kept[1].look = recap::Look { background: "#000000".into(), text: "#fafafa".into(), accent: "#12ab34".into() };
    kept[1].set_shown("genres", false);
    kept[1].set_shown("nonsense", false);
    assert!(!kept[1].shows("genres") && kept[1].shows("songs") && kept[1].hidden == ["genres"]);
    recap::save(&kept, Some(&path)).unwrap();
    let back = recap::load(Some(&path));
    assert_eq!(back, kept);
    assert!(recap::due(&back, &[], &local, stats::local_midnight(2026, 12, 10)).is_empty());
    kept[1].set_shown("genres", true);
    assert!(kept[1].hidden.is_empty());
    // a damaged file: the recaps of the last good read (2.38.1), none without its backup; bad
    // colours and years are left out
    std::fs::write(&path, "{not json").unwrap();
    assert_eq!(recap::load(Some(&path)), back);
    std::fs::write(&path, "{not json").unwrap();
    std::fs::remove_file(dir.join("recaps.json.bak")).unwrap();
    assert!(recap::load(Some(&path)).is_empty());
    std::fs::write(&path, r##"{"recaps": [{"year": 2025, "minutes": 7, "look": {"background": "red"}, "hidden": ["songs", "x"]}, {"year": 12}, {"year": 2025}]}"##).unwrap();
    let back = recap::load(Some(&path));
    assert_eq!(back.len(), 1);
    assert_eq!((back[0].minutes, back[0].look.background.as_str(), back[0].hidden.clone()), (7, recap::DEFAULT_LOOK.0, vec!["songs".to_string()]));
    assert!(back[0].seen, "an old file's recap does not pop up again");
    let _ = std::fs::remove_dir_all(&dir);
}
