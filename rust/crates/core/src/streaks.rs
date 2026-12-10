//! Listening streaks (2.21, issue #13 item 19): the days in a row on which a song, an album
//! or an artist was played, and the user's own listening streaks.
//!
//! A day counts when it has at least one counted play (`stats::counted()`: 30 s, or half of
//! a shorter song) on the computer's local calendar.  A streak is a run of such days that
//! goes on to today, or to yesterday (today may still come); it shows from `MIN_DAYS` days
//! on.  An album's or an artist's streak counts the days on which any of its songs was
//! played.  Your Stats' calendar marks the days of every listening streak of `MIN_DAYS` or
//! more days, past ones too, counting the days with music as its "Longest streak" card does
//! (any play in the history).

use std::collections::{BTreeSet, HashMap};

use crate::stats::{self, LocalParts, Play};

/// The days in a row from which a streak shows.
pub const MIN_DAYS: i64 = 3;
/// The mark of a streak.
pub const FLAME: &str = "🔥";

/// The day's number (days since 1 January of year 1).
pub fn day_number(year: i32, month: u32, day: u32) -> i64 {
    chrono::NaiveDate::from_ymd_opt(year, month, day).map(|d| chrono::Datelike::num_days_from_ce(&d) as i64).unwrap_or(0)
}

/// The local day of a Unix time.
pub fn day_of(ts: f64, local: &dyn Fn(f64) -> LocalParts) -> i64 {
    let p = local(ts);
    day_number(p.year, p.month, p.day)
}

/// Each song's days with a counted play.
pub fn song_days(plays: &[Play], local: &dyn Fn(f64) -> LocalParts) -> HashMap<String, BTreeSet<i64>> {
    let mut out: HashMap<String, BTreeSet<i64>> = HashMap::new();
    for p in plays.iter().filter(|p| stats::counted(p)) {
        out.entry(p.path.clone()).or_default().insert(day_of(p.started, local));
    }
    out
}

/// The days with music: any play in the history, as Your Stats' "Longest streak" counts them.
pub fn music_days(plays: &[Play], local: &dyn Fn(f64) -> LocalParts) -> BTreeSet<i64> {
    plays.iter().map(|p| day_of(p.started, local)).collect()
}

/// The run of days that goes on to `today` (or to yesterday, when today has none yet).
pub fn current_run(days: &BTreeSet<i64>, today: i64) -> i64 {
    let mut d = if days.contains(&today) { today } else { today - 1 };
    let mut n = 0;
    while days.contains(&d) {
        n += 1;
        d -= 1;
    }
    n
}

/// The streak of these songs together (an album's, an artist's): its days, or 0 below
/// `MIN_DAYS`.
pub fn streak_of<'a>(paths: impl IntoIterator<Item = &'a str>, songs: &HashMap<String, BTreeSet<i64>>, today: i64) -> i64 {
    let mut days = BTreeSet::new();
    for p in paths {
        if let Some(d) = songs.get(p) {
            days.extend(d.iter().copied());
        }
    }
    let n = current_run(&days, today);
    if n >= MIN_DAYS { n } else { 0 }
}

/// Every day that belongs to a run of `MIN_DAYS` or more listening days.
pub fn streak_days(days: &BTreeSet<i64>) -> BTreeSet<i64> {
    let mut out = BTreeSet::new();
    let mut run: Vec<i64> = vec![];
    let mut flush = |run: &mut Vec<i64>| {
        if run.len() as i64 >= MIN_DAYS {
            out.extend(run.iter().copied());
        }
        run.clear();
    };
    for &d in days {
        if run.last().is_some_and(|l| *l + 1 != d) {
            flush(&mut run);
        }
        run.push(d);
    }
    flush(&mut run);
    out
}

/// The first and last day of the longest run of days (the earliest of equal runs).
pub fn longest_run(days: &BTreeSet<i64>) -> Option<(i64, i64)> {
    let mut best: Option<(i64, i64)> = None;
    let mut start = None::<i64>;
    let mut last = None::<i64>;
    for &d in days {
        let s = if last == Some(d - 1) { start.unwrap_or(d) } else { d };
        start = Some(s);
        last = Some(d);
        if best.is_none_or(|(a, b)| d - s > b - a) {
            best = Some((s, d));
        }
    }
    best
}

/// The longest run of listening days, and the current one (0 when below `MIN_DAYS`).
pub fn longest_and_current(days: &BTreeSet<i64>, today: i64) -> (i64, i64) {
    let mut longest = 0;
    let mut n = 0;
    let mut last = None;
    for &d in days {
        n = if last == Some(d - 1) { n + 1 } else { 1 };
        longest = longest.max(n);
        last = Some(d);
    }
    let cur = current_run(days, today);
    (longest, if cur >= MIN_DAYS { cur } else { 0 })
}
