//! 2.9 (issue #13 item 11): For You with the Every Noise at Once genre map: where tags land
//! on the map (`genremap`), New For You weighing a song's genre by where it lies near the
//! genres the user knows, and the Neighbouring Genres mix.

use realhires::genremap;
use realhires::musiclib::Track;
use realhires::recommend;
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

#[test]
fn tags_land_on_the_map() {
    let m = genremap::map();
    assert!(m.genres.len() > 5000, "{} genres", m.genres.len());
    // exact names, whatever the case and punctuation
    for (tag, name) in [("Jazz", "jazz"), ("J-Pop", "j-pop"), ("hip-hop", "hip hop"), ("Drum & Bass", "drum and bass"), ("BEBOP", "bebop")] {
        let p = m.locate(tag).unwrap_or_else(|| panic!("{tag} not found"));
        assert_eq!(p.similarity, 1000, "{tag}");
        assert_eq!(p.genres.len(), 1, "{tag}");
        assert_eq!(m.genres[p.genres[0]].name, name, "{tag}");
    }
    // nothing close enough: off the map
    assert!(m.locate("Qwertyuiop").is_none());
    assert!(m.locate("").is_none());
    assert!(genremap::places("Qwertyuiop").is_empty());
    // a field with two genres has both places, a repeated genre one
    assert_eq!(genremap::places("Jazz; Bebop").len(), 2);
    assert_eq!(genremap::places("Jazz; jazz").len(), 1);
    // the neighbours of jazz on the map are its family, techno is far away
    let jazz = genremap::places("Jazz")[0];
    for near in ["Bebop", "Cool Jazz", "Jazz Piano"] {
        assert!(genremap::nearness(genremap::distance(jazz, genremap::places(near)[0])) > 0, "{near}");
    }
    assert_eq!(genremap::nearness(genremap::distance(jazz, genremap::places("Techno")[0])), 0);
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

#[test]
fn new_for_you_follows_the_map() {
    let (tracks, history, liked, disliked) = library();
    let c = recommend::candidates(&tracks, &history, &liked, &disliked, NOW);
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
    // the exact genre itself ranks first among the jazz family: it is nearest to every known song
    let at = |p: &str| c.discover.iter().position(|x| x == p).unwrap();
    assert!(at("/m/jazz4.flac") < at("/m/piano1.flac"), "{:?}", c.discover);
}

#[test]
fn neighbouring_genres_mix() {
    let (tracks, history, liked, disliked) = library();
    let c = recommend::candidates(&tracks, &history, &liked, &disliked, NOW);
    // the genres next to jazz, without jazz itself, without far genres and without the song
    // the user skipped
    let mut want: Vec<&str> =
        vec!["/m/bebop1.flac", "/m/bebop2.flac", "/m/cool1.flac", "/m/cool2.flac", "/m/piano1.flac", "/m/piano2.flac", "/m/piano3.flac"];
    let mut got: Vec<&str> = c.neighbours.iter().map(String::as_str).collect();
    got.sort();
    want.sort();
    assert_eq!(got, want);
    // the nearer genre first: cool jazz lies nearer to jazz than jazz piano
    let at = |p: &str| c.neighbours.iter().position(|x| x == p).unwrap();
    assert!(at("/m/cool1.flac") < at("/m/piano1.flac"), "{:?}", c.neighbours);
    // the mix is shown with its name and description, before the Daily Mix
    let mixes = recommend::mixes(&tracks, &history, &liked, &disliked, NOW, "2026-12-08");
    let ids: Vec<&str> = mixes.iter().map(|m| m.id).collect();
    let n = ids.iter().position(|i| *i == "neighbours").unwrap_or_else(|| panic!("no Neighbouring Genres in {ids:?}"));
    assert_eq!(mixes[n].name, "Neighbouring Genres");
    assert!(ids[n + 1..].contains(&"daily"), "{ids:?}");
    assert_eq!(mixes[n].paths, c.neighbours);
    // the same answers every time (no hash order leaks into the scores)
    for _ in 0..5 {
        assert_eq!(recommend::candidates(&tracks, &history, &liked, &disliked, NOW), c);
    }
}

#[test]
fn neighbours_need_a_loved_genre_on_the_map() {
    // the user only knows a genre off the map: no neighbours, New For You as before
    let tracks = vec![
        song("/m/q1.flac", "A", "Qwertyuiop"),
        song("/m/q2.flac", "B", "Qwertyuiop"),
        song("/m/b1.flac", "C", "Bebop"),
        song("/m/b2.flac", "D", "Bebop"),
    ];
    let history = plays("/m/q1.flac", 5);
    let c = recommend::candidates(&tracks, &history, &["/m/q1.flac".to_string()], &[], NOW);
    assert!(c.neighbours.is_empty(), "{:?}", c.neighbours);
    assert_eq!(c.discover, vec!["/m/q2.flac".to_string()]);
}
