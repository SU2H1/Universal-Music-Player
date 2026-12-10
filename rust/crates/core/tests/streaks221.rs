//! 2.21 (issue #13 item 19): listening streaks (`realhires::streaks`): the days of each song
//! from its counted plays on the local calendar, the run up to today or yesterday, from 3
//! days on, an album's or artist's days together, and every day of a listening streak (the
//! days with any play, as Your Stats' "Longest streak").

use std::collections::{BTreeSet, HashMap};

use realhires::stats::{LocalParts, Play};
use realhires::streaks;

/// A calendar where a day is 86,400 s from 1 January 2026 (UTC-like, no time zone).
fn local(ts: f64) -> LocalParts {
    let d = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap() + chrono::Days::new((ts / 86400.0).floor() as u64);
    use chrono::Datelike;
    LocalParts { year: d.year(), month: d.month(), day: d.day(), hour: 12, minute: 0, wday: d.weekday().num_days_from_monday() }
}

fn play(path: &str, day: u64, seconds: f64) -> Play {
    Play { path: path.into(), started: day as f64 * 86400.0 + 43200.0, seconds, duration: 200.0, ..Default::default() }
}

fn day(n: u64) -> i64 {
    streaks::day_number(2026, 1, 1) + n as i64
}

#[test]
fn days_runs_and_streaks() {
    assert_eq!(streaks::MIN_DAYS, 3);
    assert_eq!(streaks::FLAME, "🔥");
    // day numbers follow the calendar across months and years
    assert_eq!(streaks::day_number(2026, 3, 1) - streaks::day_number(2026, 2, 28), 1);
    assert_eq!(streaks::day_number(2027, 1, 1) - streaks::day_number(2026, 12, 31), 1);
    assert_eq!(streaks::day_number(2026, 2, 30), 0, "no such day");
    assert_eq!(streaks::day_of(86400.0 * 31.0 + 10.0, &local), streaks::day_number(2026, 2, 1));

    // a song's days: counted plays only (30 s, or half of a shorter song), once a day
    let plays = vec![
        play("a", 10, 200.0),
        play("a", 10, 60.0),
        play("a", 11, 31.0),
        play("a", 12, 12.0), // too short: not a day of it
        play("b", 12, 200.0),
        Play { path: "c".into(), started: 13.0 * 86400.0 + 600.0, seconds: 10.0, duration: 16.0, ..Default::default() },
    ];
    let songs = streaks::song_days(&plays, &local);
    assert_eq!(songs["a"], BTreeSet::from([day(10), day(11)]));
    assert_eq!(songs["b"], BTreeSet::from([day(12)]));
    assert_eq!(songs["c"], BTreeSet::from([day(13)]), "half of a 16 s song counts");
    // the days with music (the calendar's): any play, as Your Stats' "Longest streak" counts them
    let short = [play("a", 14, 2.0)];
    assert_eq!(streaks::music_days(&[&plays[..], &short[..]].concat(), &local), BTreeSet::from([day(10), day(11), day(12), day(13), day(14)]));

    // the run up to today, or up to yesterday while today has no play yet
    let days: BTreeSet<i64> = [1, 2, 3, 5, 6, 7, 8].map(day).into();
    assert_eq!(streaks::current_run(&days, day(8)), 4);
    assert_eq!(streaks::current_run(&days, day(9)), 4, "today may still come");
    assert_eq!(streaks::current_run(&days, day(10)), 0, "a day missed");
    assert_eq!(streaks::current_run(&days, day(4)), 3);
    assert_eq!(streaks::longest_and_current(&days, day(9)), (4, 4));
    assert_eq!(streaks::longest_and_current(&days, day(11)), (4, 0));

    // songs together (an album, an artist): their days joined; 0 below 3 days
    let songs: HashMap<String, BTreeSet<i64>> = HashMap::from([
        ("x".to_string(), BTreeSet::from([day(1), day(3)])),
        ("y".to_string(), BTreeSet::from([day(2)])),
        ("z".to_string(), BTreeSet::from([day(2), day(3)])),
    ]);
    assert_eq!(streaks::streak_of(["x"], &songs, day(3)), 0);
    assert_eq!(streaks::streak_of(["z"], &songs, day(3)), 0, "2 days are no streak");
    assert_eq!(streaks::streak_of(["x", "y"], &songs, day(3)), 3);
    assert_eq!(streaks::streak_of(["x", "y", "nothing"], &songs, day(4)), 3, "up to yesterday");
    assert_eq!(streaks::streak_of(["x", "y"], &songs, day(5)), 0);
    assert_eq!(streaks::streak_of(Vec::<&str>::new(), &songs, day(3)), 0);

    // the calendar's marks: every day of a run of 3 or more, past ones too
    assert_eq!(streaks::streak_days(&days), [1, 2, 3, 5, 6, 7, 8].map(day).into());
    let lone: BTreeSet<i64> = [1, 2, 4, 6, 7, 8, 9, 20].map(day).into();
    assert_eq!(streaks::streak_days(&lone), [6, 7, 8, 9].map(day).into());
    assert!(streaks::streak_days(&BTreeSet::new()).is_empty());
}
