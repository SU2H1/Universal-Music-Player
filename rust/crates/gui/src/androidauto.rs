//! APK 1.1: Android Auto (issue #13 item 38; in the user's list for 1.1 of 2026-12-14, "android
//! auto").
//!
//! A car's screen browses the library through `AutoService.java`, which reads the tree this module
//! writes to `android-auto.json` in the data folder (`TREE_FILE`) whenever it changes: four tabs
//! (Android Auto shows four at most) of Recently Played (albums), Playlists, Albums and Artists;
//! albums as a grid with their covers (the covers folder's files of the grid's size, which
//! `ArtProvider.java` serves), playlists, albums and artists that open and play, and their songs.
//! An item chosen in the car comes back as `Asked::PlayItem` and a voice command ("play … on
//! Universal Music Player") as `Asked::Search` (`androidmedia.rs`, the natives `autoPlay` and
//! `autoSearch`), which `Player::auto_play()` and `auto_search()` carry out. The tree stays while
//! the app is closed, so the car still lists the library; playing then needs the app, which
//! Android does not let a service open, so the car shows the app's message to open it (`texts`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use realhires::json::Value;
use realhires::pyunicode::casefold;
use realhires::tr;

use crate::player::Player;

/// The tree's file in the data folder (`Auto.TREE` in Auto.java).
pub const TREE_FILE: &str = "android-auto.json";
/// How often the app looks whether the tree changed (on Android).
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// The most albums Recently Played lists.
const RECENT_MOST: usize = 40;
/// The tabs, in their order (ids of the root's items).
pub const TABS: [&str; 4] = ["recent", "playlists", "albums", "artists"];

/// One item of the tree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    /// an album's first songs, whose cover the item shows (none: no picture)
    pub art: Vec<String>,
    pub play: bool,
    pub browse: bool,
    /// what it opens is shown as a grid (albums), else as a list
    pub grid: bool,
}

/// The tree: each node's id and its items ("root" holds the tabs).
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub nodes: Vec<(String, Vec<Item>)>,
    /// the car's messages in the app's language: (key, text)
    pub texts: Vec<(&'static str, String)>,
}

impl Tree {
    pub fn node(&self, id: &str) -> Option<&[Item]> {
        self.nodes.iter().find(|(k, _)| k == id).map(|(_, v)| v.as_slice())
    }

    /// The file's content: the nodes with each album's cover as the name of its file in
    /// `covers` (only covers made already; `size` the grid's), and the texts.
    pub fn to_json(&self, covers: &Path, size: u32) -> Value {
        let item = |i: &Item| {
            let mut o = vec![
                ("id".to_string(), Value::Str(i.id.clone())),
                ("title".to_string(), Value::Str(i.title.clone())),
            ];
            if !i.subtitle.is_empty() {
                o.push(("subtitle".into(), Value::Str(i.subtitle.clone())));
            }
            if !i.art.is_empty() {
                let name = realhires::covers::cache_name(&i.art, size);
                if std::fs::metadata(covers.join(&name)).is_ok_and(|m| m.len() > 0) {
                    o.push(("art".into(), Value::Str(name)));
                }
            }
            o.push(("play".into(), Value::Bool(i.play)));
            o.push(("browse".into(), Value::Bool(i.browse)));
            if i.browse {
                o.push(("kids".into(), Value::Str(if i.grid { "grid" } else { "list" }.into())));
            }
            Value::Object(o)
        };
        let nodes = self.nodes.iter().map(|(k, v)| (k.clone(), Value::Array(v.iter().map(item).collect()))).collect();
        let texts = self.texts.iter().map(|(k, t)| (k.to_string(), Value::Str(t.clone()))).collect();
        Value::Object(vec![
            ("version".into(), Value::Int(1)),
            ("texts".into(), Value::Object(texts)),
            ("nodes".into(), Value::Object(nodes)),
        ])
    }
}

/// Where the tree is written (`store::data_dir()`, as Auto.java expects it).
pub fn tree_path() -> PathBuf {
    realhires::store::data_dir().join(TREE_FILE)
}

/// Writes the tree through a temporary file, so the car never reads half of one; the covers of
/// the first `make_covers` albums of Recently Played are made first if they are not yet.
pub fn write(tree: &Tree, size: u32, make_covers: &[Vec<String>]) -> std::io::Result<()> {
    for paths in make_covers {
        let _ = realhires::covers::cached_cover_png(paths, size);
    }
    let text = realhires::json::dumps(&tree.to_json(&realhires::covers::cache_dir(), size), realhires::json::Style::COMPACT);
    let path = tree_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)
}

/// A name inside an id, with the characters ids use escaped ("%", "|", and the NUL of album keys).
fn id_part(s: &str) -> String {
    s.replace('%', "%25").replace('|', "%7C").replace('\0', "%00")
}

fn from_id_part(s: &str) -> String {
    s.replace("%00", "\0").replace("%7C", "|").replace("%25", "%")
}

/// A song of the list `parent`: "<parent>|<place>".
fn song_id(parent: &str, at: usize) -> String {
    format!("{parent}|{at}")
}

/// What the car needs to know between checks (`Player::auto`).
#[derive(Default)]
pub struct AutoState {
    /// what the tree written last was made from
    pub signature: Option<(u64, u64, u64, String)>,
    pub checked: Option<Instant>,
    pub writing: Option<std::thread::JoinHandle<()>>,
    /// the message given to the car last (the tests read it)
    pub said: Option<String>,
}

impl Player {
    fn auto_album_item(&self, a: usize) -> Item {
        let album = &self.lib.albums[a];
        Item {
            id: format!("album:{}", id_part(&album.key)),
            title: realhires::i18n::tr_name(&album.title).to_string(),
            subtitle: realhires::i18n::tr_name(&album.artist).to_string(),
            art: self.lib.album_paths.get(a).cloned().unwrap_or_default(),
            play: true,
            browse: true,
            grid: false,
        }
    }

    fn auto_song_items(&self, parent: &str, songs: &[String]) -> Vec<Item> {
        songs
            .iter()
            .enumerate()
            .filter_map(|(i, p)| self.lib.track(p).map(|t| (i, t)))
            .map(|(i, t)| Item {
                id: song_id(parent, i),
                title: t.display_title(),
                subtitle: realhires::i18n::tr_name(&t.display_artist()).to_string(),
                art: vec![],
                play: true,
                browse: false,
                grid: false,
            })
            .collect()
    }

    /// The albums played last, newest first (each once).
    fn auto_recent_albums(&mut self) -> Vec<usize> {
        let mut out: Vec<usize> = vec![];
        for (path, _) in self.recently_played() {
            if out.len() >= RECENT_MOST {
                break;
            }
            let Some(key) = self.lib.album_of(&path).map(|a| a.key.clone()) else { continue };
            if let Some(&a) = self.lib.album_index.get(&key) {
                if !out.contains(&a) {
                    out.push(a);
                }
            }
        }
        out
    }

    /// The library as the car browses it.
    pub fn auto_tree(&mut self) -> Tree {
        let mut nodes: Vec<(String, Vec<Item>)> = vec![];
        let tab = |id: &str, title: &str, grid: bool| Item { id: id.into(), title: title.into(), browse: true, grid, ..Default::default() };
        nodes.push((
            "root".into(),
            vec![
                tab(TABS[0], tr!("Recently Played"), true),
                tab(TABS[1], tr!("Playlists"), false),
                tab(TABS[2], tr!("Albums"), true),
                tab(TABS[3], tr!("Artists"), false),
            ],
        ));
        let mut album_nodes: Vec<usize> = vec![];
        // Recently Played: the albums
        let recent = self.auto_recent_albums();
        nodes.push((TABS[0].into(), recent.iter().map(|&a| self.auto_album_item(a)).collect()));
        album_nodes.extend(&recent);
        // Playlists, each with its songs
        let mut lists = vec![];
        let playlists = self.state.playlists.clone();
        for pl in &playlists {
            let songs: Vec<String> = pl.songs.iter().filter(|p| self.lib.has(p)).cloned().collect();
            let id = format!("playlist:{}", id_part(&pl.id));
            let subtitle = crate::player::count(songs.len(), realhires::n_!("1 song"), realhires::n_!("{n} songs"));
            nodes.push((id.clone(), self.auto_song_items(&id, &songs)));
            lists.push(Item { id, title: pl.name.clone(), subtitle, play: !songs.is_empty(), browse: true, ..Default::default() });
        }
        nodes.push((TABS[1].into(), lists));
        // Albums, by name
        let mut albums: Vec<usize> = (0..self.lib.albums.len()).collect();
        albums.sort_by_cached_key(|&a| casefold(&self.lib.albums[a].title));
        nodes.push((TABS[2].into(), albums.iter().map(|&a| self.auto_album_item(a)).collect()));
        album_nodes.extend(&albums);
        // Artists, by name, each with its albums
        let mut artists: Vec<usize> = (0..self.lib.artists.len()).collect();
        artists.sort_by_cached_key(|&i| casefold(&self.lib.artists[i].name));
        let mut items = vec![];
        for i in artists {
            let name = self.lib.artists[i].name.clone();
            let id = format!("artist:{}", id_part(&name));
            let of: Vec<usize> = self.lib.group_albums.get("artists").and_then(|g| g.get(i)).cloned().unwrap_or_default();
            nodes.push((id.clone(), of.iter().map(|&a| self.auto_album_item(a)).collect()));
            let subtitle = crate::player::count(of.len(), realhires::n_!("1 album"), realhires::n_!("{n} albums"));
            items.push(Item { id, title: realhires::i18n::tr_name(&name).to_string(), subtitle, play: true, browse: true, grid: true, ..Default::default() });
        }
        nodes.push((TABS[3].into(), items));
        // every album once, with its songs
        album_nodes.sort_unstable();
        album_nodes.dedup();
        for a in album_nodes {
            let id = format!("album:{}", id_part(&self.lib.albums[a].key));
            let songs: Vec<String> = self.lib.albums[a].tracks.iter().map(|t| t.path.clone()).collect();
            nodes.push((id.clone(), self.auto_song_items(&id, &songs)));
        }
        let texts = vec![
            ("not_running", tr!("Open Universal Music Player on your phone, then choose the music here again.").to_string()),
            ("no_library", tr!("Open Universal Music Player on your phone once, so that its library can be listed here.").to_string()),
        ];
        Tree { nodes, texts }
    }

    /// The songs an id plays: (the list, the song to start from, the list's name).
    pub fn auto_songs(&mut self, id: &str) -> Option<(Vec<String>, Option<String>, String)> {
        let whole = |p: &mut Player, id: &str| -> Option<(Vec<String>, String)> {
            if let Some(key) = id.strip_prefix("album:") {
                let a = *p.lib.album_index.get(&from_id_part(key))?;
                let album = &p.lib.albums[a];
                return Some((album.tracks.iter().map(|t| t.path.clone()).collect(), album.title.clone()));
            }
            if let Some(pid) = id.strip_prefix("playlist:") {
                let pid = from_id_part(pid);
                let pl = p.state.playlists.iter().find(|pl| pl.id == pid)?;
                return Some((pl.songs.iter().filter(|s| p.lib.has(s)).cloned().collect(), pl.name.clone()));
            }
            if let Some(name) = id.strip_prefix("artist:") {
                let name = from_id_part(name);
                let i = p.lib.artists.iter().position(|g| g.name == name)?;
                let albums: Vec<usize> = p.lib.group_albums.get("artists").and_then(|g| g.get(i)).cloned().unwrap_or_default();
                let mine: std::collections::HashSet<&str> = p.lib.artists[i].tracks.iter().map(|t| t.path.as_str()).collect();
                // the artist's songs in their albums' order
                let songs: Vec<String> =
                    albums.iter().flat_map(|&a| p.lib.albums[a].tracks.iter()).filter(|t| mine.contains(t.path.as_str())).map(|t| t.path.clone()).collect();
                return Some((songs, name));
            }
            None
        };
        if let Some((songs, name)) = whole(self, id) {
            return (!songs.is_empty()).then_some((songs, None, name));
        }
        let (parent, at) = id.rsplit_once('|')?;
        let at: usize = at.parse().ok()?;
        let (songs, name) = whole(self, parent)?;
        let start = songs.get(at)?.clone();
        Some((songs, Some(start), name))
    }

    /// An item chosen in the car: plays it (false when the id is not in the library any more).
    pub fn auto_play(&mut self, id: &str) -> bool {
        match self.auto_songs(id) {
            Some((songs, start, name)) => {
                self.play_list(songs, start.as_deref(), &name);
                true
            }
            None => {
                self.auto_say(tr!("This is no longer in the library. Open the list again to see what is."));
                false
            }
        }
    }

    /// A voice command: an album, an artist, a playlist or songs whose names hold the words, in
    /// that order; no words plays on (or the album played last).
    pub fn auto_search(&mut self, query: &str) -> bool {
        let q = casefold(query.trim());
        if q.is_empty() {
            if self.now.is_some() {
                if !self.is_playing() {
                    self.toggle_play();
                }
                return true;
            }
            if let Some(&a) = self.auto_recent_albums().first() {
                let id = format!("album:{}", id_part(&self.lib.albums[a].key));
                return self.auto_play(&id);
            }
            self.auto_say(tr!("There is nothing to play yet."));
            return false;
        }
        let found = |name: &str| casefold(name).contains(&q);
        let id = if let Some(a) = self.lib.albums.iter().find(|a| found(&a.title)) {
            Some(format!("album:{}", id_part(&a.key)))
        } else if let Some(g) = self.lib.artists.iter().find(|g| found(&g.name)) {
            Some(format!("artist:{}", id_part(&g.name)))
        } else {
            self.state.playlists.iter().find(|pl| found(&pl.name)).map(|pl| format!("playlist:{}", id_part(&pl.id)))
        };
        if let Some(id) = id {
            return self.auto_play(&id);
        }
        let songs: Vec<String> = self.lib.tracks.iter().filter(|t| found(&t.display_title())).map(|t| t.path.clone()).collect();
        if songs.is_empty() {
            self.auto_say(&tr!("Nothing in the library matches “{words}”.", words = query.trim()));
            return false;
        }
        self.play_list(songs, None, query.trim());
        true
    }

    /// A message for the car (on Android its error line).
    fn auto_say(&mut self, text: &str) {
        self.auto.said = Some(text.to_string());
        #[cfg(target_os = "android")]
        crate::androidmedia::auto_error(text);
    }

    /// Android: every few seconds, whether the library, the playlists, what was played or the
    /// language changed; then the tree is written again away from the app's thread.
    pub(crate) fn auto_tick(&mut self) {
        if self.auto.checked.is_some_and(|t| t.elapsed() < CHECK_EVERY) || self.auto.writing.as_ref().is_some_and(|h| !h.is_finished()) {
            return;
        }
        self.auto.checked = Some(Instant::now());
        if self.lib.tracks.is_empty() && self.reading_library() {
            return; // not read yet: the tree written before stays
        }
        let lists = self.state.playlists.iter().fold(0u64, |h, pl| {
            let mut x = h.wrapping_mul(31).wrapping_add(pl.songs.len() as u64);
            for b in pl.id.bytes().chain(pl.name.bytes()) {
                x = x.wrapping_mul(131).wrapping_add(b as u64);
            }
            x
        });
        let signature = (self.lib.gen, self.history_gen, lists, realhires::i18n::language().to_string());
        if self.auto.signature.as_ref() == Some(&signature) {
            return;
        }
        self.auto.signature = Some(signature);
        let tree = self.auto_tree();
        let size = self.covers.grid_px();
        let recent: Vec<Vec<String>> = self.auto_recent_albums().iter().filter_map(|&a| self.lib.album_paths.get(a).cloned()).collect();
        self.auto.writing = Some(std::thread::spawn(move || {
            if let Err(e) = write(&tree, size, &recent) {
                let _ = realhires::applog::warning("android", &format!("The library for Android Auto could not be written: {e}"));
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_keep_any_name() {
        for name in ["plain", "a|b", "50% off", "album\0artist", "%7C"] {
            assert_eq!(from_id_part(&id_part(name)), name);
            assert!(!id_part(name).contains('|') && !id_part(name).contains('\0'));
        }
        assert_eq!(song_id("album:x", 3), "album:x|3");
    }
}
