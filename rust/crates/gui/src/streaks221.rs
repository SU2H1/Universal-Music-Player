//! 2.21 (issue #13 item 19): listening streaks (`streaks.rs`; the tests, Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens: songs, albums and artists
//! played on 3 or more days in a row up to today or yesterday get a flame (after a song's
//! title, at the top right of an album's cover, its page's jacket and an artist's tile, at
//! the top right of Now Playing's cover) with the number of days on hover; the others get none; Your Stats'
//! calendar marks every day of a listening streak, past ones too, and no lone day; the
//! setting Show listening streaks hides every flame.

use std::path::Path;

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate, stats, streaks};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// (title, artist, album)
const SONGS: [(&str, &str, &str); 4] =
    [("Apple Pie", "Ann Archer", "Autumn"), ("Blue Moon", "Ben Brook", "Breeze"), ("Cold Rain", "Ben Brook", "Breeze"), ("Dry Leaf", "Cara Cole", "Cliff")];

type Texts = Vec<(String, Rect)>;

fn song(dir: &Path, n: usize, (title, artist, album): (&str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=20", 300 + 40 * n);
    let meta = [format!("title={title}"), format!("artist={artist}"), format!("album={album}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

fn isolate(tmp: &Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
}

/// A frame; the clock moves 0.25 s per frame, so that a tooltip shows under a still pointer.
fn run(ctx: &egui::Context, p: &mut Player, clock: &mut f64, events: Vec<Event>) -> Texts {
    fn walk(shape: &egui::Shape, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    *clock += 0.25;
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), time: Some(*clock), events, ..Default::default() };
    let output = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut out = vec![];
    output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
    output.drop_without_applying_deltas();
    out
}

fn settle(ctx: &egui::Context, p: &mut Player, clock: &mut f64) -> Texts {
    for _ in 0..4 {
        run(ctx, p, clock, vec![]);
    }
    run(ctx, p, clock, vec![])
}

/// The page `page` with the pointer out of the way.
fn show(ctx: &egui::Context, p: &mut Player, clock: &mut f64, page: Page) -> Texts {
    p.go(page);
    run(ctx, p, clock, vec![Event::PointerMoved(pos2(W - 4.0, H / 2.0))]);
    settle(ctx, p, clock)
}

/// The texts shown after the pointer rested on `at` for a second.
fn hover(ctx: &egui::Context, p: &mut Player, clock: &mut f64, at: Pos2) -> Texts {
    run(ctx, p, clock, vec![Event::PointerMoved(at)]);
    for _ in 0..4 {
        run(ctx, p, clock, vec![]);
    }
    run(ctx, p, clock, vec![])
}

fn flames(t: &Texts) -> Vec<Rect> {
    t.iter().filter(|(s, _)| s == streaks::FLAME).map(|(_, r)| *r).collect()
}

fn find(t: &Texts, text: &str) -> Rect {
    t.iter().find(|(s, _)| s == text).map(|(_, r)| *r).unwrap_or_else(|| panic!("{text:?} is not shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>()))
}

fn shows(t: &Texts, text: &str) -> bool {
    t.iter().any(|(s, _)| s == text)
}

#[test]
fn listening_streaks_221() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-streaks221-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    assert!(cfg.show_streaks, "streaks show by default");
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let mut clock = 0.0;
    let t0 = std::time::Instant::now();
    while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
        assert!(t0.elapsed() < std::time::Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, &mut clock, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // the flame is in the app's fonts (not a box), after all the others
    let fonts = |fam: egui::FontFamily| ctx.fonts_mut(|f| f.characters(&fam).get(&'🔥').cloned().unwrap_or_default());
    assert_eq!(fonts(egui::FontFamily::Proportional), ["NotoEmoji-Regular"], "the flame's font");
    assert_eq!(fonts(crate::look::bold()), ["NotoEmoji-Regular"]);
    let order = ctx.fonts_mut(|f| f.definitions().families[&egui::FontFamily::Proportional].clone());
    assert_eq!(order.last().map(String::as_str), Some("NotoEmoji-Regular"), "{order:?}");
    assert!(!order.iter().any(|f| f == "emoji-icon-font"), "{order:?}");

    // ---- the plays: a day `k` days ago at noon (today: halfway since midnight)
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let today = stats::local_parts(now);
    let (midnight, _) = stats::day_bounds(today.year, today.month, today.day);
    let at = |k: i64| if k == 0 { midnight + (now - midnight) / 2.0 } else { midnight - k as f64 * 86400.0 + 43200.0 };
    let [apple, blue, cold, dry] = [0, 1, 2, 3].map(|i| p.lib.track(&files[i]).unwrap().clone());
    let h = p.history.as_ref().unwrap();
    // Apple Pie: today and the 2 days before (3 days); Breeze: 1 to 4 days ago (4 days, up
    // to yesterday); Dry Leaf: today, yesterday (2 days), 10 to 12 days ago (a past streak)
    // and alone 20 days ago; a play too short to count 3 days ago
    for (t, days) in [(&apple, vec![0, 1, 2]), (&blue, vec![1, 2]), (&cold, vec![3, 4]), (&dry, vec![0, 1, 10, 11, 12, 20])] {
        for k in days {
            assert!(h.add_play(t, at(k), t.duration));
        }
    }
    assert!(h.add_play(&dry, at(3), 3.0));
    p.history_gen += 1;
    assert_eq!(p.song_streak(&files[0]), 3);
    assert_eq!((p.song_streak(&files[1]), p.song_streak(&files[2]), p.song_streak(&files[3])), (0, 0, 0), "2 days or less, or not up to yesterday");
    let album = |p: &Player, name: &str| p.lib.albums.iter().position(|a| a.title == name).unwrap();
    let (autumn, breeze, cliff) = (album(&p, "Autumn"), album(&p, "Breeze"), album(&p, "Cliff"));
    assert_eq!((p.album_streak(autumn), p.album_streak(breeze), p.album_streak(cliff)), (3, 4, 0));
    let artist = |p: &Player, name: &str| p.lib.groups("artists").iter().position(|g| g.name == name).unwrap();
    let (ann, ben, cara) = (artist(&p, "Ann Archer"), artist(&p, "Ben Brook"), artist(&p, "Cara Cole"));
    assert_eq!((p.group_streak("artists", ann), p.group_streak("artists", ben), p.group_streak("artists", cara)), (3, 4, 0));
    assert_eq!(p.group_streak("genres", 0), 0, "only artists' tiles");
    // the listening days: 0 to 4 days ago and 10 to 12 days ago are streaks, 20 days ago not
    let day = |k: i64| stats::local_parts(at(k));
    for k in [0, 1, 2, 3, 4, 10, 11, 12] {
        let d = day(k);
        assert!(p.streak_day(d.year, d.month, d.day), "{k} days ago is a streak day");
    }
    for k in [5, 9, 13, 20] {
        let d = day(k);
        assert!(!p.streak_day(d.year, d.month, d.day), "{k} days ago is no streak day");
    }

    // ---- Songs: a flame right after the title of Apple Pie only, its days on hover
    let t = show(&ctx, &mut p, &mut clock, Page::AllSongs);
    let title = find(&t, "Apple Pie");
    let f = flames(&t);
    assert_eq!(f.len(), 1, "one song with a streak: {f:?}");
    assert!(f[0].left() >= title.right() && f[0].left() < title.right() + 12.0 && (f[0].center().y - title.center().y).abs() < 8.0, "{title:?} {f:?}");
    assert!(f[0].center().y <= title.center().y + 0.5, "at the top of the title: {title:?} {f:?}");
    let t = hover(&ctx, &mut p, &mut clock, f[0].center());
    assert!(shows(&t, "Played on 3 days in a row"), "the days on hover");

    // ---- Albums: a flame at the top right of Autumn's and Breeze's covers
    let t = show(&ctx, &mut p, &mut clock, Page::Albums);
    let f = flames(&t);
    assert_eq!(f.len(), 2, "{f:?}");
    for name in ["Autumn", "Breeze"] {
        let below = find(&t, name);
        assert!(f.iter().any(|r| r.center().y < below.top() - 60.0 && r.center().x > below.left() + 60.0 && r.center().x < below.left() + 260.0), "{name}: {below:?} {f:?}");
    }
    let cliff_title = find(&t, "Cliff");
    assert!(!f.iter().any(|r| r.center().x > cliff_title.left() && r.center().x < cliff_title.left() + 160.0 && r.center().y < cliff_title.top()), "no flame on Cliff");
    let below = find(&t, "Breeze");
    let breeze_flame = *f.iter().find(|r| r.center().x > below.left() + 60.0 && r.center().x < below.left() + 260.0).unwrap();
    let t = hover(&ctx, &mut p, &mut clock, breeze_flame.center());
    assert!(shows(&t, "Played on 4 days in a row"), "Breeze's days on hover");

    // ---- an album's page: the flame on its jacket
    let key = p.lib.albums[breeze].key.clone();
    let t = show(&ctx, &mut p, &mut clock, Page::Album(key));
    let jacket = p.album_cover_rect.expect("the album's cover");
    assert!(flames(&t).iter().any(|r| jacket.contains(r.center()) && r.center().x > jacket.right() - 30.0 && r.center().y < jacket.top() + 30.0), "{jacket:?} {:?}", flames(&t));
    let key = p.lib.albums[cliff].key.clone();
    let t = show(&ctx, &mut p, &mut clock, Page::Album(key));
    let jacket = p.album_cover_rect.unwrap();
    assert!(!flames(&t).iter().any(|r| jacket.contains(r.center())), "none on Cliff's jacket");

    // ---- Artists: Ann Archer and Ben Brook
    let t = show(&ctx, &mut p, &mut clock, Page::Artists);
    assert_eq!(flames(&t).len(), 2, "{:?}", flames(&t));

    // ---- Now Playing: the playing song's streak at the top right of its cover
    p.play_list(vec![files[0].clone()], Some(&files[0]), "Songs");
    let t = show(&ctx, &mut p, &mut clock, Page::NowPlaying);
    let cover = p.np_hits.cover.expect("Now Playing's cover");
    let f = flames(&t);
    assert!(f.iter().any(|r| cover.contains(r.center()) && r.center().x > cover.right() - 30.0 && r.center().y < cover.top() + 30.0), "{cover:?} {f:?}");

    // ---- Your Stats: every streak day of this month marked, no other day
    p.calendar.month = (today.year, today.month);
    p.calendar.day = None;
    let t = show(&ctx, &mut p, &mut clock, Page::Stats);
    let month = find(&t, &stats::month_title(today.year, today.month));
    let weeks = stats::month_grid(today.year, today.month).len() as f32;
    let cal = Rect::from_min_max(pos2(month.left() - 4.0, month.top()), pos2(month.left() + 7.0 * 80.0, month.top() + 64.0 + 44.0 * weeks + 8.0));
    let marked = flames(&t).into_iter().filter(|r| cal.contains(r.center())).count();
    let expected = [0, 1, 2, 3, 4, 10, 11, 12].iter().filter(|&&k| (day(k).year, day(k).month) == (today.year, today.month)).count();
    assert_eq!(marked, expected, "the streak days of this month on the calendar");
    if expected > 0 {
        // today's cell (a day of the current streak): the flame at its top right
        let num = t.iter().filter(|(s, r)| *s == today.day.to_string() && cal.contains(r.center())).map(|(_, r)| *r).next().unwrap();
        assert!(flames(&t).iter().any(|r| r.center().x > num.right() && r.center().y < num.top() + 2.0 && (r.center().x - num.center().x) < 40.0), "{num:?}");
    }

    // ---- the setting hides every flame
    p.scanner.cfg.show_streaks = false;
    for page in [Page::AllSongs, Page::Albums, Page::Artists, Page::NowPlaying, Page::Stats] {
        let t = show(&ctx, &mut p, &mut clock, page.clone());
        assert!(flames(&t).is_empty(), "{page:?} shows no flame with the setting off");
    }
    assert_eq!((p.song_streak(&files[0]), p.album_streak(breeze)), (0, 0));
    p.scanner.cfg.show_streaks = true;
    let t = show(&ctx, &mut p, &mut clock, Page::AllSongs);
    assert_eq!(flames(&t).len(), 1, "back on");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
