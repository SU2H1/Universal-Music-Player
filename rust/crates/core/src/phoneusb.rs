//! Songs, playlists, lyrics files, likes and dislikes copied to a phone over a plain USB cable
//! (2.45 and Android 1.7, the user's ask of 2026-12-23: "Make it work via just normal usb
//! connection instead of using network stuff").  What is copied and the rules are `transfer.rs`'s:
//! only what is not there, one direction, nothing on the phone deleted or changed.
//!
//! The phone's USB mode "File transfer" (MTP) lets a computer list folders and write files, and
//! nothing else, so the two apps talk through files in the phone app's own public folder,
//! [`FOLDER`]:
//!
//! * the phone's app keeps a list of what it has there ([`Shelf`], `library-<ms>.json`), written
//!   again when its library, playlists or marks change, with nothing to turn on;
//! * the computer reads it, copies the songs into the phone's music folder and leaves a note
//!   ([`Gift`], `from-computer-<ms>.json`) with the new songs, playlists, likes and dislikes;
//! * the phone's app reads that note while it runs, or when it is next opened, adds what is in it
//!   and removes it.
//!
//! Every file has a new name because the systems between the two (Windows' driver above all) may
//! still show an old size for a name they know.  The computer's half, [`cable`], is not part of
//! the Android app.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use crate::json::{self, Obj, Value};
use crate::netshare::song_hash;
use crate::transfer::{self, codes_json, codes_of, playlist_json, Arrival, Have, Inventory};

/// The app's public folder on each of the phone's storages, and the folder of this module in it.
pub const PACKAGE: &str = "io.github.su2h1.universalmusicplayer";
pub const FOLDER: [&str; 4] = ["Android", "media", PACKAGE, "usb"];

const SHELF_FORMAT: &str = "universal-music-player-usb-library";
const GIFT_FORMAT: &str = "universal-music-player-usb-gift";
const VERSION: i64 = 1;
const SHELF_NAME: &str = "library-";
const GIFT_NAME: &str = "from-computer-";
const EXT: &str = ".json";
/// A list of 100,000 songs is about 40 MB.
const MAX_FILE: u64 = 256 << 20;

/// The number in `<start><number>.json`.
fn stamp_of(name: &str, start: &str) -> Option<i64> {
    let n = name.strip_prefix(start)?.strip_suffix(EXT)?;
    (n.len() <= 15 && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok()).flatten()
}

fn name_of(start: &str, after: i64) -> (String, i64) {
    let n = chrono::Utc::now().timestamp_millis().max(after + 1);
    (format!("{start}{n}{EXT}"), n)
}

/// Whether `path` is a plain absolute path (nothing in it goes up): a phone's, also when a
/// Windows computer reads it, or one of this system.
fn plain(path: &str) -> bool {
    (path.starts_with('/') || Path::new(path).is_absolute()) && !Path::new(path).components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
}

// ------------------------------------------------------------- the phone's list ---

/// What the phone has, and where songs go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub inv: Inventory,
    /// the folder of the phone's library songs are saved in, as the library names it ("" without one)
    pub folder: String,
    /// where that folder lies on the storage, with "/" between its parts ("Music")
    pub below: String,
    /// the storage's own path there ("/storage/emulated/0")
    pub root: String,
    pub extensions: BTreeSet<String>,
}

impl Shelf {
    pub fn to_json(&self) -> String {
        let v = Obj::new()
            .put("format", SHELF_FORMAT)
            .put("version", VERSION)
            .put("folder", self.folder.as_str())
            .put("below", self.below.as_str())
            .put("root", self.root.as_str())
            .put("extensions", Value::Array(self.extensions.iter().map(|e| Value::Str(e.clone())).collect()))
            .put("inventory", self.inv.value())
            .build();
        json::dumps(&v, json::Style::COMPACT)
    }

    pub fn from_json(text: &str) -> Option<Shelf> {
        let v = json::parse(text).ok()?;
        if v.get("format").and_then(Value::as_str) != Some(SHELF_FORMAT) {
            return None;
        }
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some(Shelf {
            inv: Inventory::from_value(v.get("inventory")?)?,
            folder: s("folder").trim_end_matches('/').to_string(),
            below: s("below").trim_matches('/').to_string(),
            root: s("root").trim_end_matches('/').to_string(),
            extensions: v
                .get("extensions")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_lowercase).collect())
                .unwrap_or_default(),
        })
    }

    /// Where the song at `path` (as the phone's library names it) lies on the storage: its
    /// folders and its name.  None: on another storage.
    fn place(&self, path: &str) -> Option<Vec<String>> {
        let below = |start: &str| path.strip_prefix(start).and_then(|r| r.strip_prefix('/')).filter(|_| !start.is_empty());
        let place = match below(&self.folder) {
            Some(r) if self.below.is_empty() => r.to_string(),
            Some(r) => format!("{}/{r}", self.below),
            None => below(&self.root)?.to_string(),
        };
        let parts: Vec<String> = place.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect();
        (!parts.is_empty() && !parts.iter().any(|p| p == "." || p == "..")).then_some(parts)
    }

    /// Adds what earlier notes brought that the phone's app has not read yet, so that it is not
    /// copied again.
    fn with_gift(&mut self, g: &Gift) {
        let listed: HashSet<String> = self.inv.songs.iter().map(|h| h.code.clone()).collect();
        self.inv.songs.extend(g.songs.iter().filter(|h| !listed.contains(&h.code)).cloned());
        for h in self.inv.songs.iter_mut().filter(|h| !h.lyrics && g.lyrics.contains(&h.code)) {
            h.lyrics = true;
        }
        for (name, songs) in &g.playlists {
            match self.inv.playlists.iter_mut().find(|(n, _)| transfer::same_name(n, name)) {
                Some((_, has)) => *has = transfer::merged_playlist(has, songs),
                None => self.inv.playlists.push((name.clone(), songs.clone())),
            }
        }
        let (l, d) = transfer::new_marks(&g.liked, &g.disliked, &self.inv.liked, &self.inv.disliked);
        self.inv.liked.extend(l);
        self.inv.disliked.extend(d);
    }
}

// ----------------------------------------------------------- the computer's note ---

/// What a computer copied, left for the phone's app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gift {
    /// the computer's name
    pub from: String,
    /// the new songs, with their paths on the phone
    pub songs: Vec<Have>,
    /// the codes of songs that were there and got a lyrics file
    pub lyrics: Vec<String>,
    /// playlists, likes and dislikes, by the songs' codes there
    pub playlists: Vec<(String, Vec<String>)>,
    pub liked: Vec<String>,
    pub disliked: Vec<String>,
}

impl Gift {
    pub fn is_empty(&self) -> bool {
        self.songs.is_empty() && self.lyrics.is_empty() && self.playlists.is_empty() && self.liked.is_empty() && self.disliked.is_empty()
    }

    pub fn to_json(&self) -> String {
        let v = Obj::new()
            .put("format", GIFT_FORMAT)
            .put("version", VERSION)
            .put("from", self.from.as_str())
            .put("songs", Value::Array(self.songs.iter().map(Have::to_json).collect()))
            .put("lyrics", codes_json(&self.lyrics))
            .put("playlists", Value::Array(self.playlists.iter().map(|(n, c)| playlist_json(n, c)).collect()))
            .put("liked", codes_json(&self.liked))
            .put("disliked", codes_json(&self.disliked))
            .build();
        json::dumps(&v, json::Style::COMPACT)
    }

    pub fn from_json(text: &str) -> Option<Gift> {
        let v = json::parse(text).ok()?;
        if v.get("format").and_then(Value::as_str) != Some(GIFT_FORMAT) {
            return None;
        }
        let list = |k: &str| v.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        Some(Gift {
            from: v.get("from").and_then(Value::as_str).unwrap_or("").to_string(),
            // (a code is its path's, or a playlist could name another file than it says)
            songs: list("songs").iter().filter_map(Have::from_json).filter(|h| plain(&h.path) && song_hash(&h.path) == h.code).collect(),
            lyrics: codes_of(v.get("lyrics")),
            playlists: list("playlists")
                .iter()
                .map(|p| (p.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string(), codes_of(p.get("songs"))))
                .filter(|(n, _)| !n.is_empty())
                .collect(),
            liked: codes_of(v.get("liked")),
            disliked: codes_of(v.get("disliked")),
        })
    }

    /// What the app adds: the codes become paths of its library's songs (`library`) and of the
    /// new ones that lie there.
    pub fn arrivals<'a>(&self, library: impl Iterator<Item = &'a str>) -> Vec<Arrival> {
        let mut paths: HashMap<String, String> = library.map(|p| (song_hash(p), p.to_string())).collect();
        for h in self.songs.iter().filter(|h| Path::new(&h.path).is_file()) {
            paths.insert(h.code.clone(), h.path.clone());
        }
        let here = |codes: &[String]| codes.iter().filter_map(|c| paths.get(c).cloned()).collect::<Vec<_>>();
        let mut out: Vec<Arrival> = self.playlists.iter().map(|(n, c)| Arrival::Playlist(n.clone(), here(c))).collect();
        let (liked, disliked) = (here(&self.liked), here(&self.disliked));
        if !liked.is_empty() || !disliked.is_empty() {
            out.push(Arrival::Marks(liked, disliked));
        }
        out
    }
}

// ------------------------------------------------------------ the phone's side ---

/// The phone's shared folders of this app (`Android/media/<package>` of each storage) as this
/// module uses them.
#[derive(Clone, Debug, PartialEq)]
pub struct Tray {
    /// this module's folder
    pub dir: PathBuf,
    /// the storage it is on
    pub root: PathBuf,
}

impl Tray {
    /// From one of Android's `getExternalMediaDirs()`.
    pub fn of(media_dir: &Path) -> Option<Tray> {
        let root = media_dir.ancestors().nth(3)?;
        (media_dir == root.join(FOLDER[0]).join(FOLDER[1]).join(FOLDER[2])).then(|| Tray { dir: media_dir.join(FOLDER[3]), root: root.to_path_buf() })
    }

    /// The list for the computer about `folder` when that lies on this storage; `inv.songs` get
    /// their paths from the caller.
    pub fn shelf(&self, inv: Inventory, folder: &str, extensions: BTreeSet<String>) -> Option<Shelf> {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let below = real(Path::new(folder)).strip_prefix(real(&self.root)).ok()?.to_string_lossy().replace('\\', "/");
        Some(Shelf {
            inv,
            folder: folder.trim_end_matches('/').to_string(),
            below,
            root: self.root.to_string_lossy().into_owned(),
            extensions,
        })
    }

    fn files(&self, start: &str) -> Vec<(i64, PathBuf)> {
        let mut v: Vec<(i64, PathBuf)> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((stamp_of(&e.file_name().to_string_lossy(), start)?, e.path())))
            .collect();
        v.sort();
        v
    }

    /// Writes the list and removes the older ones.
    pub fn write(&self, shelf: &Shelf) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let old = self.files(SHELF_NAME);
        let (name, _) = name_of(SHELF_NAME, old.last().map(|o| o.0).unwrap_or(0));
        crate::keepfile::write(&self.dir.join(name), &shelf.to_json())?;
        for (_, p) in old {
            let _ = std::fs::remove_file(p);
        }
        Ok(())
    }

    /// Removes the lists (the songs go to another storage now).
    pub fn clear(&self) {
        for (_, p) in self.files(SHELF_NAME) {
            let _ = std::fs::remove_file(p);
        }
    }

    pub fn has_list(&self) -> bool {
        !self.files(SHELF_NAME).is_empty()
    }

    /// The notes a computer left, oldest first.  One that is still arriving cannot be read yet
    /// and comes with a later call; one that cannot be read after a day is removed.
    pub fn gifts(&self) -> Vec<(PathBuf, Gift)> {
        self.gifts_but(&HashSet::new())
    }

    /// `gifts()` without those in `known`, which are not read again.
    pub fn gifts_but(&self, known: &HashSet<PathBuf>) -> Vec<(PathBuf, Gift)> {
        let mut out = vec![];
        for (_, path) in self.files(GIFT_NAME).into_iter().filter(|f| !known.contains(&f.1)) {
            let gift = path.metadata().ok().filter(|m| m.is_file() && m.len() <= MAX_FILE).and_then(|_| std::fs::read_to_string(&path).ok()).and_then(|t| Gift::from_json(&t));
            match gift {
                Some(g) => out.push((path, g)),
                None => {
                    let old = path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 86_400);
                    if old {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
        out
    }
}

// ----------------------------------------------------------------- sentences ---

pub const NOT_CONNECTED: &str = "The phone is not connected by USB now, or its USB mode is not File transfer.";
pub const LOCKED: &str = "The phone does not show its files yet. Unlock it, tap the USB notification on it and choose File transfer.";
pub const NO_LIST: &str = "Universal Music Player 1.7 or later was not found on the phone. Install it there, open it once and let it manage all files.";
pub const NO_MUSIC_FOLDER: &str = "The phone's app has no music folder. On the phone, add one in Settings → Library.";
pub const IN_USE: &str = "Another program on this computer is using the phone. Close it (in a Linux file manager, eject the phone), then try again.";
pub const NOT_ALLOWED: &str = "This computer does not let programs use the phone's USB connection. On Linux, install your system's MTP support (libmtp) and connect the phone again.";
pub const REFUSED: &str = "The phone did not take this file.";
pub const UNPLUGGED: &str = "The USB connection to the phone was lost. Connect it again and choose File transfer on it.";
pub const SENTENCES: [&str; 8] = [NOT_CONNECTED, LOCKED, NO_LIST, NO_MUSIC_FOLDER, IN_USE, NOT_ALLOWED, REFUSED, UNPLUGGED];

/// A phone (or something else that shows files over USB) connected to this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Plugged {
    /// what it is opened by: its serial number, or else the USB port
    pub key: String,
    /// "Pixel 8 Pro"
    pub name: String,
}

#[cfg(not(target_os = "android"))]
pub mod cable;

/// A phone copies nothing to another one.
#[cfg(target_os = "android")]
pub mod cable {
    use super::*;
    use crate::transfer::{Order, Step, Summary};

    pub fn watch(_: impl FnMut(Vec<Plugged>) -> bool) {}

    pub fn inventory(_: &str) -> Result<Inventory, String> {
        Err(NOT_CONNECTED.into())
    }

    pub fn send(_: &str, _: &str, _: &Order, _: &std::sync::atomic::AtomicBool, _: &mut (dyn FnMut(Step) + Send)) -> (Summary, Result<(), String>) {
        (Summary::default(), Err(NOT_CONNECTED.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_found_on_the_storage() {
        let s = Shelf { folder: "/sdcard/Music".into(), below: "Music".into(), root: "/storage/emulated/0".into(), ..Default::default() };
        let place = |p: &str| s.place(p).map(|v| v.join("/"));
        assert_eq!(place("/sdcard/Music/A/1.flac").as_deref(), Some("Music/A/1.flac"));
        assert_eq!(place("/storage/emulated/0/Download/x.mp3").as_deref(), Some("Download/x.mp3"));
        assert_eq!(place("/storage/1234-5678/Music/x.mp3"), None);
        assert_eq!(place("/sdcard/Musical/x.mp3"), None);
        assert_eq!(place("/sdcard/Music/../x.mp3"), None);
    }

    #[test]
    fn a_note_says_only_what_its_paths_say() {
        let have = |p: &str, c: &str| Have { code: c.into(), path: p.into(), ..Default::default() };
        let good = have("/m/a.flac", &song_hash("/m/a.flac"));
        let g = Gift {
            from: "PC".into(),
            songs: vec![good.clone(), have("/m/b.flac", &song_hash("/m/c.flac")), have("/m/../d.flac", &song_hash("/m/../d.flac"))],
            playlists: vec![("P".into(), vec![good.code.clone(), "nonsense".into()]), (" ".into(), vec![])],
            ..Default::default()
        };
        let back = Gift::from_json(&g.to_json()).unwrap();
        assert_eq!((back.songs, back.playlists), (vec![good.clone()], vec![("P".into(), vec![good.code])]));
        assert!(Gift::from_json("{\"format\":\"universal-music-player-usb-gift\",\"songs\":[").is_none(), "it is still arriving");
        assert!(Gift::from_json("{}").is_none());
    }

    #[test]
    fn trays_are_android_media_folders() {
        let t = Tray::of(Path::new("/storage/emulated/0/Android/media/io.github.su2h1.universalmusicplayer")).unwrap();
        assert_eq!((t.root, t.dir.ends_with("usb")), (PathBuf::from("/storage/emulated/0"), true));
        assert!(Tray::of(Path::new("/x/y")).is_none());
        assert_eq!(stamp_of("library-123.json", SHELF_NAME), Some(123));
        assert_eq!(stamp_of("library-.json", SHELF_NAME).or(stamp_of("library-1.json.part", SHELF_NAME)), None);
    }
}
