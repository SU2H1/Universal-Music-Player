//! 2.9 (issue #13 item 11): playlists with the Every Noise at Once genre map: where tags land
//! on the map (`genremap`), New For You weighing a song's genre by where it lies near the
//! genres the user knows, and the order of the Moods pages (`taste_scores()`, `taste_order()`).

use realhires::genremap;
use realhires::musiclib::Track;
use realhires::recommend::{self, Candidates, Known};
use realhires::stats::Play;

const NOW: f64 = 1_764_000_000.0;
const DAY: f64 = 86_400.0;

fn song(path: &str, artist: &str, genre: &str) -> Track {
    Track {
        path: path.into(),
        title: path.into(),
        artist: artist.into(),
        album: format!("{artist} album"),
        genre: genre.into(),
        duration: 200.0,
        ..Default::default()
    }
}

/// `times` whole plays of `path`, one a day before now.
fn plays(path: &str, times: usize) -> Vec<Play> {
    (0..times)
        .map(|i| Play { path: path.into(), started: NOW - (times - i) as f64 * DAY, seconds: 200.0, duration: 200.0, ..Default::default() })
        .collect()
}

/// A skip: 5 seconds of a 200-second song.
fn skip(path: &str, when: f64) -> Play {
    Play { path: path.into(), started: when, seconds: 5.0, duration: 200.0, ..Default::default() }
}

/// The user's own map in a temp folder (none there: the bundled map as it is).
fn setup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = std::env::temp_dir().join(format!("genremap29-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var(genremap::ENV, dir.join("genremap.json"));
        genremap::reload();
    });
}

#[test]
fn genres_are_on_the_map_by_their_exact_names_only() {
    setup();
    let m = genremap::map();
    assert_eq!(m.genres.len(), 6291);
    // exact names, whatever the case and the spaces around "&" and "/"
    for (tag, name) in [("Jazz", "jazz"), ("J-Pop", "j-pop"), ("R & B", "r&b"), ("Drum and Bass", "drum and bass"), ("BEBOP", "bebop")] {
        assert_eq!(m.find(tag).map(|g| g.name.as_str()), Some(name), "{tag}");
        assert!(genremap::on_map(tag), "{tag}");
    }
    // nothing is matched by likeness (the user's choice): these are off the map
    for tag in ["Hip-Hop", "Electronic", "Drum & Bass", "Qwertyuiop", "Hip-Hop/Rap", ""] {
        assert!(!genremap::on_map(tag) && genremap::places(tag).is_empty(), "{tag}");
    }
    // 2.9.1: a genre kept whole that joins genres of the map, each by its exact name, is at
    // each of their places (the user: "hip hop/rap has warning label")
    for (tag, parts) in [("Hip Hop/Rap", ["hip hop", "rap"]), ("R&B/Soul", ["r&b", "soul"]), ("pop/rock", ["pop", "rock"])] {
        assert!(genremap::on_map(tag), "{tag}");
        let want: Vec<(i64, i64)> = parts.iter().map(|g| m.find(g).map(|g| (g.left, g.top)).unwrap()).collect();
        assert_eq!(genremap::places(tag), want, "{tag}");
    }
    // a field with two genres has both places, a repeated genre one, a genre off the map none
    assert_eq!(genremap::places("Jazz; Bebop").len(), 2);
    assert_eq!(genremap::places("Jazz, Bebop, Qwertyuiop").len(), 2);
    assert_eq!(genremap::places("Jazz; jazz").len(), 1);
    // "/" and "&" cut only where a part is a known genre (1d): with Jazz and Bebop known
    let known = realhires::musiclib::known_genres_in(["Jazz", "Bebop", "Jazz/Bebop"]);
    assert_eq!(genremap::places_with("Jazz/Bebop", &known).len(), 2);
    // kept whole (not a map name), but each of its parts is on the map, so it stands at
    // both places (2.9.1, as Hip Hop/Rap does)
    assert_eq!(genremap::places("Jazz/Bebop"), genremap::places_with("Jazz/Bebop", &known));
    // the neighbours of jazz on the map are its family, techno is far away
    let jazz = genremap::places("Jazz")[0];
    for near in ["Bebop", "Cool Jazz", "Jazz Piano"] {
        assert!(genremap::near(&[jazz], &genremap::places(near)), "{near}");
    }
    assert!(!genremap::near(&[jazz], &genremap::places("Techno")));
    // typing help: suggestions and "did you mean"
    assert_eq!(m.suggest("cool j", 3), ["cool jazz"]);
    assert_eq!(m.did_you_mean("Cool Jaz"), Some("cool jazz"));
    // the source is credited
    assert!(genremap::CREDIT.contains("Every Noise at Once") && genremap::CREDIT.contains("Glenn McDonald"));
}

/// The user loves three jazz songs and skips a metal one; the library also has bebop, cool
/// jazz and jazz piano (near jazz on the map), techno (far away), an unplayed jazz song and a
/// genre that is not on the map but that the user knows.
fn library() -> (Vec<Track>, Vec<Play>, Vec<String>, Vec<String>) {
    let tracks = vec![
        song("/m/jazz1.flac", "Alpha", "Jazz"),
        song("/m/jazz2.flac", "Beta", "Jazz"),
        song("/m/jazz3.flac", "Gamma", "Jazz"),
        song("/m/jazz4.flac", "Delta", "Jazz"),
        song("/m/bebop1.flac", "Epsilon", "Bebop"),
        song("/m/bebop2.flac", "Zeta", "Bebop"),
        song("/m/cool1.flac", "Eta", "Cool Jazz"),
        song("/m/cool2.flac", "Theta", "Cool Jazz"),
        song("/m/piano1.flac", "Iota", "Jazz Piano"),
        song("/m/piano2.flac", "Kappa", "Jazz Piano"),
        song("/m/piano3.flac", "Lambda", "Jazz Piano"),
        song("/m/techno1.flac", "Mu", "Techno"),
        song("/m/techno2.flac", "Nu", "Techno"),
        song("/m/metal1.flac", "Xi", "Metal"),
        song("/m/metal2.flac", "Omicron", "Metal"),
        song("/m/qwerty1.flac", "Pi", "Qwertyuiop"),
        song("/m/qwerty2.flac", "Rho", "Qwertyuiop"),
        song("/m/skipped.flac", "Sigma", "Bebop"),
    ];
    let mut history = vec![];
    for p in ["/m/jazz1.flac", "/m/jazz2.flac", "/m/jazz3.flac", "/m/qwerty1.flac"] {
        history.extend(plays(p, 4));
    }
    history.push(skip("/m/metal1.flac", NOW - 3.0 * DAY));
    history.push(skip("/m/metal1.flac", NOW - 2.0 * DAY));
    history.push(skip("/m/skipped.flac", NOW - 2.0 * DAY));
    history.push(skip("/m/skipped.flac", NOW - DAY));
    history.sort_by(|a, b| a.started.total_cmp(&b.started));
    let liked = vec!["/m/jazz1.flac".to_string(), "/m/qwerty1.flac".to_string()];
    (tracks, history, liked, vec![])
}

fn known<'a>(tracks: &'a [Track], plays: &'a [Play], liked: &'a [String], disliked: &'a [String]) -> Known<'a> {
    static NONE: std::sync::OnceLock<std::collections::HashMap<String, realhires::moods::Mood>> = std::sync::OnceLock::new();
    Known { tracks, plays, liked, disliked, moods: NONE.get_or_init(Default::default), strengths: None, ignored: None }
}

fn candidates(tracks: &[Track], plays: &[Play], liked: &[String], disliked: &[String]) -> Candidates {
    recommend::candidates(&known(tracks, plays, liked, disliked), NOW, "2025-11-24")
}

#[test]
fn new_for_you_follows_the_map() {
    setup();
    let (tracks, history, liked, disliked) = library();
    let c = candidates(&tracks, &history, &liked, &disliked);
    let has = |list: &[String], p: &str| list.iter().any(|x| x == p);
    // songs of the genres next to jazz count as close to what the user likes, although no
    // song of exactly their genre was ever played
    for p in ["/m/bebop1.flac", "/m/bebop2.flac", "/m/cool1.flac", "/m/cool2.flac", "/m/piano1.flac", "/m/jazz4.flac"] {
        assert!(has(&c.discover, p), "{p} not in New For You: {:?}", c.discover);
    }
    // far away on the map, by unknown artists: nothing says the user would like them
    for p in ["/m/techno1.flac", "/m/techno2.flac", "/m/metal2.flac", "/m/skipped.flac"] {
        assert!(!has(&c.discover, p), "{p} in New For You: {:?}", c.discover);
    }
    // a genre that is not on the map still counts by its exact name, as before 2.9
    assert!(has(&c.discover, "/m/qwerty2.flac"), "{:?}", c.discover);
    // since 2.39 the order is drawn every week (how the genres rank without the draw:
    // moods_put_the_nearby_genres_first), but which songs may be in it does not depend on it
    let sorted = |c: &Candidates| c.discover.iter().cloned().collect::<std::collections::BTreeSet<_>>();
    for week in ["2025-12-01", "2025-12-08", "2025-12-15"] {
        let w = recommend::candidates(&known(&tracks, &history, &liked, &disliked), NOW, week);
        assert_ne!(w.discover, c.discover, "{week}");
        assert_eq!(sorted(&w), sorted(&c), "{week}");
    }
}

#[test]
fn moods_put_the_nearby_genres_first() {
    setup();
    let (tracks, history, liked, _) = library();
    // the user also dislikes a metal song
    let disliked = vec!["/m/metal1.flac".to_string()];
    let scores = recommend::taste_scores(&known(&tracks, &history, &liked, &disliked), NOW);
    assert_eq!(scores.len(), tracks.len());
    let s = |p: &str| recommend::key(scores[p]);
    // the genre the user loves and its neighbours score above 0, the loved genre itself most
    assert!(s("/m/jazz4.flac") > s("/m/cool1.flac") && s("/m/cool1.flac") > 0, "{scores:?}");
    assert!(s("/m/cool1.flac") > s("/m/piano1.flac") && s("/m/piano1.flac") > 0, "nearer first: {scores:?}");
    // far away: 0; off the map: by its exact name (2.39, as New For You; the user loves
    // qwerty1); near the disliked metal song: below 0
    assert_eq!(s("/m/techno1.flac"), 0);
    assert!(s("/m/qwerty2.flac") > 0, "{scores:?}");
    assert!(s("/m/metal2.flac") < 0, "{scores:?}");
    // a mood's songs (here in title order) with the nearby genres first, the rest as they were
    let mood: Vec<String> =
        ["/m/metal2.flac", "/m/piano2.flac", "/m/qwerty2.flac", "/m/techno1.flac", "/m/cool2.flac", "/m/jazz4.flac"].map(String::from).to_vec();
    let got = recommend::taste_order(&mood, &scores);
    assert_eq!(got, ["/m/jazz4.flac", "/m/cool2.flac", "/m/qwerty2.flac", "/m/piano2.flac", "/m/techno1.flac", "/m/metal2.flac"]);
    // nothing known yet: the order stays
    let none = recommend::taste_scores(&known(&tracks, &[], &[], &[]), NOW);
    assert_eq!(recommend::taste_order(&mood, &none), mood);
}

#[test]
fn a_genre_off_the_map_counts_by_its_exact_name() {
    setup();
    // the user only knows a genre off the map: New For You as before 2.9
    let tracks = vec![
        song("/m/q1.flac", "A", "Qwertyuiop"),
        song("/m/q2.flac", "B", "Qwertyuiop"),
        song("/m/b1.flac", "C", "Bebop"),
        song("/m/b2.flac", "D", "Bebop"),
    ];
    let history = plays("/m/q1.flac", 5);
    let c = candidates(&tracks, &history, &["/m/q1.flac".to_string()], &[]);
    assert_eq!(c.discover, vec!["/m/q2.flac".to_string()]);
}
