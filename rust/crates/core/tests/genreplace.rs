//! A library genre the genre map does not have is shown where its songs sound like it belongs,
//! and stays off the map for everything else (the user's asks of 2026-12-23).

use realhires::genremap;
use realhires::genreplace::{free_places, place};

/// The sound of a genre of heard.tsv.
fn sound(genre: &str) -> Vec<i8> {
    let all = include_str!("../../../../assets/genremap/heard.tsv");
    let line = all.lines().find(|l| l.split('\t').next() == Some(genre)).unwrap();
    let hex = line.split('\t').nth(2).unwrap();
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap() as i8).collect()
}

#[test]
fn genres_off_the_map_are_placed_by_their_songs() {
    let dir = std::env::temp_dir().join(format!("rhr-genreplace-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var(genremap::ENV, dir.join("genremap.json"));
    genremap::reload();
    let (techno, classical) = (sound("techno"), sound("classical"));
    let genres = vec![
        ("Jazz", vec![]),
        ("Kurabu", vec![&techno[..]; 12]),
        ("Orugan", vec![&classical[..]; 12]),
        ("Orugan 2", vec![&classical[..]]),
        ("Unheard", vec![]),
        ("Hip Hop/Rap", vec![&techno[..]]),
    ];
    let auto = place(&genres);
    let names: Vec<&str> = auto.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Kurabu", "Orugan", "Orugan 2"], "those the map has not, with an analysed song");
    assert_eq!(auto, place(&genres), "the same songs, the same places");
    // techno lies near the top of the map, classical near its bottom
    assert!(auto[0].top + 6000 < auto[1].top, "{auto:?}");

    // ---- shown, but no genre of the map: marked, never suggested, not in the mixes
    let before = (genremap::generation(), genremap::user_generation());
    genremap::set_auto(auto.clone());
    assert!(genremap::generation() > before.0 && genremap::user_generation() == before.1);
    let map = genremap::map();
    let at = map.shown_at("KURABU");
    assert_eq!(at.len(), 1);
    let g = &map.genres[at[0]];
    assert!(g.auto && (g.left, g.top) == (auto[0].left, auto[0].top));
    no_name_covers_another(&map);
    assert_eq!(map.find("kurabu").map(|g| g.name.as_str()), Some("Kurabu"), "the page's search finds it");
    assert!(!genremap::on_map("Kurabu") && map.positions_of("Kurabu").is_empty() && genremap::places("Kurabu").is_empty());
    assert!(!map.suggest("kurab", 5).contains(&"Kurabu"));
    assert_eq!(map.did_you_mean("Kurabo"), None);
    genremap::set_auto(auto);
    assert_eq!(genremap::generation(), before.0 + 1, "nothing changed");

    // ---- the user's own place wins, and is a reference from then on
    let mut user = genremap::user_map();
    user.add("Kurabu", 100, 22000).unwrap();
    user.include("jazz", "Orugan").unwrap();
    genremap::set_user_map(user).unwrap();
    let map = genremap::map();
    no_name_covers_another(&map);
    assert!(genremap::on_map("Kurabu") && !map.genres[map.shown_at("Kurabu")[0]].auto);
    assert_eq!(map.genres[map.shown_at("Orugan")[0]].name, "jazz");
    let again = place(&genres);
    assert_eq!(again.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Orugan 2"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// About how much room the Song Map gives a name: its sign, and seven pixels a letter.
fn room(g: &genremap::Genre) -> (f64, f64) {
    (if g.auto { 20.0 } else { 0.0 }, 7.0 * g.name.chars().count() as f64)
}

/// The names the map did not come with stand free of every other one, near their own places;
/// how far the farthest was moved.
fn no_name_covers_another(map: &genremap::GenreMap) -> i64 {
    let moved = free_places(map, room);
    let at = |i: usize| moved.get(&i).copied().unwrap_or((map.genres[i].left, map.genres[i].top));
    let own = |g: &genremap::Genre| !g.auto && !g.added && g.original.is_none();
    for (i, g) in map.genres.iter().enumerate().filter(|(_, g)| !own(g)) {
        let ((left, top), (before, width)) = (at(i), room(g));
        assert!(left as f64 >= before && (0..=genremap::WIDTH).contains(&left) && (0..=genremap::HEIGHT).contains(&top), "{} at {left}, {top}", g.name);
        for (j, o) in map.genres.iter().enumerate().filter(|&(j, _)| j != i) {
            let ((l, t), (b, w)) = (at(j), room(o));
            let beside = left as f64 + width <= l as f64 - b || l as f64 + w <= left as f64 - before;
            assert!(beside || (top - t).abs() >= 12, "{} at {left}, {top} covers {} at {l}, {t}", g.name, o.name);
        }
    }
    assert!(moved.keys().all(|&i| !own(&map.genres[i])), "the map's own names stay");
    moved.iter().map(|(&i, &p)| genremap::distance(p, (map.genres[i].left, map.genres[i].top))).max().unwrap_or(0)
}

#[test]
fn names_the_map_did_not_come_with_find_a_free_place() {
    let base = genremap::parse(include_str!("../../../../assets/genremap/everynoise.tsv"));
    let mut user = genremap::UserMap::default();
    // over a name of the map, in its emptiest corner, and at its right edge
    let (jazz_left, jazz_top) = genremap::bundled_place("jazz").unwrap();
    user.add("My Own Jazz", jazz_left, jazz_top).unwrap();
    user.add("Alone", 700, genremap::HEIGHT).unwrap();
    user.add("At the Very Edge of the Whole Map of Genres", genremap::WIDTH, 9000).unwrap();
    user.rename("hip hop", "Hip-Hop, Rap and Everything Like It").unwrap();
    let mut map = genremap::GenreMap::build(&base, &user);
    // many genres of the same few songs, in the thick of the map
    let (left, top) = genremap::bundled_place("indie pop rap").unwrap();
    for n in 0..200 {
        let g = genremap::Genre { name: format!("Post-Modern Pop {n}"), left: left + n % 3, top, auto: true, ..base[0].clone() };
        map.genres.push(g);
    }
    let far = no_name_covers_another(&map);
    assert!(far > 0 && far < 1500, "{far} pixels away");
    let moved = free_places(&map, room);
    assert!(!moved.contains_key(&map.position("Alone").unwrap()), "a name with room stays where it was put");
    let near = |name: &str, within: i64| {
        let i = map.position(name).unwrap();
        let d = moved.get(&i).map_or(0, |&p| genremap::distance(p, (map.genres[i].left, map.genres[i].top)));
        assert!(d < within, "{name} was moved {d} pixels");
    };
    near("My Own Jazz", 150);
    near("Hip-Hop, Rap and Everything Like It", 300);
    assert_eq!(moved, free_places(&map, room), "the same map, the same places");
}
