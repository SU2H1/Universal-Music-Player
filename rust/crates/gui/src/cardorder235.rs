//! 2.35 (the user's ask of 2026-12-14: "next to select button, add a feature where albums,
//! artist order can be arranged like by amount of songs, year, alphabet etc"): a **Sort**
//! button beside Select in the title row of the Albums and Artists (2.61: and Composers) pages (every theme and
//! layout draws those pages with `select_head()`, the Mainstream layout's Library chips and
//! the Skin Head layout's tabs included).  Its menu chooses the order, as
//! `playerstate::CARD_ORDERS` lists them: Albums by title (the order before 2.35), artist,
//! year, number of songs, date added (the newest song) or times played; Artists and Composers by name
//! (the order before), number of songs, number of albums or times played; and Ascending or
//! Descending.  Choosing an order starts it the natural way round (A to Z, newest, most
//! first).  Each page keeps its order in player.json ("card_order"); pinned cards stay on
//! top in the order they were pinned (2.10).  Albums without a year or date stay last either
//! way, and ties keep the A to Z order.  Each page's order is worked out once per change of
//! the library, the pins, the order or (sorted by plays) the play history, never in every
//! frame.

use std::collections::HashMap;
use std::sync::Arc;

use egui::Ui;
use realhires::i18n;
use realhires::playerstate::{clean_card_order, CARD_ORDERS};
use realhires::pyunicode::casefold;
use realhires::{n_, tr};

use crate::icons::Icon;
use crate::look::Palette;
use crate::player::Player;

/// The memo of a page's card order: (library, pins, plays, the order, the profile).
pub type CardKey = (u64, u64, u64, String, String);

/// The name of an order in the Sort menu and on the button.
pub fn order_label(by: &str) -> &'static str {
    match by {
        "title" => n_!("Title"),
        "artist" => n_!("Artist"),
        "year" => n_!("Year"),
        "songs" => n_!("Number of Songs"),
        "added" => n_!("Date Added"),
        "albums" => n_!("Number of Albums"),
        "plays" => n_!("Times played"),
        _ => n_!("Name"),
    }
}

/// Whether an order starts from the highest when it is chosen (newest, most), as people
/// mostly want it; names and titles start from A.
fn starts_descending(by: &str) -> bool {
    !matches!(by, "title" | "artist" | "name")
}

/// The year a year field starts with ("2020", "2020-05-01"); None without one.
fn year_of(field: &str) -> Option<i64> {
    let digits: String = field.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// 0..values.len() sorted by the values (None last either way), ties in their index order
/// (the A to Z order of the page).
fn sorted_by<T: Ord>(values: Vec<Option<T>>, desc: bool) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..values.len()).collect();
    idx.sort_by(|&a, &b| {
        let by = match (&values[a], &values[b]) {
            (Some(x), Some(y)) => {
                if desc {
                    y.cmp(x)
                } else {
                    x.cmp(y)
                }
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        by.then(a.cmp(&b))
    });
    idx
}

impl Player {
    /// The order chosen for a card page ("albums", "artists", "composers"): (order, descending); the
    /// page's first order, ascending, when none was chosen.
    pub fn card_order(&self, page: &str) -> (&'static str, bool) {
        let Some((_, orders)) = CARD_ORDERS.iter().find(|(p, _)| *p == page) else { return ("name", false) };
        let saved = self.state.card_order.get(page).map(String::as_str).unwrap_or("");
        let (key, desc) = match saved.strip_suffix(":desc") {
            Some(k) => (k, true),
            None => (saved, false),
        };
        match orders.iter().copied().find(|o| *o == key) {
            Some(o) => (o, desc),
            None => (orders[0], false),
        }
    }

    /// Choose a card page's order; saved at once.  The page's first order ascending (its
    /// order before 2.35) is kept as no choice, so player.json gains nothing for it.
    pub fn set_card_order(&mut self, page: &str, by: &str, desc: bool) {
        let Some(order) = clean_card_order(page, &if desc { format!("{by}:desc") } else { by.to_string() }) else { return };
        let first = CARD_ORDERS.iter().find(|(p, _)| *p == page).map(|(_, o)| o[0]);
        let changed = if first == Some(order.as_str()) {
            self.state.card_order.remove(page).is_some()
        } else {
            self.state.card_order.insert(page.to_string(), order.clone()).as_deref() != Some(order.as_str())
        };
        if changed {
            self.save_state();
        }
    }

    /// How often each song was played by the profile in use, read once per change of the
    /// play history.
    fn card_play_counts(&mut self) -> Arc<HashMap<String, i64>> {
        let key = (self.history_gen, realhires::profiles::plays_profile());
        if let Some((k, v)) = &self.card_plays {
            if *k == key {
                return v.clone();
            }
        }
        let v = Arc::new(self.history.as_ref().map(|h| h.play_counts()).unwrap_or_default());
        self.card_plays = Some((key, v.clone()));
        v
    }

    /// The Albums page's cards (indices into the library's albums) in the order chosen, the
    /// pinned first.
    pub fn albums_in_order(&mut self) -> Arc<Vec<usize>> {
        let (by, desc) = self.card_order("albums");
        let plays = by == "plays";
        let key: CardKey = (
            self.lib.gen,
            self.pins_gen,
            if plays { self.history_gen } else { 0 },
            format!("{by}:{desc}"),
            if plays { realhires::profiles::plays_profile() } else { String::new() },
        );
        if let Some((k, v)) = self.card_memo.get("albums") {
            if *k == key {
                return v.clone();
            }
        }
        let albums = &self.lib.albums;
        let n = albums.len();
        let order: Vec<usize> = match by {
            "artist" => sorted_by(albums.iter().map(|a| Some(casefold(a.artist.trim()))).collect(), desc),
            "year" => sorted_by(albums.iter().map(|a| year_of(&a.year)).collect(), desc),
            "songs" => sorted_by(albums.iter().map(|a| Some(a.tracks.len())).collect(), desc),
            "added" => sorted_by(albums.iter().map(|a| a.tracks.iter().map(|t| t.added).max().filter(|t| *t > 0)).collect(), desc),
            "plays" => {
                let counts = self.card_play_counts();
                let albums = &self.lib.albums;
                sorted_by(albums.iter().map(|a| Some(a.tracks.iter().map(|t| counts.get(&t.path).copied().unwrap_or(0)).sum::<i64>())).collect(), desc)
            }
            // by title: the library's own order (title, then artist)
            _ if desc => (0..n).rev().collect(),
            _ => (0..n).collect(),
        };
        let v = Arc::new(self.state.pinned_first("album", &order, |a| self.lib.albums[*a].key.clone()));
        self.card_memo.insert("albums".into(), (key, v.clone()));
        v
    }

    /// A grouping page's cards (indices into `lib.groups(kind)`) in their order, the pinned
    /// first: on Artists (2.35) and Composers (2.61) the order chosen, on the others their own
    /// order.  The songs without a composer are last in any order.
    pub fn groups_in_order(&mut self, kind: &'static str) -> Arc<Vec<usize>> {
        let n = self.lib.groups(kind).len();
        let pin = crate::pins::pin_kind(kind);
        if !CARD_ORDERS.iter().any(|(p, _)| *p == kind) {
            return self.pinned_order(&format!("groups:{kind}"), pin, n, |p, i| p.lib.groups(kind)[i].name.clone());
        }
        let (by, desc) = self.card_order(kind);
        let plays = by == "plays";
        let key: CardKey = (
            self.lib.gen,
            self.pins_gen,
            if plays { self.history_gen } else { 0 },
            format!("{by}:{desc}"),
            if plays { realhires::profiles::plays_profile() } else { String::new() },
        );
        if let Some((k, v)) = self.card_memo.get(kind) {
            if *k == key {
                return v.clone();
            }
        }
        let mut order: Vec<usize> = match by {
            "songs" => sorted_by(self.lib.groups(kind).iter().map(|g| Some(g.tracks.len())).collect(), desc),
            "albums" => {
                let per = self.lib.group_albums.get(kind);
                sorted_by((0..n).map(|i| Some(per.and_then(|v| v.get(i)).map_or(0, Vec::len))).collect(), desc)
            }
            "plays" => {
                let counts = self.card_play_counts();
                sorted_by(
                    self.lib.groups(kind).iter().map(|g| Some(g.tracks.iter().map(|t| counts.get(&t.path).copied().unwrap_or(0)).sum::<i64>())).collect(),
                    desc,
                )
            }
            // by name: the library's own order
            _ if desc => (0..n).rev().collect(),
            _ => (0..n).collect(),
        };
        order.sort_by_key(|i| crate::player::is_folder_group(kind, &self.lib.groups(kind)[*i].name)); // (stable)
        let v = Arc::new(self.state.pinned_first(pin, &order, |i| self.lib.groups(kind)[*i].name.clone()));
        self.card_memo.insert(kind.into(), (key, v.clone()));
        v
    }

    /// The Sort button of a card page's title row ("albums", "artists", "composers"; nothing for other
    /// pages): "Sort: Year" with an arrow showing the direction, and its menu of orders and
    /// Ascending / Descending.
    pub fn card_sort_button(&mut self, ui: &mut Ui, pal: &Palette, page: &str) {
        let Some((page, orders)) = CARD_ORDERS.iter().copied().find(|(p, _)| *p == page) else { return };
        let (by, desc) = self.card_order(page);
        let text = format!("{} {}", tr!("Sort:"), i18n::tr(order_label(by)));
        let icon = if desc { Icon::ChevronDown } else { Icon::ChevronUp };
        let r = crate::pages::pill_button(ui, pal, Some(icon), &text, false, true);
        let r = r.on_hover_text(tr!("Choose the order of the cards (pinned ones stay on top)"));
        let mut chosen = None;
        // (on a phone popping out as its other menus do, APK 1.2)
        crate::popmenu::menu(&r, false, |ui| {
            use crate::popmenu::{caption, choice, sep};
            caption(ui, tr!("Sort by"));
            for o in orders {
                if choice(ui, Icon::Filter, i18n::tr(order_label(o)), by == *o, true) {
                    chosen = Some((*o, if by == *o { desc } else { starts_descending(o) }));
                    ui.close();
                }
            }
            sep(ui);
            if choice(ui, Icon::ChevronUp, tr!("Ascending"), !desc, true) {
                chosen = Some((by, false));
                ui.close();
            }
            if choice(ui, Icon::ChevronDown, tr!("Descending"), desc, true) {
                chosen = Some((by, true));
                ui.close();
            }
        });
        if let Some((o, d)) = chosen {
            self.set_card_order(page, o, d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_values_stay_last_and_ties_keep_their_order() {
        let v = vec![Some(3), None, Some(1), Some(3), None, Some(2)];
        assert_eq!(sorted_by(v.clone(), false), [2, 5, 0, 3, 1, 4]);
        assert_eq!(sorted_by(v, true), [0, 3, 5, 2, 1, 4]);
        assert_eq!(year_of("2020-05-01"), Some(2020));
        assert_eq!(year_of(" 1999"), Some(1999));
        assert_eq!(year_of(""), None);
        assert_eq!(year_of("unknown"), None);
        assert!(starts_descending("year") && starts_descending("plays") && !starts_descending("title") && !starts_descending("name"));
    }

    use std::path::Path;
    use std::time::{Duration, Instant};

    use egui::PointerButton;
    use realhires::settings::Settings;
    use realhires::playerstate;

    use crate::pins210::{click_with, isolate, last, order, run, settle};
    use crate::player::Page;

    /// (title, artist, album, year)
    const SONGS: [(&str, &str, &str, &str); 8] = [
        ("Apple Pie", "Ann Archer", "Autumn", "2001"),
        ("Blue Moon", "Zed Zane", "Breeze", "2019"),
        ("Blue Sky", "Zed Zane", "Breeze", "2019"),
        ("Blue Sea", "Zed Zane", "Breeze", "2019"),
        ("Cold Rain", "Ben Brook", "Cinder", ""),
        ("Cold Wind", "Ben Brook", "Cinder", ""),
        ("Zebra Song", "Cara Cole", "Zenith", "2010"),
        ("Zeta Song", "Zed Zane", "Zeta", "2005"),
    ];
    const ALBUMS: [&str; 5] = ["Autumn", "Breeze", "Cinder", "Zenith", "Zeta"];
    const ARTISTS: [&str; 4] = ["Ann Archer", "Ben Brook", "Cara Cole", "Zed Zane"];

    fn song(dir: &Path, n: usize, (title, artist, album, year): (&str, &str, &str, &str)) -> String {
        let d = dir.join(album);
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 300 + 40 * n);
        let mut meta = vec![format!("title={title}"), format!("artist={artist}"), format!("album={album}"), format!("track={}", n + 1)];
        if !year.is_empty() {
            meta.push(format!("date={year}"));
        }
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    /// Click the page's Sort button and `entry` in its menu.
    fn sort_by(ctx: &egui::Context, p: &mut Player, entry: &str) {
        let d = settle(ctx, p);
        let button = d.texts.iter().rev().find(|(s, _)| s.starts_with("Sort: ")).map(|(_, r)| *r).expect("a Sort button");
        click_with(ctx, p, button.center(), PointerButton::Primary);
        let mut at = None;
        for _ in 0..4 {
            if let Some((_, r)) = run(ctx, p, vec![]).nodes.into_iter().find(|(l, _)| l == entry) {
                at = Some(r.center());
                break;
            }
        }
        let at = at.unwrap_or_else(|| panic!("no {entry:?} in the Sort menu"));
        click_with(ctx, p, at, PointerButton::Primary);
        settle(ctx, p);
    }

    /// The Sort button beside Select on Albums and Artists, each order, Ascending and
    /// Descending, pinned cards on top, times played, and the order kept in player.json.
    #[test]
    fn sort_button_235_albums_and_artists() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-cardorder235-{}", std::process::id()));
        isolate(&tmp);
        let music = tmp.join("Music");
        let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        cfg.theme = "Light".into();
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        let t0 = Instant::now();
        while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
            run(&ctx, &mut p, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }

        // ---- Albums: A to Z by title at first, Sort beside Select
        p.go(Page::Albums);
        let d = settle(&ctx, &mut p);
        assert_eq!(order(&d, &ALBUMS), ALBUMS);
        let (sort, select) = (last(&d, "Sort: Title"), last(&d, "Select"));
        assert!(sort.right() < select.left() && (sort.center().y - select.center().y).abs() < 4.0, "Sort {sort:?} beside Select {select:?}");
        assert!(sort.left() > 0.0 && select.right() <= 1024.0);

        // by year, newest first; an album without one last
        sort_by(&ctx, &mut p, "Year");
        assert_eq!(p.card_order("albums"), ("year", true));
        let d = settle(&ctx, &mut p);
        assert!(d.texts.iter().any(|(s, _)| s == "Sort: Year"));
        assert_eq!(order(&d, &ALBUMS), ["Breeze", "Zenith", "Zeta", "Autumn", "Cinder"]);
        assert_eq!(playerstate::load(None).card_order.get("albums").map(String::as_str), Some("year:desc"), "saved at once");
        sort_by(&ctx, &mut p, "Ascending");
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Autumn", "Zeta", "Zenith", "Breeze", "Cinder"]);

        // by number of songs, most first; ties A to Z
        sort_by(&ctx, &mut p, "Number of Songs");
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Breeze", "Cinder", "Autumn", "Zenith", "Zeta"]);
        // by artist, A to Z
        sort_by(&ctx, &mut p, "Artist");
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Autumn", "Cinder", "Zenith", "Breeze", "Zeta"]);
        // by title, Z to A
        sort_by(&ctx, &mut p, "Title");
        sort_by(&ctx, &mut p, "Descending");
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Zeta", "Zenith", "Cinder", "Breeze", "Autumn"]);

        // a pinned album stays on top whatever the order
        let autumn = p.lib.albums.iter().find(|a| a.title == "Autumn").unwrap().key.clone();
        p.set_pinned("album", &autumn, true);
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Autumn", "Zeta", "Zenith", "Cinder", "Breeze"]);

        // by times played: a new play moves its album up
        sort_by(&ctx, &mut p, "Times played");
        let zenith = p.lib.track(&files[6]).unwrap().clone();
        for k in 0..2 {
            assert!(p.history.as_ref().unwrap().add_play(&zenith, 1_700_000_000.0 + k as f64, 60.0));
        }
        let cold = p.lib.track(&files[4]).unwrap().clone();
        assert!(p.history.as_ref().unwrap().add_play(&cold, 1_700_000_100.0, 60.0));
        p.history_gen += 1;
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Autumn", "Zenith", "Cinder", "Breeze", "Zeta"]);
        p.set_pinned("album", &autumn, false);
        assert_eq!(order(&settle(&ctx, &mut p), &ALBUMS), ["Zenith", "Cinder", "Autumn", "Breeze", "Zeta"]);

        // ---- Artists: by name at first, then by songs and by albums
        p.go(Page::Artists);
        let d = settle(&ctx, &mut p);
        assert_eq!(order(&d, &ARTISTS), ARTISTS);
        let (sort, select) = (last(&d, "Sort: Name"), last(&d, "Select"));
        assert!(sort.right() < select.left(), "Sort {sort:?} beside Select {select:?}");
        sort_by(&ctx, &mut p, "Number of Songs");
        assert_eq!(order(&settle(&ctx, &mut p), &ARTISTS), ["Zed Zane", "Ben Brook", "Ann Archer", "Cara Cole"]);
        sort_by(&ctx, &mut p, "Number of Albums");
        assert_eq!(order(&settle(&ctx, &mut p), &ARTISTS), ["Zed Zane", "Ann Archer", "Ben Brook", "Cara Cole"]);
        sort_by(&ctx, &mut p, "Ascending");
        assert_eq!(order(&settle(&ctx, &mut p), &ARTISTS), ["Ann Archer", "Ben Brook", "Cara Cole", "Zed Zane"]);
        sort_by(&ctx, &mut p, "Times played");
        assert_eq!(order(&settle(&ctx, &mut p), &ARTISTS), ["Cara Cole", "Ben Brook", "Ann Archer", "Zed Zane"]);
        // other grouping pages have no Sort button
        p.go(Page::Genres);
        let d = settle(&ctx, &mut p);
        assert!(!d.texts.iter().any(|(s, _)| s.starts_with("Sort: ")));

        // ---- each page's order is kept for the next start; Title A to Z is no choice
        drop(p);
        let mut p = Player::new(&ctx, cfg, vec![]);
        // (its library read finished before the test ends: a read still running would write
        // into the next test's library, whose paths are in the same process-wide variables)
        let t0 = Instant::now();
        while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library again");
            run(&ctx, &mut p, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(p.card_order("albums"), ("plays", true));
        assert_eq!(p.card_order("artists"), ("plays", true));
        p.set_card_order("albums", "title", false);
        assert!(!playerstate::load(None).card_order.contains_key("albums"));
        assert_eq!(playerstate::load(None).card_order.get("artists").map(String::as_str), Some("plays:desc"));
    }
}
