//! 2.11 (issue #13 item 16, the Mainstream layout; the user's themes of 2026-12-09): what the
//! icon rail lists, and the Library page's chips.
//!
//! The rail shows, under its icons and its + button, the pinned albums, artists, album
//! artists and playlists (2.10's pins, in the order they were pinned, across kinds), then
//! the most played of them, most first, up to `RAIL_MAX` covers in all.  A playlist's plays
//! are the counted plays of its songs (the history keeps no play context).  The chips choose
//! what the Library page shows: All, Music, Albums, Artists, Audiobook (the user's words, in
//! this order); an audiobook is a song whose genre is Audiobook or Spoken Word, or an `.m4b`
//! file (the user's answer of 2026-12-03).

use crate::paths::extension;
use crate::pyunicode::casefold;

/// The kinds the rail lists, in the order equal play counts are listed.
pub const RAIL_KINDS: [&str; 4] = ["playlist", "album", "artist", "album_artist"];
/// At most this many covers (the pinned ones always show, even past it).
pub const RAIL_MAX: usize = 20;

/// The Library page's chips: (key, English name).
pub const CHIPS: [(&str, &str); 5] = [("all", "All"), ("music", "Music"), ("albums", "Albums"), ("artists", "Artists"), ("audiobook", "Audiobook")];

/// The genres that make a song an audiobook (compared case-insensitively, exact names only).
pub const AUDIOBOOK_GENRES: [&str; 2] = ["Audiobook", "Spoken Word"];

/// The rail's covers: (kind, key, pinned).  `pins` are 2.10's pins in their order (only the
/// kinds of `RAIL_KINDS` are taken); `played` are (kind, key, counted plays).  The pinned
/// come first, then the most played that are not pinned (more than 0 plays, most first;
/// ties in `RAIL_KINDS`' order, then by key), so that there are `RAIL_MAX` in all.
pub fn rail_items(pins: &[(String, String)], played: &[(String, String, i64)]) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = vec![];
    for (kind, key) in pins {
        if RAIL_KINDS.contains(&kind.as_str()) && !key.is_empty() && !out.iter().any(|(k, x, _)| k == kind && x == key) {
            out.push((kind.clone(), key.clone(), true));
        }
    }
    let rank = |kind: &str| RAIL_KINDS.iter().position(|k| *k == kind).unwrap_or(RAIL_KINDS.len());
    let mut most: Vec<&(String, String, i64)> = played
        .iter()
        .filter(|(kind, key, n)| *n > 0 && !key.is_empty() && RAIL_KINDS.contains(&kind.as_str()))
        .filter(|(kind, key, _)| !out.iter().any(|(k, x, _)| k == kind && x == key))
        .collect();
    most.sort_by(|a, b| b.2.cmp(&a.2).then(rank(&a.0).cmp(&rank(&b.0))).then(a.1.cmp(&b.1)));
    most.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let room = RAIL_MAX.saturating_sub(out.len());
    out.extend(most.into_iter().take(room).map(|(k, x, _)| (k.clone(), x.clone(), false)));
    out
}

/// Whether a song is an audiobook: an `.m4b` file, or one of its genres (`genres`, as the
/// library splits its genre field) is Audiobook or Spoken Word.
pub fn is_audiobook(path: &str, genres: &[String]) -> bool {
    if extension(&crate::paths::file_name(path)).eq_ignore_ascii_case(".m4b") {
        return true;
    }
    genres.iter().any(|g| {
        let g = casefold(g.trim());
        AUDIOBOOK_GENRES.iter().any(|a| casefold(a) == g)
    })
}

/// Whether a chip key is one of `CHIPS` ("all" for anything else).
pub fn clean_chip(key: &str) -> &'static str {
    CHIPS.iter().find(|(k, _)| *k == key).map(|(k, _)| *k).unwrap_or("all")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    #[test]
    fn pinned_first_then_most_played_up_to_twenty() {
        let pins = vec![s("album", "b"), s("song", "/x.flac"), s("playlist", "p1"), s("album", "b")];
        let mut played = vec![
            ("artist".to_string(), "zed".to_string(), 5),
            ("album".to_string(), "a".to_string(), 9),
            ("album".to_string(), "b".to_string(), 50), // pinned: listed once, as pinned
            ("playlist".to_string(), "p2".to_string(), 5),
            ("album".to_string(), "never".to_string(), 0),
        ];
        let items = rail_items(&pins, &played);
        let keys: Vec<(&str, &str, bool)> = items.iter().map(|(k, x, p)| (k.as_str(), x.as_str(), *p)).collect();
        assert_eq!(
            keys,
            [("album", "b", true), ("playlist", "p1", true), ("album", "a", false), ("playlist", "p2", false), ("artist", "zed", false)],
            "songs are not on the rail, ties go playlist, album, artist, and nothing unplayed"
        );
        for i in 0..40 {
            played.push(("album".to_string(), format!("k{i:02}"), 100 + i));
        }
        let items = rail_items(&pins, &played);
        assert_eq!(items.len(), RAIL_MAX);
        assert_eq!(items[2].1, "k39", "the most played first after the pins");
        // pins are never cut
        let many: Vec<(String, String)> = (0..25).map(|i| s("artist", &format!("p{i}"))).collect();
        assert_eq!(rail_items(&many, &played).len(), 25);
    }

    #[test]
    fn audiobooks_by_genre_or_m4b() {
        assert!(is_audiobook("/b/Story.m4b", &[]));
        assert!(is_audiobook("/b/Story.M4B", &["Fiction".into()]));
        assert!(is_audiobook("/b/1.mp3", &["spoken word".into()]));
        assert!(is_audiobook("/b/1.mp3", &["Rock".into(), " Audiobook ".into()]));
        assert!(!is_audiobook("/b/1.mp3", &["Audiobooks and more".into()]), "exact names only");
        assert!(!is_audiobook("/b/1.m4a", &["Pop".into()]));
        assert_eq!(clean_chip("albums"), "albums");
        assert_eq!(clean_chip("podcasts"), "all");
    }
}
