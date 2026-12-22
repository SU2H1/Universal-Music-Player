//! 2.39 (the user's ask of 2026-12-22): shuffle's order from what the player knows about the
//! listener (`taste`, `PlayQueue::taste`): likes, plays and skips, this sitting, songs played
//! lately, artists and albums kept apart, songs the user queued or moved left alone; and the
//! mixes: the Daily Mix does not change while it is played, New For You changes with the week,
//! and moods, tempo and decade count.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use realhires::moods::Mood;
use realhires::musiclib::{known_genres, Track};
use realhires::playqueue::{PlayQueue, Song};
use realhires::recommend::{self, Known, When};
use realhires::stats::Play;
use realhires::taste::{reaction, sitting, Session, Together, Traits, Weigher, SITTING_GAP};

const NOW: f64 = 1_798_000_000.0;
const DAY: f64 = 86_400.0;

fn track(n: usize, artist: &str, album: &str, genre: &str, year: &str) -> Track {
    Track {
        path: format!("/m/{n:03}.flac"),
        title: format!("Song {n}"),
        artist: artist.into(),
        album: album.into(),
        genre: genre.into(),
        year: year.into(),
        duration: 200.0,
        ..Default::default()
    }
}

fn play(t: &Track, started: f64, seconds: f64) -> Play {
    Play { path: t.path.clone(), started, seconds, duration: t.duration, ..Default::default() }
}

fn song(t: &Track) -> Song {
    Song { path: t.path.clone(), title: t.title.clone(), artist: t.artist.clone(), album: t.album.clone(), genre: t.genre.clone(), ..Default::default() }
}

struct Listener {
    tracks: Vec<Track>,
    plays: Vec<Play>,
    liked: Vec<String>,
    disliked: Vec<String>,
    moods: HashMap<String, Mood>,
}

impl Listener {
    fn new(tracks: Vec<Track>) -> Listener {
        Listener { tracks, plays: vec![], liked: vec![], disliked: vec![], moods: HashMap::new() }
    }

    fn known(&self) -> Known<'_> {
        Known { tracks: &self.tracks, plays: &self.plays, liked: &self.liked, disliked: &self.disliked, moods: &self.moods, strengths: None, ignored: None }
    }

    fn weigher(&self, now: f64) -> Arc<Weigher> {
        let traits = Arc::new(Traits::new(&self.tracks, &self.moods, &known_genres(&self.tracks)));
        let together = Together::new(&traits, &self.plays);
        let heard: Vec<(String, f64)> = sitting(&self.plays, now)
            .iter()
            .map(|p| (p.path.clone(), reaction(p, self.liked.contains(&p.path), self.disliked.contains(&p.path))))
            .collect();
        Arc::new(Weigher {
            session: Session::new(&traits, &together, &heard),
            traits,
            taste: Arc::new(recommend::taste_scores(&self.known(), now)),
            last_played: Arc::new(self.plays.iter().map(|p| (p.path.clone(), p.started)).collect()),
            strengths: Default::default(),
            now,
        })
    }

    fn queue(&self, shuffle: &str, seed: u64) -> PlayQueue {
        let paths = self.tracks.iter().map(|t| t.path.clone()).collect();
        let mut q = PlayQueue::new(self.tracks.iter().map(song).collect(), paths, shuffle, "off", seed);
        q.disliked = self.disliked.iter().cloned().collect();
        q.known_genres = Some(Arc::new(known_genres(&self.tracks)));
        q.taste = Some(self.weigher(NOW));
        q
    }

    fn artist(&self, path: &str) -> &str {
        &self.tracks.iter().find(|t| t.path == path).unwrap().artist
    }
}

/// The mean place of the songs `of` says yes to, over 40 shuffles started from song 0.
fn mean_place(l: &Listener, of: impl Fn(&Track) -> bool) -> f64 {
    let (mut sum, mut n) = (0.0, 0.0);
    for seed in 0..40 {
        let mut q = l.queue("library", seed);
        q.start("/m/000.flac");
        for (i, p) in q.up_next(1000).iter().enumerate() {
            if of(l.tracks.iter().find(|t| t.path == *p).unwrap()) {
                sum += i as f64;
                n += 1.0;
            }
        }
    }
    sum / n
}

#[test]
fn every_song_comes_once_and_artists_and_albums_stay_apart() {
    // artist A has 60 songs on three albums, B 30, C 15 and 45 others one each
    let mut tracks = vec![];
    for n in 0..150 {
        let (artist, album) = match n {
            0..=59 => ("A".to_string(), format!("A{}", n % 3)),
            60..=89 => ("B".to_string(), "B".to_string()),
            90..=104 => ("C".to_string(), "C".to_string()),
            _ => (format!("X{n}"), String::new()),
        };
        tracks.push(track(n, &artist, &album, "Pop", ""));
    }
    let l = Listener::new(tracks);
    let mut orders = HashSet::new();
    for seed in 0..30 {
        let mut q = l.queue("library", seed);
        q.start("/m/000.flac");
        let order: Vec<String> = std::iter::once("/m/000.flac".to_string()).chain(q.up_next(1000)).collect();
        assert_eq!(order.iter().collect::<HashSet<_>>().len(), 150, "every song, once");
        for w in order.windows(2) {
            assert_ne!(l.artist(&w[0]), l.artist(&w[1]), "seed {seed}: {w:?}");
        }
        // C has one song in ten: three others or more between two of them, but near the end
        let c: Vec<usize> = (0..100).filter(|i| l.artist(&order[*i]) == "C").collect();
        assert!(c.windows(2).all(|w| w[1] - w[0] > 3), "seed {seed}: {c:?}");
        // the three albums of A take turns
        let albums: Vec<&str> = order.iter().filter_map(|p| l.tracks.iter().find(|t| t.path == *p && t.artist == "A")).map(|t| t.album.as_str()).collect();
        let same = albums.windows(2).filter(|w| w[0] == w[1]).count();
        assert!(same <= 3, "seed {seed}: {same} of 59 songs of A follow one of the same album");
        orders.insert(order);
    }
    assert_eq!(orders.len(), 30, "another shuffle, another order");
    // one artist alone, and one with more than half: as far apart as they can be
    for (a, most) in [(10, 9), (7, 3), (6, 1), (5, 0)] {
        let l = Listener::new((0..10).map(|n| track(n, if n < a { "A" } else { ["B", "C", "D", "E", "F"][n - 5] }, "", "Pop", "")).collect());
        let mut q = l.queue("library", 3);
        q.start("/m/000.flac");
        let order: Vec<String> = std::iter::once("/m/000.flac".to_string()).chain(q.up_next(20)).collect();
        assert_eq!(order.len(), 10);
        let met = order.windows(2).filter(|w| l.artist(&w[0]) == l.artist(&w[1])).count();
        assert!(met <= most, "{a} of ten by A: {met} meet in {order:?}");
    }
}

#[test]
fn likes_plays_and_skips_move_songs_but_every_song_has_its_chance() {
    let mut l = Listener::new((0..100).map(|n| track(n, &format!("Artist {n}"), "", "", "")).collect());
    // 1-10 liked, 11-20 skipped again and again a month ago, 21-30 heard to the end an hour ago
    l.liked = (1..=10).map(|n| l.tracks[n].path.clone()).collect();
    for n in 11..=20 {
        for d in [32.0, 31.0, 30.0] {
            l.plays.push(play(&l.tracks[n], NOW - d * DAY + n as f64, 3.0));
        }
    }
    l.plays.sort_by(|a, b| a.started.total_cmp(&b.started));
    l.plays.extend((21..=30).map(|n| play(&l.tracks[n], NOW - 3.0 * 3600.0 + n as f64, 200.0)));
    let number = |t: &Track| t.path[3..6].parse::<usize>().unwrap();
    let liked = mean_place(&l, |t| (1..=10).contains(&number(t)));
    let skipped = mean_place(&l, |t| (11..=20).contains(&number(t)));
    let just = mean_place(&l, |t| (21..=30).contains(&number(t)));
    let others = mean_place(&l, |t| number(t) > 30);
    assert!(liked < others - 8.0 && others < skipped - 4.0 && others < just - 8.0, "{liked} {others} {skipped} {just}");
    // a preference, not a rule: within 60 shuffles nearly every song was among the next 20
    let mut seen = HashSet::new();
    for seed in 0..60 {
        let mut q = l.queue("library", seed);
        q.start("/m/000.flac");
        seen.extend(q.up_next(20));
    }
    assert!(seen.len() >= 95, "{}", seen.len());
}

#[test]
fn the_songs_to_come_follow_this_sitting() {
    // jazz and bebop (near each other on the map), techno and metal, every song by another artist
    let genres = ["Jazz", "Bebop", "Techno", "Metal"];
    let mut l = Listener::new((0..120).map(|n| track(n, &format!("Artist {n}"), "", genres[n % 4], "")).collect());
    let share = |l: &Listener, order: &[String], g: &str| order.iter().filter(|p| l.tracks.iter().any(|t| t.path == **p && t.genre == g)).count();
    let next: Vec<PlayQueue> = (0..40)
        .map(|seed| {
            let mut q = l.queue("library", seed);
            q.start("/m/000.flac");
            q
        })
        .collect();
    let count = |l: &Listener, qs: &[PlayQueue], g: &str| qs.iter().map(|q| share(l, &q.up_next(12), g)).sum::<usize>();
    let before: Vec<usize> = genres.iter().map(|g| count(&l, &next, g)).collect();
    // three techno songs skipped, two jazz songs heard to the end
    for (i, (n, seconds)) in [(2, 4.0), (6, 3.0), (4, 200.0), (10, 5.0), (8, 200.0)].into_iter().enumerate() {
        l.plays.push(play(&l.tracks[n], NOW - 900.0 + 200.0 * i as f64 - 150.0, seconds));
    }
    assert_eq!(sitting(&l.plays, NOW).len(), 5);
    let mut adapted = next.clone();
    for q in &mut adapted {
        let up = q.up_next(1000);
        assert!(q.adapt(l.weigher(NOW)));
        let after = q.up_next(1000);
        assert_eq!(up.iter().collect::<HashSet<_>>(), after.iter().collect::<HashSet<_>>(), "the same songs");
        assert_eq!(q.current(), Some("/m/000.flac"));
    }
    let after: Vec<usize> = genres.iter().map(|g| count(&l, &adapted, g)).collect();
    assert!(after[0] * 10 > before[0] * 13, "more jazz: {before:?} {after:?}");
    assert!(after[1] > before[1], "and the bebop near it: {before:?} {after:?}");
    assert!(after[2] * 10 < before[2] * 5, "less techno: {before:?} {after:?}");
    assert!(after[2] > 0, "but not none");
    // weighed again with nothing new said: the same order
    let mut q = adapted[0].clone();
    q.adapt(l.weigher(NOW));
    assert_eq!(q.up_next(1000), adapted[0].up_next(1000));
    // an hour later it is another sitting
    assert!(sitting(&l.plays, NOW + SITTING_GAP + 3600.0).is_empty());
}

#[test]
fn what_the_user_queued_or_moved_stays() {
    let l = Listener::new((0..40).map(|n| track(n, &format!("Artist {n}"), "", if n % 2 == 0 { "Jazz" } else { "Techno" }, "")).collect());
    let mut heard = Listener::new(l.tracks.clone());
    heard.plays = (1..8).step_by(2).map(|n| play(&l.tracks[n], NOW - 600.0 + n as f64 * 10.0, 2.0)).collect();
    // queued songs come first, in their order
    let mut q = l.queue("library", 5);
    q.start("/m/000.flac");
    let queued = ["/m/011.flac".to_string(), "/m/013.flac".to_string()];
    q.play_next(&queued);
    let before = q.up_next(100);
    assert!(q.adapt(heard.weigher(NOW)));
    let after = q.up_next(100);
    assert_eq!(after[..2], queued);
    assert_ne!(after, before, "the rest follows the skips");
    // a song moved by the user: from then on the order is theirs
    q.move_upcoming(10, 4);
    let theirs = q.up_next(100);
    assert!(!q.adapt(l.weigher(NOW)));
    assert_eq!(q.up_next(100), theirs);
    // ... until shuffle builds a new one
    q.set_shuffle("songs");
    assert!(q.adapt(l.weigher(NOW)));
    // in order, an album and repeat album are never touched
    for (shuffle, repeat) in [("off", "off"), ("album", "off"), ("library", "album")] {
        let mut q = l.queue(shuffle, 5);
        q.set_repeat(repeat);
        q.start("/m/000.flac");
        let before = q.up_next(100);
        assert!(!q.adapt(heard.weigher(NOW)), "{shuffle} {repeat}");
        assert_eq!(q.up_next(100), before);
    }
}

#[test]
fn the_first_song_disliked_songs_repeats_and_shared_genres() {
    let genres = ["Rock; Pop", "Rock", "Pop", "Jazz", "", "Pop Rock"];
    let mut l = Listener::new((0..60).map(|n| track(n, &format!("Artist {n}"), "", genres[n % 6], "")).collect());
    l.disliked = (0..30).map(|n| l.tracks[n].path.clone()).collect();
    let paths: Vec<String> = l.tracks.iter().map(|t| t.path.clone()).collect();
    for seed in 0..50 {
        let mut q = l.queue("songs", seed);
        q.gap = 25;
        q.recent = paths[30..50].to_vec();
        let first = q.pick_first(&paths).unwrap();
        assert!(paths[50..].contains(&first), "{first} is disliked or was just played");
        // only disliked songs: one of them all the same
        assert!(q.pick_first(&paths[..5]).is_some());
        assert_eq!(q.pick_first(&[]), None);
        // no repeats: the songs just played at the end, before and after the order adapts
        q.start(&first);
        for _ in 0..2 {
            let up = q.up_next(100);
            assert_eq!((up.len(), up[..9].iter().filter(|p| q.recent.contains(p)).count()), (29, 0), "{up:?}");
            q.adapt(l.weigher(NOW));
        }
    }
    // a song disliked while it waits is gone from the songs to come
    let mut q = l.queue("songs", 1);
    q.start(&paths[59]);
    let next = q.up_next(1)[0].clone();
    q.disliked.insert(next.clone());
    q.adapt(l.weigher(NOW));
    assert!(!q.up_next(100).contains(&next));
    // Same genre: every song sharing one of the song's genres
    l.disliked.clear();
    let of = |start: usize| -> HashSet<usize> {
        let mut q = l.queue("genre", 1);
        q.start(&paths[start]);
        q.up_next(100).iter().map(|p| p[3..6].parse::<usize>().unwrap() % 6).collect()
    };
    assert_eq!(of(0), HashSet::from([0, 1, 2]), "Rock; Pop: rock and pop, not Pop Rock");
    assert_eq!(of(1), HashSet::from([0, 1]));
    assert_eq!(of(4), HashSet::from([4]), "without a genre: the others without one");
}

/// 80 songs of 20 artists; the user knows and loves the first five artists' first songs.
fn listener() -> Listener {
    let mut l = Listener::new((0..80).map(|n| track(n, &format!("Artist {}", n / 4), &format!("Album {}", n / 4), "", if n % 2 == 0 { "1994" } else { "2015" })).collect());
    for d in 1..30 {
        for a in 0..5 {
            l.plays.push(play(&l.tracks[a * 4], NOW - d as f64 * DAY + a as f64 * 300.0, 200.0));
        }
    }
    l.plays.sort_by(|a, b| a.started.total_cmp(&b.started));
    l
}

#[test]
fn the_daily_mix_stays_while_it_is_played() {
    let mut l = listener();
    let when = When::at(NOW);
    assert!(when.midnight <= NOW && NOW - when.midnight < DAY + 3601.0, "{when:?}");
    assert_eq!(recommend::day_of(when.midnight + 60.0), when.day);
    let daily = |l: &Listener, w: &When| recommend::mixes(&l.known(), w).into_iter().find(|m| m.id == "daily").unwrap().paths;
    let morning = daily(&l, &when);
    assert!(morning.len() >= recommend::MIN_SONGS);
    // songs of the mix heard and skipped during the day
    for (i, p) in morning.iter().take(8).enumerate() {
        let t = l.tracks.iter().find(|t| t.path == *p).unwrap().clone();
        l.plays.push(play(&t, when.midnight + 30.0 + i as f64, if i % 2 == 0 { 200.0 } else { 3.0 }));
    }
    assert_eq!(daily(&l, &when), morning, "the same mix all day");
    let tomorrow = When::at(when.midnight + 1.5 * DAY);
    assert_ne!(daily(&l, &tomorrow), morning);
    // disliked: it leaves the mix at once
    l.disliked.push(morning[0].clone());
    assert!(!daily(&l, &when).contains(&morning[0]));
    // everything the app knows is from today: a mix all the same
    let mut fresh = Listener::new(l.tracks.clone());
    fresh.plays = (0..10).map(|n| play(&l.tracks[n * 4], when.midnight + 60.0 + n as f64, 200.0)).collect();
    assert!(daily(&fresh, &when).len() >= recommend::MIN_SONGS);
}

#[test]
fn new_for_you_is_drawn_every_week() {
    // 200 songs by 50 artists the user loves equally, one song of each known
    let mut l = Listener::new((0..200).map(|n| track(n, &format!("Artist {}", n / 4), "", "", "")).collect());
    for a in 0..50 {
        l.plays.push(play(&l.tracks[a * 4], NOW - 2.0 * DAY + a as f64 * 200.0, 200.0));
    }
    let week = |w: &str| {
        let when = When { week: w.into(), ..When::at(NOW) };
        recommend::mixes(&l.known(), &when).into_iter().find(|m| m.id == "discover").unwrap().paths
    };
    let (a, b) = (week("2026-12-21"), week("2026-12-28"));
    assert_eq!(a, week("2026-12-21"));
    assert_eq!(a.len(), recommend::DISCOVER_SIZE);
    let both = a.iter().filter(|p| b.contains(p)).count();
    assert!(both < 15, "{both} of 30 songs again the week after");
    // the week is the one of its Monday
    let monday = recommend::week_of(NOW);
    for d in 0..7 {
        let t = realhires::stats::local_parts(NOW);
        let day = NOW - t.wday as f64 * DAY + d as f64 * DAY;
        assert_eq!(recommend::week_of(day), monday, "day {d}");
    }
    assert_ne!(recommend::week_of(NOW + 7.0 * DAY), monday);
}

#[test]
fn artists_loved_for_long_and_mood_tempo_and_decade_count() {
    let mut l = listener();
    let score = |l: &Listener, n: usize| recommend::taste_scores(&l.known(), NOW)[&l.tracks[n].path];
    // one more artist with a single song heard once, against an artist with four
    l.plays.push(play(&l.tracks[60], NOW - 1000.0, 200.0));
    for n in [0, 1, 2] {
        l.plays.push(play(&l.tracks[n], NOW - 900.0 + n as f64, 200.0));
    }
    assert!(score(&l, 3) > score(&l, 63), "{} {}", score(&l, 3), score(&l, 63));
    // songs by unknown artists differ only by their decade (the known ones are from 1994)
    let l = listener();
    let mut l = Listener { liked: l.plays.iter().map(|p| p.path.clone()).collect::<HashSet<_>>().into_iter().collect(), ..l };
    l.disliked = vec![l.tracks[41].path.clone(), l.tracks[45].path.clone()]; // 2015
    assert!(score(&l, 70) > score(&l, 71), "{} {}", score(&l, 70), score(&l, 71));
    // ... and by their mood and tempo
    let mood = |m: &str, t: &str| Mood { mood: m.into(), tempo: t.into(), ..Default::default() };
    for n in 0..20 {
        l.moods.insert(l.tracks[n].path.clone(), mood("Chill", "Slow"));
    }
    for n in [41, 45] {
        l.moods.insert(l.tracks[n].path.clone(), mood("Intense", "Up-tempo"));
    }
    let before = score(&l, 72);
    l.moods.insert(l.tracks[72].path.clone(), mood("Chill", "Slow"));
    l.moods.insert(l.tracks[74].path.clone(), mood("Intense", "Up-tempo"));
    assert!(score(&l, 72) > before && before > score(&l, 74), "{} {before} {}", score(&l, 72), score(&l, 74));
    // nothing known: every song 0
    let none = Listener::new(l.tracks.clone());
    assert!(recommend::taste_scores(&none.known(), NOW).values().all(|v| *v == 0.0));
}

#[test]
fn reactions() {
    let t = track(0, "A", "", "", "");
    let r = |seconds: f64, liked: bool, disliked: bool| reaction(&play(&t, NOW, seconds), liked, disliked);
    assert_eq!((r(0.0, false, false), r(100.0, false, false), r(200.0, false, false)), (-1.0, 0.0, 0.6));
    assert!(r(3.0, false, false) < r(40.0, false, false) && r(40.0, false, false) < 0.0);
    assert_eq!((r(200.0, true, false), r(200.0, false, true)), (1.0, -1.0));
}
