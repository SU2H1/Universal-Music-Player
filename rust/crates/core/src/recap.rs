//! The yearly recap (2.22, issue #13 item 20): a summary of a year's listening, made once on
//! 2 December (`RELEASE_MONTH`/`RELEASE_DAY`) from the plays of 1 January up to then, and
//! kept in `recaps.json` beside `player.json` (`default_path()`) with every past
//! year's, so its numbers and rankings never change afterwards (clearing the history leaves
//! them too).  Only its look (three colours) and which sections it shows can be changed.
//!
//! The texts are the app's (`recapwin.rs`); this module holds the numbers.

use std::path::{Path, PathBuf};

use crate::json::{self, Obj, Value};
use crate::stats::{self, LocalParts, Play};
use crate::streaks;

/// The recap comes out on this day of each year (December 2).
pub const RELEASE_MONTH: u32 = 12;
pub const RELEASE_DAY: u32 = 2;
/// The songs, artists, albums and genres of each top list.
pub const TOP_N: usize = 5;
/// Its sections, in the order the card shows them.
pub const SECTIONS: [&str; 7] = ["minutes", "streak", "songs", "artists", "albums", "genres", "highlights"];
/// The recaps' file, for the tests.
pub const RECAPS_ENV: &str = "REALHIRES_RECAPS";
/// The look of a new recap: (background, text, accent).
pub const DEFAULT_LOOK: (&str, &str, &str) = ("#2b1055", "#ffffff", "#ffb347");

/// One line of a top list (only what was played: a skip alone puts nothing on it).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ranked {
    pub name: String,
    /// songs: the artist; albums: the album artist; else empty
    pub artist: String,
    pub plays: i64,
    pub minutes: i64,
}

/// The colours of the card ("#rrggbb").
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub background: String,
    pub text: String,
    pub accent: String,
}

impl Default for Look {
    fn default() -> Self {
        let (b, t, a) = DEFAULT_LOOK;
        Look { background: b.into(), text: t.into(), accent: a.into() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recap {
    pub year: i32,
    /// when it was made (Unix time)
    pub made: f64,
    /// shown once (its pop-up)
    pub seen: bool,
    pub minutes: i64,
    pub plays: i64,
    pub songs: i64,
    pub artists: i64,
    /// days with music
    pub days: i64,
    /// the longest run of days with music, and its first and last day ("2026-03-04")
    pub streak: i64,
    pub streak_from: String,
    pub streak_to: String,
    /// the day with the most music ("2026-03-04"), and its minutes
    pub busiest_day: String,
    pub busiest_minutes: i64,
    /// the month with the most music (1..12, 0: none), and its minutes
    pub top_month: u32,
    pub top_month_minutes: i64,
    pub top_songs: Vec<Ranked>,
    pub top_artists: Vec<Ranked>,
    pub top_albums: Vec<Ranked>,
    pub top_genres: Vec<Ranked>,
    pub look: Look,
    /// the sections left out of the card
    pub hidden: Vec<String>,
}

impl Recap {
    pub fn shows(&self, section: &str) -> bool {
        !self.hidden.iter().any(|h| h == section)
    }

    /// Show or leave out a section (the numbers stay as they are).
    pub fn set_shown(&mut self, section: &str, on: bool) {
        self.hidden.retain(|h| h != section);
        if !on && SECTIONS.contains(&section) {
            self.hidden.push(section.to_string());
        }
    }
}

/// The plays a year's recap counts: from 1 January to the start of 2 December.
pub fn period(year: i32) -> (f64, f64) {
    (stats::local_midnight(year, 1, 1), stats::local_midnight(year, RELEASE_MONTH, RELEASE_DAY))
}

/// Whether the year's recap is out at `now`.
pub fn released(year: i32, now: f64) -> bool {
    now >= period(year).1
}

fn date(day: i64) -> String {
    chrono::NaiveDate::from_num_days_from_ce_opt(day as i32).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

fn ranked(rows: &[stats::Row]) -> Vec<Ranked> {
    rows.iter()
        .filter(|r| r.plays > 0)
        .take(TOP_N)
        .map(|r| Ranked { name: r.name.clone(), artist: r.artist.clone(), plays: r.plays, minutes: (r.seconds / 60.0).round() as i64 })
        .collect()
}

/// The year's recap from the history (oldest first), or None when nothing counted was played
/// in its period.
pub fn make(year: i32, plays: &[Play], local: &dyn Fn(f64) -> LocalParts, now: f64) -> Option<Recap> {
    let (from, to) = period(year);
    let mine: Vec<Play> = plays.iter().filter(|p| p.started >= from && p.started < to).cloned().collect();
    if !mine.iter().any(stats::counted) {
        return None;
    }
    let st = stats::compute(&mine, local);
    let days = streaks::music_days(&mine, local);
    let (streak_from, streak_to) = streaks::longest_run(&days).map_or((String::new(), String::new()), |(a, b)| (date(a), date(b)));
    let (busiest_day, busiest) = st.busiest_day.clone().unwrap_or_default();
    let top_month = st.by_month.iter().fold(None::<&(String, f64)>, |best, m| if best.is_none_or(|b| m.1 > b.1) { Some(m) } else { best });
    let (top_month, top_month_minutes) =
        top_month.map_or((0, 0), |(k, s)| (k.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(0), (s / 60.0).round() as i64));
    Some(Recap {
        year,
        made: now,
        seen: false,
        minutes: (st.seconds / 60.0).round() as i64,
        plays: st.plays,
        songs: st.songs as i64,
        artists: st.artists as i64,
        days: st.days as i64,
        streak: st.streak as i64,
        streak_from,
        streak_to,
        busiest_day,
        busiest_minutes: (busiest / 60.0).round() as i64,
        top_month,
        top_month_minutes,
        top_songs: ranked(&st.top_songs),
        top_artists: ranked(&st.top_artists),
        top_albums: ranked(&st.top_albums),
        top_genres: ranked(&st.top_genres),
        look: Look::default(),
        hidden: vec![],
    })
}

/// The recaps that are out at `now` but not made yet (every year with plays, past ones too),
/// newest last.  When several come at once, only the newest is left unseen, so one pop-up
/// shows.
pub fn due(have: &[Recap], plays: &[Play], local: &dyn Fn(f64) -> LocalParts, now: f64) -> Vec<Recap> {
    let years: std::collections::BTreeSet<i32> = plays.iter().filter(|p| stats::counted(p)).map(|p| local(p.started).year).collect();
    let mut out: Vec<Recap> = years
        .into_iter()
        .filter(|y| released(*y, now) && !have.iter().any(|r| r.year == *y))
        .filter_map(|y| make(y, plays, local, now))
        .collect();
    let n = out.len();
    for r in out.iter_mut().take(n.saturating_sub(1)) {
        r.seen = true;
    }
    out
}

/// The newest recap not shown yet (its pop-up).
pub fn unseen(recaps: &[Recap]) -> Option<i32> {
    recaps.iter().filter(|r| !r.seen).map(|r| r.year).max()
}

// ------------------------------------------------------------------- the file ---

/// `recaps.json` beside `player.json` (the likes, playlists and other things the player
/// keeps), or `$REALHIRES_RECAPS`.
pub fn default_path() -> PathBuf {
    if let Some(dir) = crate::profiles::other_dir() {
        return dir.join("recaps.json"); // 2.24 (item 8): each profile's own
    }
    std::env::var_os(RECAPS_ENV)
        .filter(|x| !x.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::playerstate::default_path().with_file_name("recaps.json"))
}

fn ranked_json(rows: &[Ranked]) -> Value {
    Value::Array(rows.iter().map(|r| Obj::new().put("name", r.name.clone()).put("artist", r.artist.clone()).put("plays", r.plays).put("minutes", r.minutes).build()).collect())
}

fn ranked_of(v: Option<&Value>) -> Vec<Ranked> {
    let s = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let n = |r: &Value, k: &str| r.get(k).and_then(Value::as_i64).unwrap_or(0);
    v.and_then(Value::as_array)
        .map(|a| a.iter().take(TOP_N).map(|r| Ranked { name: s(r, "name"), artist: s(r, "artist"), plays: n(r, "plays"), minutes: n(r, "minutes") }).collect())
        .unwrap_or_default()
}

fn is_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

pub fn to_json(r: &Recap) -> Value {
    Obj::new()
        .put("year", r.year as i64)
        .put("made", r.made)
        .put("seen", r.seen)
        .put("minutes", r.minutes)
        .put("plays", r.plays)
        .put("songs", r.songs)
        .put("artists", r.artists)
        .put("days", r.days)
        .put("streak", r.streak)
        .put("streak_from", r.streak_from.clone())
        .put("streak_to", r.streak_to.clone())
        .put("busiest_day", r.busiest_day.clone())
        .put("busiest_minutes", r.busiest_minutes)
        .put("top_month", r.top_month)
        .put("top_month_minutes", r.top_month_minutes)
        .put("top_songs", ranked_json(&r.top_songs))
        .put("top_artists", ranked_json(&r.top_artists))
        .put("top_albums", ranked_json(&r.top_albums))
        .put("top_genres", ranked_json(&r.top_genres))
        .put("look", Obj::new().put("background", r.look.background.clone()).put("text", r.look.text.clone()).put("accent", r.look.accent.clone()).build())
        .put("hidden", Value::Array(r.hidden.iter().map(|h| Value::Str(h.clone())).collect()))
        .build()
}

pub fn from_json(v: &Value) -> Option<Recap> {
    let year = v.get("year").and_then(Value::as_i64).filter(|y| (1970..=9999).contains(y))? as i32;
    let n = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0).max(0);
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let look = v.get("look");
    let colour = |k: &str, d: &str| look.and_then(|l| l.get(k)).and_then(Value::as_str).filter(|c| is_colour(c)).unwrap_or(d).to_string();
    let (b, t, a) = DEFAULT_LOOK;
    let hidden = v
        .get("hidden")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).filter(|h| SECTIONS.contains(h)).map(str::to_string).collect())
        .unwrap_or_default();
    Some(Recap {
        year,
        made: v.get("made").and_then(Value::as_f64).unwrap_or(0.0),
        seen: v.get("seen").and_then(Value::as_bool).unwrap_or(true),
        minutes: n("minutes"),
        plays: n("plays"),
        songs: n("songs"),
        artists: n("artists"),
        days: n("days"),
        streak: n("streak"),
        streak_from: s("streak_from"),
        streak_to: s("streak_to"),
        busiest_day: s("busiest_day"),
        busiest_minutes: n("busiest_minutes"),
        top_month: n("top_month").clamp(0, 12) as u32,
        top_month_minutes: n("top_month_minutes"),
        top_songs: ranked_of(v.get("top_songs")),
        top_artists: ranked_of(v.get("top_artists")),
        top_albums: ranked_of(v.get("top_albums")),
        top_genres: ranked_of(v.get("top_genres")),
        look: Look { background: colour("background", b), text: colour("text", t), accent: colour("accent", a) },
        hidden,
    })
}

/// The saved recaps, oldest first (one per year); none when the file is missing or damaged.
pub fn load(path: Option<&Path>) -> Vec<Recap> {
    let p = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    let Some(v) = std::fs::read_to_string(&p).ok().and_then(|t| json::parse(&t).ok()) else { return vec![] };
    let mut out: Vec<Recap> = vec![];
    for r in v.get("recaps").and_then(Value::as_array).into_iter().flatten().filter_map(from_json) {
        if !out.iter().any(|o| o.year == r.year) {
            out.push(r);
        }
    }
    out.sort_by_key(|r| r.year);
    out
}

/// Write the recaps (through a temporary file).
pub fn save(recaps: &[Recap], path: Option<&Path>) -> std::io::Result<PathBuf> {
    let p = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = p.clone().into_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let v = Obj::new().put("recaps", Value::Array(recaps.iter().map(to_json).collect())).build();
    let style = json::Style { indent: Some(2), compact: false, ensure_ascii: false, sort_keys: false };
    std::fs::write(&tmp, json::dumps(&v, style) + "\n")?;
    std::fs::rename(&tmp, &p)?;
    Ok(p)
}
