//! The connected library (2.16, after issue #13 item 10): another computer's own library on
//! every page of this one, as the user asked on 2026-12-09 ("I should have entire access like
//! I would in the windows pc", then "Only the PC's library" on the card).
//!
//! * The computer that has the songs (the PC) shares its library (`netshare`, the songs are
//!   streamed from it by code) and lets a paired computer read it: its paired remote server
//!   (`remote::Server`) answers `GET /library` with a [`Snapshot`] (every song with its tags,
//!   the likes, dislikes, playlists and the play history, all by `netshare::song_hash()` of
//!   the path, never a path or a file name) and takes `POST /changes` ([`Change`]): likes,
//!   dislikes, playlists and plays made on the other computer, which it saves as its own
//!   ([`apply()`]).
//! * The other computer (the Mac) shows the snapshot instead of its own library while it is
//!   connected ([`Snapshot::for_host()`] gives the songs their `http://` addresses on the PC)
//!   and sends what changed ([`diff()`] of [`Data`]) after each change.

use std::collections::{HashMap, HashSet};

use crate::json::{self, Obj, Value};
use crate::librarydata::{plays_from, plays_json};
use crate::musiclib::Track;
use crate::netshare::song_hash;
use crate::playerstate::{PlayerState, Playlist};
use crate::stats::Play;

pub const FORMAT: &str = "universal-music-player-connected-library";
pub const VERSION: i64 = 1;
/// At most this many changes in one request.
pub const MAX_CHANGES: usize = 5000;

/// The sentences of this module that the app shows (each has its Japanese).
pub const NOT_SHARED: &str =
    "That computer does not share its library now. On it, turn on Settings → Network → Share my library on the local network.";
pub const BAD_LIBRARY: &str = "The other computer sent a library this app could not read.";
/// 2.53: said while the other computer's app has just started and reads its library.
pub const OPENING: &str = "That computer is still opening its library.";
pub const SENTENCES: [&str; 3] = [NOT_SHARED, BAD_LIBRARY, OPENING];

/// The part of a player's state that belongs to its library and is shared: likes, dislikes
/// and playlists (paths, or the song's addresses on the other computer).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub liked: Vec<String>,
    pub disliked: Vec<String>,
    pub playlists: Vec<Playlist>,
}

impl Data {
    pub fn of(state: &PlayerState) -> Data {
        Data { liked: state.liked.clone(), disliked: state.disliked.clone(), playlists: state.playlists.clone() }
    }

    /// Puts this data into `state` in place of its own.
    pub fn put_into(&self, state: &mut PlayerState) {
        state.liked = self.liked.clone();
        state.disliked = self.disliked.clone();
        state.playlists = self.playlists.clone();
    }
}

/// The extension of a path or address ("flac"), lower case; "bin" when it has none.
fn ext_of(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 8 => ext.to_lowercase(),
        _ => "bin".into(),
    }
}

/// A song's address on the computer that shares it.
pub fn media_url(host: &str, port: u16, code: &str, ext: &str) -> String {
    let host = if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
    format!("http://{host}:{port}/media/{code}.{ext}")
}

/// The code of a song from its address (`…/media/<code>.<ext>`).
pub fn code_of_url(url: &str) -> Option<String> {
    let rest = url.split("/media/").nth(1)?;
    let code = rest.split(['.', '?', '/']).next()?;
    (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric())).then(|| code.to_string())
}

/// What the computer that has the songs sends.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// the name it shares its library under
    pub name: String,
    /// changes whenever its songs, likes, playlists or history change
    pub generation: u64,
    /// the port its songs are streamed from (`netshare`)
    pub media_port: u16,
    /// the songs, each with `path` = "<code>.<ext>" and its title filled in
    pub songs: Vec<Track>,
    /// codes
    pub liked: Vec<String>,
    pub disliked: Vec<String>,
    /// playlists whose songs are codes
    pub playlists: Vec<Playlist>,
    /// the play history, oldest first, each with `path` = "<code>.<ext>"
    pub plays: Vec<Play>,
}

/// The snapshot in the terms of the computer that shows it: every path is the song's
/// address on the other computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub name: String,
    pub generation: u64,
    pub tracks: Vec<Track>,
    pub data: Data,
    pub plays: Vec<Play>,
}

impl Snapshot {
    /// Made by the computer that has the songs from its library's songs, its likes, dislikes
    /// and playlists, and its play history (songs of other computers are left out).
    pub fn of(name: &str, generation: u64, media_port: u16, tracks: &[Track], data: &Data, plays: &[Play]) -> Snapshot {
        let mut code_of: HashMap<&str, String> = HashMap::with_capacity(tracks.len());
        let mut songs = Vec::with_capacity(tracks.len());
        for t in tracks.iter().filter(|t| !crate::upnp::is_network_path(&t.path)) {
            if code_of.contains_key(t.path.as_str()) {
                continue;
            }
            let code = song_hash(&t.path);
            songs.push(Track { path: format!("{code}.{}", ext_of(&t.path)), title: t.display_title(), ..t.clone() });
            code_of.insert(t.path.as_str(), code);
        }
        let codes = |paths: &[String]| -> Vec<String> { paths.iter().filter_map(|p| code_of.get(p.as_str()).cloned()).collect() };
        let playlists = data.playlists.iter().map(|p| Playlist { songs: codes(&p.songs), ..p.clone() }).collect();
        let plays = plays
            .iter()
            .filter(|p| !crate::upnp::is_network_path(&p.path))
            .map(|p| Play { path: format!("{}.{}", song_hash(&p.path), ext_of(&p.path)), ..p.clone() })
            .collect();
        Snapshot {
            name: name.to_string(),
            generation,
            media_port,
            songs,
            liked: codes(&data.liked),
            disliked: codes(&data.disliked),
            playlists,
            plays,
        }
    }

    pub fn to_json(&self) -> String {
        let strs = |v: &[String]| Value::Array(v.iter().map(|s| Value::Str(s.clone())).collect());
        let playlists = self
            .playlists
            .iter()
            .map(|p| Obj::new().put("id", p.id.as_str()).put("name", p.name.as_str()).put("created", p.created).put("songs", strs(&p.songs)).build())
            .collect();
        let body = Obj::new()
            .put("format", FORMAT)
            .put("version", VERSION)
            .put("name", self.name.as_str())
            .put("generation", self.generation as i64)
            .put("media_port", self.media_port as i64)
            .put("songs", Value::Array(self.songs.iter().map(Track::to_json).collect()))
            .put("liked", strs(&self.liked))
            .put("disliked", strs(&self.disliked))
            .put("playlists", Value::Array(playlists))
            .put("plays", plays_json(&self.plays, true))
            .build();
        json::dumps(&body, json::Style::COMPACT)
    }

    pub fn from_json(text: &str) -> Result<Snapshot, String> {
        let v = json::parse(text).map_err(|_| BAD_LIBRARY.to_string())?;
        if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(BAD_LIBRARY.into());
        }
        let strs = |v: Option<&Value>| -> Vec<String> {
            v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
        };
        let songs = v.get("songs").and_then(Value::as_array).map(|a| a.iter().filter_map(Track::from_json).collect()).unwrap_or_default();
        let playlists = v
            .get("playlists")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|p| {
                        Some(Playlist {
                            id: p.get("id")?.as_str()?.to_string(),
                            name: p.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                            created: p.get("created").and_then(Value::as_f64).unwrap_or(0.0),
                            songs: strs(p.get("songs")),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Snapshot {
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            generation: v.get("generation").and_then(Value::as_i64).unwrap_or(0).max(0) as u64,
            media_port: v.get("media_port").and_then(Value::as_i64).filter(|p| (1..=65535).contains(p)).unwrap_or(0) as u16,
            songs,
            liked: strs(v.get("liked")),
            disliked: strs(v.get("disliked")),
            playlists,
            plays: plays_from(v.get("plays")),
        })
    }

    /// The snapshot as the computer at `host` serves it: every song, like, playlist entry and
    /// play by its address there.
    pub fn for_host(&self, host: &str) -> Local {
        let url = |path: &str| -> Option<String> {
            let (code, ext) = path.split_once('.')?;
            (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric())).then(|| media_url(host, self.media_port, code, ext))
        };
        let mut ext_of_code: HashMap<&str, &str> = HashMap::with_capacity(self.songs.len());
        let tracks: Vec<Track> = self
            .songs
            .iter()
            .filter_map(|t| {
                let u = url(&t.path)?;
                if let Some((code, ext)) = t.path.split_once('.') {
                    ext_of_code.insert(code, ext);
                }
                Some(Track { path: u, ..t.clone() })
            })
            .collect();
        let of_code = |code: &String| ext_of_code.get(code.as_str()).map(|ext| media_url(host, self.media_port, code, ext));
        let urls = |codes: &[String]| -> Vec<String> { codes.iter().filter_map(of_code).collect() };
        let mut liked = urls(&self.liked);
        liked.sort();
        let mut disliked = urls(&self.disliked);
        disliked.sort();
        Local {
            name: self.name.clone(),
            generation: self.generation,
            tracks,
            data: Data { liked, disliked, playlists: self.playlists.iter().map(|p| Playlist { songs: urls(&p.songs), ..p.clone() }).collect() },
            plays: self.plays.iter().filter_map(|p| Some(Play { path: url(&p.path)?, ..p.clone() })).collect(),
        }
    }
}

/// A change made on the computer that shows the library, for the one that has it.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Like { code: String, on: bool },
    Dislike { code: String, on: bool },
    /// a new playlist, or one whose name or songs changed (its whole list of songs).
    /// `before` (2.38.1; None from an older version, and for a new playlist): the songs it had
    /// on the computer that changed it, so that a song not shown there is not taken for a
    /// removed one.
    Playlist { id: String, name: String, created: f64, songs: Vec<String>, before: Option<Vec<String>> },
    DeletePlaylist { id: String },
    /// plays, each with `path` = the song's code
    Plays(Vec<Play>),
}

/// What changed from `before` to `after` (both by address), by code; addresses that are
/// not songs of the other computer are left out.
pub fn diff(before: &Data, after: &Data) -> Vec<Change> {
    let mut out = vec![];
    let set = |v: &[String]| -> HashSet<String> { v.iter().cloned().collect() };
    for (b, a, like) in [(&before.liked, &after.liked, true), (&before.disliked, &after.disliked, false)] {
        let (b, a) = (set(b), set(a));
        let mut on: Vec<&String> = a.difference(&b).collect();
        let mut off: Vec<&String> = b.difference(&a).collect();
        on.sort();
        off.sort();
        for (list, value) in [(off, false), (on, true)] {
            for url in list {
                if let Some(code) = code_of_url(url) {
                    out.push(if like { Change::Like { code, on: value } } else { Change::Dislike { code, on: value } });
                }
            }
        }
    }
    for p in &after.playlists {
        if before.playlists.iter().any(|q| q == p) {
            continue;
        }
        let codes = |p: &Playlist| p.songs.iter().filter_map(|u| code_of_url(u)).collect::<Vec<String>>();
        let seen = before.playlists.iter().find(|q| q.id == p.id).map(codes);
        out.push(Change::Playlist { id: p.id.clone(), name: p.name.clone(), created: p.created, songs: codes(p), before: seen });
    }
    for p in &before.playlists {
        if !after.playlists.iter().any(|q| q.id == p.id) {
            out.push(Change::DeletePlaylist { id: p.id.clone() });
        }
    }
    out
}

/// Plays made on this computer, for the other one (by code).
pub fn plays_change(plays: &[Play]) -> Option<Change> {
    let plays: Vec<Play> = plays.iter().filter_map(|p| Some(Play { path: code_of_url(&p.path)?, ..p.clone() })).collect();
    (!plays.is_empty()).then_some(Change::Plays(plays))
}

pub fn changes_to_json(changes: &[Change]) -> String {
    let strs = |v: &[String]| Value::Array(v.iter().map(|s| Value::Str(s.clone())).collect());
    let list = changes
        .iter()
        .map(|c| match c {
            Change::Like { code, on } => Obj::new().put("kind", "like").put("code", code.as_str()).put("on", *on).build(),
            Change::Dislike { code, on } => Obj::new().put("kind", "dislike").put("code", code.as_str()).put("on", *on).build(),
            Change::Playlist { id, name, created, songs, before } => {
                let o = Obj::new()
                    .put("kind", "playlist")
                    .put("id", id.as_str())
                    .put("name", name.as_str())
                    .put("created", *created)
                    .put("songs", strs(songs));
                match before {
                    Some(b) => o.put("before", strs(b)).build(),
                    None => o.build(),
                }
            }
            Change::DeletePlaylist { id } => Obj::new().put("kind", "delete_playlist").put("id", id.as_str()).build(),
            Change::Plays(plays) => Obj::new().put("kind", "plays").put("plays", plays_json(plays, true)).build(),
        })
        .collect();
    json::dumps(&Obj::new().put("format", FORMAT).put("changes", Value::Array(list)).build(), json::Style::COMPACT)
}

pub fn changes_from_json(text: &str) -> Option<Vec<Change>> {
    let v = json::parse(text).ok()?;
    let list = v.get("changes")?.as_array()?;
    if list.len() > MAX_CHANGES {
        return None;
    }
    let s = |c: &Value, k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let strs = |c: &Value, k: &str| -> Option<Vec<String>> {
        c.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
    };
    let mut out = vec![];
    for c in list {
        let on = c.get("on").is_some_and(Value::truthy);
        let change = match c.get("kind").and_then(Value::as_str)? {
            "like" => Change::Like { code: s(c, "code"), on },
            "dislike" => Change::Dislike { code: s(c, "code"), on },
            "playlist" => Change::Playlist {
                id: s(c, "id"),
                name: s(c, "name"),
                created: c.get("created").and_then(Value::as_f64).unwrap_or(0.0),
                songs: strs(c, "songs").unwrap_or_default(),
                before: strs(c, "before"),
            },
            "delete_playlist" => Change::DeletePlaylist { id: s(c, "id") },
            "plays" => Change::Plays(plays_from(c.get("plays"))),
            _ => continue, // a kind of a newer version
        };
        out.push(change);
    }
    Some(out)
}

/// What [`apply()`] did.
#[derive(Debug, Default, PartialEq)]
pub struct Applied {
    /// the state changed (save it)
    pub changed: bool,
    /// plays for the history, by path
    pub plays: Vec<Play>,
}

/// The songs of a playlist (`current`) after the other computer changed it to `songs` (codes)
/// from `before`.  2.38.1: the songs it was not shown (of a drive that is not connected, of
/// another computer, or added here since it read the library) stay, each after the song it
/// follows now; they were lost.
fn merged_songs(current: &[String], songs: &[String], before: Option<&[String]>, path_of: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let own: Vec<(String, &String)> = current.iter().map(|p| (song_hash(p), p)).collect();
    let by_code: HashMap<&str, &String> = own.iter().map(|(c, p)| (c.as_str(), *p)).collect();
    let mut out: Vec<String> =
        songs.iter().filter_map(|c| path_of(c).or_else(|| by_code.get(c.as_str()).map(|p| p.to_string()))).collect();
    let here: HashSet<String> = out.iter().cloned().collect();
    let seen: Option<HashSet<&str>> = before.map(|b| b.iter().map(String::as_str).collect());
    let not_shown = |code: &str| seen.as_ref().map_or_else(|| path_of(code).is_none(), |s| !s.contains(code));
    if !own.iter().any(|(code, p)| !here.contains(*p) && not_shown(code)) {
        return out;
    }
    let mut at = 0;
    for (code, p) in &own {
        if here.contains(*p) {
            at = out.iter().position(|q| q == *p).map_or(at, |i| i + 1);
        } else if not_shown(code) {
            out.insert(at, p.to_string());
            at += 1;
        }
    }
    out
}

/// Applies changes from the other computer to this computer's state, turning codes into
/// paths with `path_of` (codes of songs it no longer has are left out).
pub fn apply(changes: &[Change], state: &mut PlayerState, path_of: &dyn Fn(&str) -> Option<String>) -> Applied {
    let mut out = Applied::default();
    for c in changes {
        match c {
            Change::Like { code, on } => {
                if let Some(path) = path_of(code) {
                    if state.is_liked(&path) != *on {
                        state.set_liked(&path, *on);
                        out.changed = true;
                    }
                }
            }
            Change::Dislike { code, on } => {
                if let Some(path) = path_of(code) {
                    if state.is_disliked(&path) != *on {
                        state.set_disliked(&path, *on);
                        out.changed = true;
                    }
                }
            }
            Change::Playlist { id, name, created, songs, before } => {
                if id.is_empty() {
                    continue;
                }
                if let Some(current) = state.playlist(id).cloned() {
                    let paths = merged_songs(&current.songs, songs, before.as_deref(), path_of);
                    if current.name != *name && !name.trim().is_empty() && state.rename_playlist(id, name).is_ok() {
                        out.changed = true;
                    }
                    if current.songs != paths {
                        if let Some(p) = state.playlists.iter_mut().find(|p| p.id == *id) {
                            p.songs = paths;
                        }
                        out.changed = true;
                    }
                } else {
                    let paths = songs.iter().filter_map(|c| path_of(c)).collect();
                    let name = state.unique_playlist_name(if name.trim().is_empty() { "Playlist" } else { name }, "");
                    state.playlists.push(Playlist { id: id.clone(), name, created: *created, songs: paths });
                    out.changed = true;
                }
            }
            Change::DeletePlaylist { id } => {
                if state.playlist(id).is_some() {
                    state.delete_playlist(id);
                    out.changed = true;
                }
            }
            Change::Plays(plays) => {
                out.plays.extend(plays.iter().filter_map(|p| Some(Play { path: path_of(&p.path)?, ..p.clone() })));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_codes() {
        assert_eq!(media_url("192.168.1.5", 52100, "abc123", "flac"), "http://192.168.1.5:52100/media/abc123.flac");
        assert_eq!(media_url("fe80::1", 52100, "ab", "mp3"), "http://[fe80::1]:52100/media/ab.mp3");
        assert_eq!(code_of_url("http://192.168.1.5:52100/media/abc123.flac").as_deref(), Some("abc123"));
        assert_eq!(code_of_url("/Users/me/Music/a.flac"), None);
        assert_eq!(ext_of("C:\\Music\\Song.FLAC"), "flac");
        assert_eq!(ext_of("/music/no extension"), "bin");
    }
}
