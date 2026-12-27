//! Songs of the library that go with one song: the queue behind a jacket of a phone's Home
//! (Android 1.15, the user's ask of 2026-12-27: "When pressing 3x3, it should not only play songs
//! on 3x3, it should play songs based on what user clicked on 3x3, like a sudo playlist if you
//! will, curated when pressed").
//!
//! `songs_like()` ranks every song in powers of two, as shuffle does (`taste.rs`):
//! - `LIKE` × how alike the two are: what they are made of (`taste::Session::parts()` of a
//!   session with that song alone: the artist and artists the user plays together with it, genres
//!   near its on the genre map, its mood, tempo, decade and album, each as much as it matters to
//!   this listener), and how they sound (`moodnet::sound()`, `SOUND`), which also finds songs
//!   for one without tags,
//! - what the user thinks of the song, less how recently it was played (`Weigher::leaning()`).
//!
//! The best `POOL` × `SIZE` are the pool, and `SIZE` of them are drawn, the likelier the higher
//! their rank: every tap gives another list, and the closest songs tend to come first.  At most
//! `PER_ARTIST` songs are by one artist while there are others, two songs of an artist are apart,
//! and a song comes once, whatever its versions are called.

use std::collections::{HashMap, HashSet};

use crate::lyrics::normalize_name;
use crate::moods::{alike, Mood};
use crate::musiclib::Track;
use crate::taste::{luck, spread, Weigher};

/// The songs that follow, about three hours of music.
pub const SIZE: usize = 50;
pub const PER_ARTIST: usize = 5;
/// The list is drawn from this many times its songs.
const POOL: usize = 3;
/// How much being alike counts beside what the user thinks of a song (`taste::TASTE`, 3): a song
/// that has nothing in common with the chosen one is not made up for by being loved.  High
/// enough that in a library with few songs of a genre they come first, before the many others
/// that fill the list.
const LIKE: f64 = 20.0;
/// How much sounding alike counts beside the parts of a session, which add up to 1.
const SOUND: f64 = 0.5;

/// The songs of `songs` that go with `song`, in the order to play them (without `song` itself);
/// `w.session` is of that song alone (`taste::Session::new()`), `seed` is this tap's draw.
pub fn songs_like(song: &Track, songs: &[&Track], w: &Weigher, moods: &HashMap<String, Mood>, seed: u64) -> Vec<String> {
    let sound = moods.get(&song.path).map(|m| m.sound.as_slice()).unwrap_or_default();
    let rank = |t: &Track| {
        // (a session of one song gives each part half of its weight)
        let made_of = 2.0 * w.fit(&t.path);
        let sounds = moods.get(&t.path).map_or(0.0, |m| if m.sound.len() == sound.len() { alike(&m.sound, sound).max(0.0) } else { 0.0 });
        LIKE * (made_of + SOUND * sounds) + w.leaning(&t.path)
    };
    let mut ranked: Vec<(f64, &Track)> = songs.iter().filter(|t| t.path != song.path).map(|t| (rank(t), *t)).collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));

    // the pool: each song once ("Blue" and "Blue (Remastered)" are one)
    let name = |t: &Track| (w.artist(&t.path), if t.title.is_empty() { t.path.clone() } else { normalize_name(&t.title) });
    let mut there: HashSet<(Option<u32>, String)> = HashSet::from([name(song)]);
    let mut pool: Vec<(f64, &str)> = vec![];
    let mut spare: Vec<&str> = vec![]; // refused for their artist only
    let mut of_artist = Limit::new(2 * PER_ARTIST);
    for (rank, t) in &ranked {
        if pool.len() >= POOL * SIZE {
            break;
        }
        // (enough of an artist's songs are known by then: no need to look at their names)
        if (spare.len() >= SIZE && of_artist.is_full(w.artist(&t.path))) || !there.insert(name(t)) {
            continue;
        }
        if of_artist.takes(w.artist(&t.path)) {
            pool.push((*rank, &t.path));
        } else {
            spare.push(&t.path);
        }
    }

    // the draw
    let best = pool.first().map_or(0.0, |p| p.0);
    for p in &mut pool {
        p.0 = luck(seed, p.1) * (best - p.0).exp2();
    }
    pool.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    let mut of_artist = Limit::new(PER_ARTIST);
    let (mut list, more): (Vec<&str>, Vec<&str>) = pool.into_iter().map(|p| p.1).partition(|p| of_artist.takes(w.artist(p)));
    // a library of few artists fills the list with more of theirs
    list.extend(more.into_iter().chain(spare));
    list.truncate(SIZE);
    let artists: Vec<Option<u32>> = list.iter().map(|p| w.artist(p)).collect();
    spread(&artists, &[w.artist(&song.path)]).into_iter().map(|i| list[i].to_string()).collect()
}

/// At most so many songs of an artist (songs without one are not limited).
struct Limit {
    most: usize,
    count: HashMap<u32, usize>,
}

impl Limit {
    fn new(most: usize) -> Limit {
        Limit { most, count: HashMap::new() }
    }

    fn is_full(&self, artist: Option<u32>) -> bool {
        artist.is_some_and(|a| self.count.get(&a).is_some_and(|n| *n >= self.most))
    }

    fn takes(&mut self, artist: Option<u32>) -> bool {
        if self.is_full(artist) {
            return false;
        }
        if let Some(a) = artist {
            *self.count.entry(a).or_insert(0) += 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taste::{Session, Together, Traits};
    use std::sync::Arc;

    fn track(n: usize, artist: &str, genre: &str, year: &str) -> Track {
        Track { path: format!("/m/{artist}/{n:04}.flac"), title: format!("{artist} {n}"), artist: artist.into(), album: format!("{artist} {}", n % 3), genre: genre.into(), year: year.into(), ..Default::default() }
    }

    fn sounding(degrees: f64) -> Mood {
        let (y, x) = degrees.to_radians().sin_cos();
        Mood { sound: vec![(127.0 * x).round() as i8, (127.0 * y).round() as i8], ..Default::default() }
    }

    struct Library {
        tracks: Vec<Track>,
        moods: HashMap<String, Mood>,
        taste: HashMap<String, f64>,
        last_played: HashMap<String, f64>,
    }

    impl Library {
        fn like(&self, song: &Track, seed: u64) -> Vec<String> {
            let traits = Arc::new(Traits::new(&self.tracks, &self.moods, &HashSet::new()));
            let session = Session::new(&traits, &Together::default(), &[(song.path.clone(), 1.0)]);
            let w = Weigher { traits, taste: Arc::new(self.taste.clone()), last_played: Arc::new(self.last_played.clone()), session, now: 1e9, ..Default::default() };
            songs_like(song, &self.tracks.iter().collect::<Vec<_>>(), &w, &self.moods, seed)
        }

        fn genre(&self, path: &str) -> &str {
            &self.tracks.iter().find(|t| t.path == path).unwrap().genre
        }
    }

    /// 2,000 songs: 5 genres far from each other on the map, 20 artists each with 20 songs.
    fn library() -> Library {
        let mut tracks = vec![];
        for (g, genre) in ["jazz", "techno", "death metal", "j-pop", "classical"].iter().enumerate() {
            for a in 0..20 {
                tracks.extend((0..20).map(|n| track(n, &format!("{genre} {a}"), genre, ["1975", "1988", "1999", "2011", "2023"][(g + a) % 5])));
            }
        }
        Library { tracks, moods: HashMap::new(), taste: HashMap::new(), last_played: HashMap::new() }
    }

    #[test]
    fn a_song_brings_songs_like_it_from_the_whole_library() {
        let mut lib = library();
        for start in [5, 405, 1605] {
            let song = lib.tracks[start].clone();
            let list = lib.like(&song, 7);
            assert_eq!((list.len(), list.iter().collect::<HashSet<_>>().len()), (SIZE, SIZE));
            assert!(!list.contains(&song.path));
            assert!(list.iter().all(|p| lib.genre(p) == song.genre), "{}: {list:?}", song.genre);
            let artist = |p: &String| p.split('/').nth(2).unwrap().to_string();
            let mut count: HashMap<String, usize> = HashMap::new();
            list.iter().for_each(|p| *count.entry(artist(p)).or_default() += 1);
            assert!(count.values().all(|n| *n <= PER_ARTIST), "{count:?}");
            assert!(count.contains_key(&song.artist) && count.len() >= 10, "its own artist among many: {count:?}");
            assert!(artist(&list[0]) != song.artist && list.windows(2).all(|w| artist(&w[0]) != artist(&w[1])), "an artist's songs are apart");
        }
        // every tap draws another list, and the same draw is the same list
        let song = lib.tracks[5].clone();
        let (a, b) = (lib.like(&song, 1), lib.like(&song, 2));
        assert_eq!(a, lib.like(&song, 1));
        let both = a.iter().filter(|p| b.contains(p)).count();
        assert!((5..45).contains(&both), "{both} songs in both");

        // what the user thinks counts, but does not bring in what has nothing to do with the song
        let (loved, hated, elsewhere) = (lib.tracks[150].path.clone(), lib.tracks[151].path.clone(), lib.tracks[500].path.clone());
        lib.taste = HashMap::from([(loved.clone(), 8.0), (hated.clone(), -8.0), (elsewhere.clone(), 8.0)]);
        lib.last_played = HashMap::from([(lib.tracks[152].path.clone(), 1e9 - 60.0)]);
        let times = |path: &str| (0..40).filter(|seed| lib.like(&song, *seed).iter().any(|p| p == path)).count();
        let (l, h, just, e) = (times(&loved), times(&hated), times(&lib.tracks[152].path), times(&elsewhere));
        assert!(l > 25 && h < l / 3 && just < l / 3 && e == 0, "loved {l}, hated {h}, played just now {just}, loved and unlike {e} of 40");
    }

    #[test]
    fn the_few_songs_of_a_genre_come_first() {
        let mut lib = library();
        lib.tracks.retain(|t| t.path.ends_with("0.flac") || t.path.ends_with("7.flac")); // 80 of 400 each
        lib.tracks.retain(|t| t.genre != "jazz" || !t.artist.ends_with('1')); // jazz: 72 songs
        let song = lib.tracks[0].clone();
        let mut of = [0; 5];
        for seed in 0..20 {
            for (i, p) in lib.like(&song, seed).iter().enumerate() {
                of[i / 10] += (lib.genre(p) == song.genre) as usize;
            }
        }
        assert!(of[0] > 185 && of[1] > 180 && of[4] > 100, "jazz among each ten songs of 20 lists: {of:?}");
    }

    #[test]
    fn songs_without_tags_go_by_their_sound() {
        let mut lib = Library { tracks: vec![], moods: HashMap::new(), taste: HashMap::new(), last_played: HashMap::new() };
        for n in 0..900 {
            let t = Track { path: format!("/m/{n:04}.flac"), ..Default::default() };
            lib.moods.insert(t.path.clone(), sounding(n as f64 / 10.0)); // 0 to 90 degrees apart
            lib.tracks.push(t);
        }
        let list = lib.like(&lib.tracks[0].clone(), 3);
        assert_eq!(list.len(), SIZE);
        assert!(list.iter().all(|p| p[3..7].parse::<usize>().unwrap() <= POOL * SIZE), "{list:?}");
        // a song that was not analysed has nothing to go by, and still brings a list
        lib.moods.remove("/m/0000.flac");
        assert_eq!(lib.like(&lib.tracks[0].clone(), 3).len(), SIZE);
    }

    #[test]
    fn small_libraries_and_versions_of_a_song() {
        let named = |n: usize, title: &str| Track { title: title.into(), ..track(n, "Band", "rock", "1999") };
        let mut lib = Library { tracks: vec![named(0, "Blue"), named(1, "Blue (Remastered 2011)"), named(2, "Red"), named(3, "Red [Remaster]"), named(4, "Green")], moods: HashMap::new(), taste: HashMap::new(), last_played: HashMap::new() };
        let mut list = lib.like(&lib.tracks[0].clone(), 1);
        list.sort();
        // (of the two Reds the one of its own album)
        assert_eq!(list, ["/m/Band/0003.flac", "/m/Band/0004.flac"], "each song once, and not the chosen one again");
        // one artist only: more of theirs than the limit
        lib.tracks = (0..80).map(|n| track(n, "Band", "rock", "1999")).collect();
        assert_eq!(lib.like(&lib.tracks[0].clone(), 1).len(), SIZE);
        lib.tracks.truncate(1);
        assert!(lib.like(&lib.tracks[0].clone(), 1).is_empty());
    }
}
