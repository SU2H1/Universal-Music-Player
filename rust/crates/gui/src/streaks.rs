//! Listening streaks (2.21, issue #13 item 19; `realhires::streaks`): a small flame 🔥 at the
//! top right of the songs of song lists (after the title), of album covers and of artist
//! tiles (the Artists and Album Artists pages, round in the Skin Head layout) that were
//! played on `streaks::MIN_DAYS` or more days in a row up to today or yesterday, with the
//! number of days on hover; Now Playing's cover shows the playing song's; Your Stats'
//! calendar marks the days of every listening streak (days with plays of anything).  Settings → Appearance → Show
//! listening streaks hides them everywhere.
//!
//! The days of each song are read from the history once per new play, library read or new
//! day (`StreakCache`), and an album's or artist's streak is worked out once and kept, so
//! nothing is counted in every frame.

use std::collections::{BTreeSet, HashMap};

use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Sense, Ui};
use realhires::{stats, streaks, tr};

use crate::look;
use crate::player::Player;

/// The flame's colour (an emoji font may draw it in one colour).
pub const FLAME_COLOR: Color32 = Color32::from_rgb(0xff, 0x7a, 0x1a);

#[derive(Default)]
pub struct StreakCache {
    /// (history_gen, library gen, today) it was made for
    key: Option<(u64, u64, i64)>,
    songs: HashMap<String, BTreeSet<i64>>,
    /// the days of every listening streak (the calendar's marks)
    pub marked: BTreeSet<i64>,
    /// each kind's streaks worked out so far, by key
    memo: HashMap<&'static str, HashMap<String, i64>>,
    /// today, asked of the clock at most once a second
    today: Option<(std::time::Instant, i64)>,
}

/// Today's day number, on the computer's calendar.
pub fn today() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    streaks::day_of(now, &stats::local_parts)
}

/// "Played on 5 days in a row".
pub fn tip(days: i64) -> String {
    tr!("Played on {n} days in a row", n = days).to_string()
}

/// The flame at the top right of a cover (on a round dark badge, as the pin is at the top
/// left); on a round cover (`round`), on its edge at the top right.
pub fn paint_cover_flame(p: &Painter, cover: Rect, round: bool) -> Rect {
    let c = if round {
        let r = cover.width() / 2.0 - 12.0;
        cover.center() + vec2(1.0, -1.0) * (r * std::f32::consts::FRAC_1_SQRT_2)
    } else {
        cover.right_top() + vec2(-16.0, 16.0)
    };
    p.circle_filled(c, 12.0, Color32::from_black_alpha(150));
    p.text(c, Align2::CENTER_CENTER, streaks::FLAME, look::text(13.0), FLAME_COLOR);
    Rect::from_center_size(c, vec2(24.0, 24.0))
}

/// The room a row's flame takes after the title.
pub const ROW_FLAME: f32 = 17.0;

/// The flame of a row, its left edge at `left`, at the top of the text centred on `y`.
pub fn paint_row_flame(p: &Painter, left: f32, y: f32) -> Rect {
    let r = Rect::from_min_size(pos2(left, y - 10.0), vec2(14.0, 14.0));
    p.text(r.center(), Align2::CENTER_CENTER, streaks::FLAME, look::text(10.5), FLAME_COLOR);
    r
}

/// The number of days on hover of a painted flame.
pub fn flame_tip(ui: &Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, days: i64) {
    let r = ui.interact(rect, ui.id().with(("streak", id)), Sense::hover());
    r.on_hover_text(tip(days));
}

impl Player {
    /// The streaks, made again when there are new plays, the library was read again or a new
    /// day began; false when they are hidden (or there is no history).
    fn streaks_ready(&mut self) -> bool {
        if !self.scanner.cfg.show_streaks || self.history.is_none() {
            return false;
        }
        let day = match self.streak_cache.today {
            Some((at, d)) if at.elapsed() < std::time::Duration::from_secs(1) => d,
            _ => {
                let d = today();
                self.streak_cache.today = Some((std::time::Instant::now(), d));
                d
            }
        };
        let key = (self.history_gen, self.lib.gen, day);
        if self.streak_cache.key != Some(key) {
            let plays = self.history.as_ref().map(|h| h.plays(0.0, None)).unwrap_or_default();
            let songs = streaks::song_days(&plays, &stats::local_parts);
            let listening = streaks::music_days(&plays, &stats::local_parts);
            let today = self.streak_cache.today;
            self.streak_cache =
                StreakCache { key: Some(key), marked: streaks::streak_days(&listening), songs, memo: HashMap::new(), today };
        }
        true
    }

    fn streak_memo(&mut self, kind: &'static str, key: &str, paths: impl FnOnce(&Player) -> Vec<String>) -> i64 {
        if !self.streaks_ready() {
            return 0;
        }
        if let Some(n) = self.streak_cache.memo.get(kind).and_then(|m| m.get(key)) {
            return *n;
        }
        let list = paths(self);
        let today = self.streak_cache.key.map_or(0, |k| k.2);
        let n = streaks::streak_of(list.iter().map(String::as_str), &self.streak_cache.songs, today);
        self.streak_cache.memo.entry(kind).or_default().insert(key.to_string(), n);
        n
    }

    /// A song's streak in days (0: none, or hidden).
    pub fn song_streak(&mut self, path: &str) -> i64 {
        self.streak_memo("song", path, |_| vec![path.to_string()])
    }

    /// An album's streak (the days on which any of its songs was played).
    pub fn album_streak(&mut self, album: usize) -> i64 {
        let Some(key) = self.lib.albums.get(album).map(|a| a.key.clone()) else { return 0 };
        self.streak_memo("album", &key, |p| p.lib.albums[album].tracks.iter().map(|t| t.path.clone()).collect())
    }

    /// An artist's (or album artist's) streak; 0 for other kinds of group.
    pub fn group_streak(&mut self, kind: &'static str, i: usize) -> i64 {
        if !matches!(kind, "artists" | "album_artists") {
            return 0;
        }
        let Some(name) = self.lib.groups(kind).get(i).map(|g| g.name.clone()) else { return 0 };
        self.streak_memo(kind, &name, |p| p.lib.groups(kind)[i].tracks.iter().map(|t| t.path.clone()).collect())
    }

    /// Whether the calendar marks this day (a day of a listening streak).
    pub fn streak_day(&mut self, year: i32, month: u32, day: u32) -> bool {
        self.streaks_ready() && self.streak_cache.marked.contains(&streaks::day_number(year, month, day))
    }
}
