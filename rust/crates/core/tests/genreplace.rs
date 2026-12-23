//! A library genre the genre map does not have is shown where its songs sound like it belongs,
//! and stays off the map for everything else (the user's asks of 2026-12-23).

use realhires::genremap;
use realhires::genreplace::place;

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
    assert!((auto[1].top - auto[2].top).abs() >= 20, "one name is not drawn over the other: {auto:?}");

    // ---- shown, but no genre of the map: marked, never suggested, not in the mixes
    let before = (genremap::generation(), genremap::user_generation());
    genremap::set_auto(auto.clone());
    assert!(genremap::generation() > before.0 && genremap::user_generation() == before.1);
    let map = genremap::map();
    let at = map.shown_at("KURABU");
    assert_eq!(at.len(), 1);
    let g = &map.genres[at[0]];
    assert!(g.auto && (g.left, g.top) == (auto[0].left, auto[0].top));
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
    assert!(genremap::on_map("Kurabu") && !map.genres[map.shown_at("Kurabu")[0]].auto);
    assert_eq!(map.genres[map.shown_at("Orugan")[0]].name, "jazz");
    let again = place(&genres);
    assert_eq!(again.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Orugan 2"]);
    let _ = std::fs::remove_dir_all(&dir);
}
