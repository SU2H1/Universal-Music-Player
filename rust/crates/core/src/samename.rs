//! 2.61 (the user's ask of 2026-12-27, "Same name but different artist, how to fix?"): two
//! artists with the same name kept apart, without changing a tag.
//!
//! The tags of a song only say "Eve", whichever Eve it is.  The user says which albums are by
//! the other one and what the app calls them ("Eve (2)", "Eve (rapper)"): a `SameName`.  An
//! album names one person by a name, so the choice is made per album, by its key
//! (`playqueue::Song::album_key()`, which moved and renamed files keep).
//!
//! From then on the two have a page each on Artists, Album Artists and Composers
//! (`musiclib::artists()` and the others), a photo and a description each (`webinfo.rs`), and
//! are two artists in Your Stats, the mixes and the shuffles.  Songs go on showing the name of
//! their tags; `page_names()` gives the page each name opens and `tag_name()` the way back.
//! Files, lyrics searches, scrobbles and Discord always get the tags' name.
//!
//! The list is kept in player.json (`PlayerState::same_names`) and, as the names that are never
//! split (`musiclib::set_whole_artist_names()`), set for the whole process by `use_names()`,
//! because every grouping of songs by artist needs it.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::musiclib::Track;
use crate::pyunicode::{casefold, strip};

/// One of several artists with the same name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SameName {
    /// the name in the tags, as the songs' other artist has it too
    pub artist: String,
    /// what the app calls this one
    pub name: String,
    /// the keys of the albums on which the name is this one
    pub albums: Vec<String>,
}

/// An artist's name as names are compared.
pub fn name_key(name: &str) -> String {
    casefold(strip(name))
}

/// The key of the album of a song with these tags (`playqueue::Song::album_key()`).
pub fn album_key(album: &str, album_artist: &str, artist: &str) -> String {
    let by = if album_artist.is_empty() { artist } else { album_artist };
    format!("{}\u{0}{}", casefold(strip(album)), casefold(strip(by)))
}

fn key_of(t: &Track) -> String {
    album_key(&t.album, &t.album_artist, &t.artist)
}

#[derive(Default)]
struct Names {
    /// the tags' name -> album -> what the app calls the artist there
    called: HashMap<String, HashMap<String, String>>,
    /// what the app calls an artist -> the tags' name
    tags: HashMap<String, String>,
}

static NAMES: RwLock<Option<Arc<Names>>> = RwLock::new(None);

/// Sets the artists that share a name, for every grouping of this process from now on; the app
/// groups its library again after.
pub fn use_names(list: &[SameName]) {
    let mut names = Names::default();
    for s in list {
        names.tags.insert(name_key(&s.name), s.artist.clone());
        let of = names.called.entry(name_key(&s.artist)).or_default();
        for album in &s.albums {
            of.entry(album.clone()).or_insert_with(|| s.name.clone());
        }
    }
    *NAMES.write().unwrap_or_else(|e| e.into_inner()) = (!list.is_empty()).then(|| Arc::new(names));
}

fn names() -> Option<Arc<Names>> {
    NAMES.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The artist called `name` in the tags of an album (`album`: its key, asked for only when
/// needed), as the app calls them: the name itself unless the user gave another.
pub fn page_name(name: &str, album: impl FnOnce() -> String) -> String {
    let other = names().and_then(|n| n.called.get(&name_key(name))?.get(&album()).cloned());
    other.unwrap_or_else(|| name.to_string())
}

/// The artists of a song's artist, album artist or composer field, each as the app calls them.
pub fn page_names(mut list: Vec<String>, t: &Track) -> Vec<String> {
    if let Some(n) = names() {
        for name in &mut list {
            if let Some(called) = n.called.get(&name_key(name)).and_then(|of| of.get(&key_of(t))) {
                name.clone_from(called);
            }
        }
    }
    list
}

/// The name in the tags of the artist the app calls `name`; None for an artist that has their
/// name from the tags.
pub fn tag_name(name: &str) -> Option<String> {
    names()?.tags.get(&name_key(name)).cloned()
}

/// Which of `artists` (as the app calls them) this song's tags can name, each as the tags do:
/// of two artists with one name only the one the song's album is by.
pub fn in_tags(artists: &[String], t: &Track) -> Vec<String> {
    let Some(n) = names() else { return artists.to_vec() };
    artists
        .iter()
        .filter_map(|a| {
            let tag = n.tags.get(&name_key(a)).unwrap_or(a);
            let here = n.called.get(&name_key(tag)).and_then(|of| of.get(&key_of(t))).unwrap_or(tag);
            (name_key(here) == name_key(a)).then(|| tag.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::musiclib;

    fn track(title: &str, artist: &str, album: &str, album_artist: &str) -> Track {
        Track {
            path: format!("/m/{title}.flac"),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            album_artist: album_artist.into(),
            composer: artist.into(),
            ..Default::default()
        }
    }

    /// Two artists called Ysolde (a name no other test has: the names are the whole process's).
    #[test]
    fn two_artists_with_one_name_261() {
        let tracks = vec![
            track("a", "Ysolde", "Smile", "Ysolde"),
            track("b", "ysolde feat. Quill", "Smile", "Ysolde"),
            track("c", "Marrow; Ysolde", "Planet", "Marrow"),
            track("d", "Marrow", "Planet", "Marrow"),
            track("e", "Ysolde", "", ""),
        ];
        let planet = tracks[2].song().album_key();
        assert_eq!(key_of(&tracks[2]), planet);
        assert_eq!(key_of(&tracks[4]), tracks[4].song().album_key());
        let of = |groups: Vec<musiclib::Group>| -> Vec<(String, String)> {
            groups
                .into_iter()
                .map(|g| {
                    let mut t: Vec<String> = g.tracks.iter().map(|t| t.title.clone()).collect();
                    t.sort();
                    (g.name, t.concat())
                })
                .collect()
        };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let before = vec![pair("Marrow", "cd"), pair("Quill", "b"), pair("Ysolde", "abce")];
        assert_eq!(of(musiclib::artists(&tracks)), before);
        assert_eq!((page_name("Ysolde", || planet.clone()), tag_name("Ysolde (2)")), ("Ysolde".into(), None));

        use_names(&[SameName { artist: "Ysolde".into(), name: "Ysolde (2)".into(), albums: vec![planet.clone()] }]);
        let apart = vec![pair("Marrow", "cd"), pair("Quill", "b"), pair("Ysolde", "abe"), pair("Ysolde (2)", "c")];
        assert_eq!(of(musiclib::artists(&tracks)), apart);
        assert_eq!(of(musiclib::composers(&tracks)), apart);
        assert_eq!(of(musiclib::album_artists(&tracks)), [pair("Marrow", "cd"), pair("Ysolde", "abe")]);
        assert_eq!(page_name("YSOLDE", || planet.clone()), "Ysolde (2)");
        assert_eq!(page_name("Ysolde", || key_of(&tracks[0])), "Ysolde");
        assert_eq!(page_names(vec!["Marrow".into(), "Ysolde".into()], &tracks[2]), ["Marrow", "Ysolde (2)"]);
        assert_eq!((tag_name("ysolde (2)"), tag_name("Ysolde")), (Some("Ysolde".into()), None));

        // renaming one of them reaches only their songs
        let both = ["Ysolde".to_string(), "Ysolde (2)".to_string()];
        assert_eq!(in_tags(&both, &tracks[0]), ["Ysolde"]);
        assert_eq!(in_tags(&both[..1], &tracks[2]), [""; 0]);
        assert_eq!(in_tags(&both[1..], &tracks[2]), ["Ysolde"]);
        assert_eq!(in_tags(&both[1..], &tracks[0]), [""; 0]);

        // two artists in the mixes, in shuffle's Artist and in the statistics
        let first = |t: &Track| crate::recommend::artist_key(t);
        let duet = track("f", "Ysolde", "Planet", "Marrow");
        assert_eq!((first(&tracks[0]), first(&duet)), ("ysolde".into(), "ysolde (2)".into()));
        let play = |t: &Track| crate::stats::Play {
            path: t.path.clone(),
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            album_artist: t.album_artist.clone(),
            duration: 100.0,
            seconds: 100.0,
            ..Default::default()
        };
        let plays = vec![play(&tracks[0]), play(&duet), play(&duet)];
        let rows = crate::stats::leaderboard(&plays, "artists", 10);
        assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.plays)).collect::<Vec<_>>(), [("Ysolde (2)", 2), ("Ysolde", 1)]);
        assert_eq!(crate::stats::compute(&plays, &crate::stats::local_parts).artists, 2);
        assert_eq!(crate::stats::leaderboard(&plays, "songs", 10)[0].artist, "Ysolde", "songs keep the tags' name");

        use_names(&[]);
        assert_eq!(of(musiclib::artists(&tracks)), before);
        assert_eq!(in_tags(&both, &tracks[2]), both);
    }
}
