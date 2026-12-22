//! 2.40 (the user's choice of 2026-12-22, "Build both"): how much each thing about a song matters
//! is learned from the listener's own plays and skips (`learn`), and suggestions seen again and
//! again without being played give way in the mixes (`Library::add_shown()`, `ignored()`).

use std::collections::HashMap;

use realhires::learn::{learn, Strengths, ALBUM, ARTIST, GENRE, LEAST_OWN, MOOD, MOST, OWN};
use realhires::moods::Mood;
use realhires::musiclib::{known_genres, Library, Track, SHOWN_DAYS};
use realhires::playqueue::SplitMix64;
use realhires::recommend::{self, Known, When};
use realhires::stats::Play;
use realhires::taste::{Together, Traits};

const NOW: f64 = 1_798_000_000.0;
const DAY: f64 = 86_400.0;
const GENRES: [&str; 4] = ["Jazz", "Techno", "Metal", "Pop"];
const MOODS: [&str; 4] = ["Chill", "Intense", "Happy", "Sad"];

/// 400 songs of 40 artists, each in any genre and mood.
fn library() -> (Vec<Track>, HashMap<String, Mood>) {
    let mut r = SplitMix64::new(7);
    let tracks: Vec<Track> = (0..400)
        .map(|n| Track {
            path: format!("/m/{n:03}.flac"),
            title: format!("Song {n}"),
            artist: format!("Artist {}", n % 40),
            album: format!("Album {}", n % 80),
            genre: GENRES[(r.next() >> 33) as usize % 4].into(),
            duration: 200.0,
            ..Default::default()
        })
        .collect();
    let moods = tracks.iter().map(|t| (t.path.clone(), Mood { mood: MOODS[(r.next() >> 33) as usize % 4].into(), ..Default::default() })).collect();
    (tracks, moods)
}

/// 80 days of 15 random songs a day, each heard nine times in ten if `likes` says so, else one
/// time in ten.
fn history(tracks: &[Track], likes: impl Fn(&Track) -> bool) -> Vec<Play> {
    let mut r = SplitMix64::new(11);
    (0..1200)
        .map(|i| {
            let t = &tracks[(r.next() >> 33) as usize % tracks.len()];
            let heard = (r.next() >> 33) % 10 < if likes(t) { 9 } else { 1 };
            let started = NOW - (80 - i / 15) as f64 * DAY + (i % 15) as f64 * 201.0;
            Play { path: t.path.clone(), started, seconds: if heard { 200.0 } else { 5.0 }, duration: 200.0, ..Default::default() }
        })
        .collect()
}

fn learned(tracks: &[Track], moods: &HashMap<String, Mood>, plays: &[Play]) -> Strengths {
    let traits = Traits::new(tracks, moods, &known_genres(tracks));
    learn(&traits, &Together::new(&traits, plays), plays)
}

#[test]
fn what_matters_to_a_listener_is_learned() {
    let (tracks, moods) = library();
    let of = |likes: &dyn Fn(&Track) -> bool| learned(&tracks, &moods, &history(&tracks, likes));
    // three listeners: one goes by the genre, one by the mood, one by the artist
    let genre = of(&|t| t.genre == "Jazz" || t.genre == "Pop");
    let mood = of(&|t| ["Chill", "Happy"].contains(&moods[&t.path].mood.as_str()));
    let artist = of(&|t| t.artist.trim_start_matches("Artist ").parse::<usize>().unwrap() < 20);
    for (s, part, others) in [(&genre, GENRE, [&mood, &artist]), (&mood, MOOD, [&genre, &artist]), (&artist, ARTIST, [&genre, &mood])] {
        for o in others {
            assert!(s.taste[part] > 1.5 * o.taste[part], "part {part}: {s:?} against {o:?}");
        }
        assert!(s.taste[OWN] >= LEAST_OWN * 0.5 && s.taste[ALBUM] >= 0.0, "{s:?}");
        assert!(s.taste.iter().chain(&s.session).all(|x| (0.0..=MOST).contains(x)), "{s:?}");
    }
    // the same history, the same answer
    assert_eq!(genre, of(&|t| t.genre == "Jazz" || t.genre == "Pop"));
    // and the ranks follow: an unheard song's genre counts more for the first than for the third
    let liked = |s: &Strengths, likes: &dyn Fn(&Track) -> bool| {
        let mut unheard = tracks.clone();
        let mut new = |n: usize, g: &str| {
            unheard.push(Track { path: format!("/new/{n}.flac"), artist: format!("New {n}"), genre: g.into(), duration: 200.0, ..Default::default() });
        };
        new(0, "Jazz");
        new(1, "Metal");
        let plays = history(&tracks, likes);
        let k = Known { tracks: &unheard, plays: &plays, liked: &[], disliked: &[], moods: &moods, strengths: Some(s), ignored: None };
        let r = recommend::taste_scores(&k, NOW);
        r["/new/0.flac"] - r["/new/1.flac"]
    };
    let likes = |t: &Track| t.genre == "Jazz" || t.genre == "Pop";
    assert!(liked(&genre, &likes) > liked(&Strengths::default(), &likes));
}

#[test]
fn little_or_one_sided_history_teaches_nothing() {
    let (tracks, moods) = library();
    let plays = history(&tracks, |t| t.genre == "Jazz");
    assert_eq!(learned(&tracks, &moods, &[]), Strengths::default());
    assert_eq!(learned(&tracks, &moods, &plays[..60]), Strengths::default(), "60 plays");
    let mut all = plays.clone();
    all.iter_mut().for_each(|p| p.seconds = 200.0);
    assert_eq!(learned(&tracks, &moods, &all), Strengths::default(), "never a skip");
    // songs that are no longer in the library, and lengths that are not known
    let gone: Vec<Play> = plays.iter().map(|p| Play { path: format!("/gone{}", p.path), ..p.clone() }).collect();
    assert_eq!(learned(&tracks, &moods, &gone), Strengths::default());
    let odd: Vec<Play> = plays.iter().map(|p| Play { duration: 0.0, ..p.clone() }).collect();
    assert!(learned(&tracks, &moods, &odd).taste.iter().all(|x| x.is_finite()));
}

#[test]
fn suggestions_seen_and_not_played_give_way() {
    // 40 artists the user loves equally, one song of each known: 160 songs to suggest
    let tracks: Vec<Track> = (0..200)
        .map(|n| Track { path: format!("/m/{n:03}.flac"), artist: format!("Artist {}", n / 5), duration: 200.0, ..Default::default() })
        .collect();
    let mut plays: Vec<Play> = (0..40).map(|a| Play { path: tracks[a * 5].path.clone(), started: NOW - 2.0 * DAY + a as f64 * 200.0, seconds: 200.0, duration: 200.0, ..Default::default() }).collect();
    let moods = HashMap::new();
    let mix = |plays: &[Play], ignored: &HashMap<String, u32>, id: &str, at: f64| {
        let k = Known { tracks: &tracks, plays, liked: &[], disliked: &[], moods: &moods, strengths: None, ignored: Some(ignored) };
        recommend::mixes(&k, &When::at(at)).into_iter().find(|m| m.id == id).unwrap().paths
    };
    let first = mix(&plays, &HashMap::new(), "discover", NOW);
    let seen = |days: u32| -> HashMap<String, u32> { first[..10].iter().map(|p| (p.clone(), days)).collect() };
    let left = |days: u32| mix(&plays, &seen(days), "discover", NOW).iter().filter(|p| first[..10].contains(p)).count();
    assert_eq!(left(1), 10, "seen once is not ignored yet");
    assert!(left(3) <= left(2) && left(7) < 6, "{} {} {}", left(2), left(3), left(7));
    assert_eq!(left(7), left(100), "it stops sinking after a week");
    // everything there is was ignored: the mix is as full as before
    let all = tracks.iter().map(|t| (t.path.clone(), 9)).collect();
    assert_eq!(mix(&plays, &all, "discover", NOW).len(), first.len());
    // Rediscover: songs loved and not played for months
    plays = tracks[..60].iter().enumerate().flat_map(|(n, t)| (0..4).map(move |d| Play { path: t.path.clone(), started: NOW - (100 + d) as f64 * DAY + n as f64, seconds: 200.0, duration: 200.0, ..Default::default() })).collect();
    plays.sort_by(|a, b| a.started.total_cmp(&b.started));
    let old = mix(&plays, &HashMap::new(), "rediscover", NOW);
    let ignored = old[..10].iter().map(|p| (p.clone(), 7)).collect();
    let after = mix(&plays, &ignored, "rediscover", NOW);
    assert!(old[..10].iter().filter(|p| after.contains(p)).count() < 10 && after.len() == old.len());
}

#[test]
fn the_library_keeps_what_was_shown() {
    let file = std::env::temp_dir().join(format!("rhr-learn240-{}.sqlite", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let lib = Library::open(Some(&file)).unwrap();
    let (a, b) = ("/m/a.flac".to_string(), "/m/b.flac".to_string());
    // a on three days (twice on one of them), b on the last
    for d in [3.0, 2.0, 2.0, 1.0] {
        lib.add_shown(std::slice::from_ref(&a), NOW - d * DAY);
    }
    lib.add_shown(&[a.clone(), b.clone()], NOW - DAY);
    assert_eq!(lib.ignored(NOW), HashMap::from([(a.clone(), 3), (b.clone(), 1)]));
    // today's count from tomorrow
    lib.add_shown(std::slice::from_ref(&b), NOW);
    assert_eq!(lib.ignored(NOW)[&b], 1);
    assert_eq!(lib.ignored(NOW + DAY)[&b], 2);
    // a renamed song keeps its days, a deleted one's go
    let c = "/m/c.flac".to_string();
    lib.rename_path(&a, &c);
    assert_eq!(lib.ignored(NOW).get(&c), Some(&3));
    lib.forget(std::slice::from_ref(&c));
    assert_eq!(lib.ignored(NOW), HashMap::from([(b.clone(), 1)]));
    // after `SHOWN_DAYS` days it is forgotten
    assert!(lib.ignored(NOW + (SHOWN_DAYS + 1.0) * DAY).is_empty());
    // clearing the play history clears it too
    lib.clear_history();
    assert!(lib.ignored(NOW + DAY).is_empty());
    drop(lib);
    let _ = std::fs::remove_file(&file);
}
