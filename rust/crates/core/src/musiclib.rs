//! The music library of the player (2.0), the counterpart of
//! `realhires/musiclib.py`: the same `library.sqlite` (path, size, mtime_ns,
//! the track as JSON, and since 2.6 the date added), so both versions share the index.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{params, Connection};

use crate::json::{self, Obj as ObjectBuilder, Value};
use crate::paths::{abspath, file_name, parent};
use crate::playqueue::{number, Song};
use crate::probe::{probe, tag, AudioInfo};
use crate::pyunicode::casefold;
use crate::samename;
use crate::settings::Settings;

pub const LIBRARY_ENV: &str = "REALHIRES_LIBRARY";
pub const DB_NAME: &str = "library.sqlite";
/// 2: composer tags (older indexes are read again once); 3 (2.6): the date each song was
/// added (the column `added`, filled once for the songs already in the index)
pub const LIBRARY_VERSION: i64 = 3;
/// Indexes older than this are read again; version 3 only adds a column.
pub const REREAD_BELOW: i64 = 2;
/// Shorter listening is not written to the play history.
pub const MIN_LOGGED_SECONDS: f64 = 1.0;

pub fn default_path() -> PathBuf {
    std::env::var_os(LIBRARY_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::store::data_dir().join(DB_NAME))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    /// the file's own genre tag (`genre_field()`: with the ones from Wikipedia)
    pub genre: String,
    /// 2.65: the genres of its album on Wikipedia that the song does not have itself, joined by
    /// ", " (`wikigenres::apply()`); never written to the file
    pub wiki_genre: String,
    pub composer: String,
    pub disc: i64,
    pub track: i64,
    pub year: String,
    pub duration: f64,
    pub codec: String,
    pub sample_rate: i64,
    pub bits: i64,
    pub is_float: bool,
    pub is_lossy: bool,
    pub channels: i64,
    pub bit_rate: i64,
    pub size: i64,
    pub mtime_ns: i64,
    /// 2.6: when the song came into the library (Unix ns; 0 = not known).
    pub added: i64,
}

impl Track {
    pub fn display_title(&self) -> String {
        if self.title.is_empty() {
            crate::paths::stem(&self.path)
        } else {
            self.title.clone()
        }
    }

    pub fn display_artist(&self) -> String {
        if !self.artist.is_empty() {
            self.artist.clone()
        } else if !self.album_artist.is_empty() {
            self.album_artist.clone()
        } else {
            "Unknown Artist".into()
        }
    }

    pub fn display_album(&self) -> String {
        if !self.album.is_empty() {
            return self.album.clone();
        }
        let folder = file_name(&parent(&self.path));
        if folder.is_empty() {
            "Unknown Album".into()
        } else {
            folder
        }
    }

    /// Who the song's album is by: its album artist, else its artist.
    pub fn album_by(&self) -> String {
        if self.album_artist.is_empty() { self.display_artist() } else { self.album_artist.clone() }
    }

    /// The song's genres: those of its tag, and (2.65) those of its album on Wikipedia.  What
    /// is shown, grouped and compared goes by them; what is written to a file goes by `genre`.
    pub fn genre_field(&self) -> Cow<'_, str> {
        match (crate::pyunicode::strip(&self.genre), self.wiki_genre.as_str()) {
            (_, "") => Cow::Borrowed(&self.genre),
            ("", wiki) => Cow::Borrowed(wiki),
            (own, wiki) => Cow::Owned(format!("{own}, {wiki}")),
        }
    }

    pub fn song(&self) -> Song {
        Song {
            path: self.path.clone(),
            title: self.display_title(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            album_artist: self.album_artist.clone(),
            genre: self.genre_field().into_owned(),
            disc: self.disc,
            track: self.track,
            year: self.year.clone(),
        }
    }

    pub fn to_json(&self) -> Value {
        ObjectBuilder::new()
            .put("added", self.added)
            .put("album", self.album.as_str())
            .put("album_artist", self.album_artist.as_str())
            .put("artist", self.artist.as_str())
            .put("bit_rate", self.bit_rate)
            .put("bits", self.bits)
            .put("channels", self.channels)
            .put("codec", self.codec.as_str())
            .put("composer", self.composer.as_str())
            .put("disc", self.disc)
            .put("duration", self.duration)
            .put("genre", self.genre.as_str())
            .put("is_float", self.is_float)
            .put("is_lossy", self.is_lossy)
            .put("mtime_ns", self.mtime_ns)
            .put("path", self.path.as_str())
            .put("sample_rate", self.sample_rate)
            .put("size", self.size)
            .put("title", self.title.as_str())
            .put("track", self.track)
            .put_if("wiki_genre", !self.wiki_genre.is_empty(), || self.wiki_genre.as_str().into())
            .put("year", self.year.as_str())
            .build()
    }

    pub fn from_json(v: &Value) -> Option<Track> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let i = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
        let b = |k: &str| v.get(k).is_some_and(Value::truthy);
        Some(Track {
            path: v.get("path")?.as_str()?.to_string(),
            title: s("title"),
            artist: s("artist"),
            album: s("album"),
            album_artist: s("album_artist"),
            genre: s("genre"),
            wiki_genre: s("wiki_genre"),
            composer: s("composer"),
            disc: i("disc"),
            track: i("track"),
            year: s("year"),
            duration: v.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
            codec: s("codec"),
            sample_rate: i("sample_rate"),
            bits: i("bits"),
            is_float: b("is_float"),
            is_lossy: b("is_lossy"),
            channels: i("channels"),
            bit_rate: i("bit_rate"),
            size: i("size"),
            mtime_ns: i("mtime_ns"),
            added: i("added"),
        })
    }
}

/// "Hi-Res Lossless", "Lossless" or the codec with its bit rate.
pub fn quality(t: &Track) -> String {
    if t.is_lossy {
        let kbps = if t.bit_rate > 0 {
            format!(" {} kbps", crate::pyfmt::round_int(t.bit_rate as f64 / 1000.0))
        } else {
            String::new()
        };
        return format!("{}{kbps}", t.codec.to_uppercase());
    }
    let bits = if t.bits == 0 { 16 } else { t.bits };
    if t.sample_rate > 48000 || bits > 16 || t.is_float {
        "Hi-Res Lossless".into()
    } else {
        "Lossless".into()
    }
}

/// "24-bit/96 kHz"
pub fn resolution(t: &Track) -> String {
    if t.sample_rate == 0 {
        return String::new();
    }
    let khz = format!("{} kHz", crate::pyfmt::g(t.sample_rate as f64 / 1000.0));
    if t.is_lossy || t.bits == 0 {
        return khz;
    }
    format!("{}-bit{}/{khz}", t.bits, if t.is_float { " float" } else { "" })
}

/// The tooltip of a song's quality (the song tables' Quality column, which shows
/// `quality()`, the playback bar's badge and Details): the resolution and, for every
/// song that has one, the bit rate ("24-bit/96 kHz · 2,304 kbps", 2.5); for a lossy song
/// its codec, bit rate and sample rate ("MP3 · 320 kbps · 44.1 kHz") (Python
/// `quality_detail`).
pub fn quality_detail(t: &Track) -> String {
    if t.is_lossy {
        let mut parts = vec![t.codec.to_uppercase()];
        if t.bit_rate > 0 {
            parts.push(format!("{} kbps", crate::pyfmt::round_int(t.bit_rate as f64 / 1000.0)));
        }
        if t.sample_rate > 0 {
            parts.push(format!("{} kHz", crate::pyfmt::g(t.sample_rate as f64 / 1000.0)));
        }
        return parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ");
    }
    let r = resolution(t);
    let mut detail = if r.is_empty() { quality(t) } else { r };
    let kbps = crate::pyfmt::round_int(t.bit_rate as f64 / 1000.0);
    if t.bit_rate > 0 && kbps > 0 {
        detail += &format!(" · {} kbps", crate::stats::thousands(kbps));
    }
    detail
}

/// What a click on the Quality heading sorts by: the bit depth (lossy songs,
/// which have none, first), then the sample rate (then integer before float,
/// then the bit rate) (Python `quality_sort`).
pub fn quality_sort(t: &Track) -> (i64, i64, bool, i64) {
    (t.bits, t.sample_rate, t.is_float, t.bit_rate)
}

/// When a song came into the library (2.6, 1aa; Python `date_added`), in Unix nanoseconds:
/// the index's column `added`, decided once, when the index first records the file, and then
/// kept (writing its tags, cover or lyrics, Fix and renames by the app never change it).
/// `from_file` is for songs that were in the library before the index knew their date: the
/// songs of an index made by 2.5 or older (the migration) and every song of a library's first
/// reading.  Those take the file's creation time where the system records one (`created_ns`
/// > 0: Windows, macOS), else its modification time, never later than now.  Any other song is
/// new to a library already read: the moment it is first seen, `now_ns`.
pub fn date_added(created_ns: i64, mtime_ns: i64, now_ns: i64, from_file: bool) -> i64 {
    if from_file {
        for t in [created_ns, mtime_ns] {
            if t > 0 {
                return t.min(now_ns);
            }
        }
    }
    now_ns
}

/// A file's creation time in Unix nanoseconds where the system records one, Windows and
/// macOS; 0 elsewhere (Python `created_ns`: Linux's statx has one on some file systems, but
/// Python's `os.stat` does not read it, so neither does this).
pub fn created_ns(meta: &std::fs::Metadata) -> i64 {
    #[cfg(any(windows, target_os = "macos"))]
    {
        meta.created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = meta;
        0
    }
}

/// The time now in Unix nanoseconds.
pub fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

/// When `t` came into the library (Unix ns) for Recently Added, the Date added column and a
/// tab's "Days since added" (2.6; Python `added_of`): its `added`, or for a track the index
/// has not dated (made outside it) its modification time.
pub fn added_of(t: &Track) -> i64 {
    if t.added > 0 {
        t.added
    } else {
        t.mtime_ns
    }
}

/// When the newest song of an album came into the library (Python `album_added`).
pub fn album_added(a: &Album) -> i64 {
    a.tracks.iter().map(added_of).max().unwrap_or(0)
}

/// Recently Added (Python `recently_added`): the indexes of `albums` whose newest song came
/// into the library last first; albums added at the same moment keep their order (2.6: by
/// the date added, no longer by the files' modification time).
pub fn recently_added(albums: &[Album]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..albums.len()).collect();
    let newest: Vec<i64> = albums.iter().map(album_added).collect();
    order.sort_by(|a, b| newest[*b].cmp(&newest[*a]));
    order
}

pub fn track_from_info(info: &AudioInfo, size: i64, mtime_ns: i64) -> Track {
    let t = |k: &str| tag(&info.tags, k).unwrap_or("").to_string();
    let bits =
        if info.is_lossy { 0 } else { info.claimed_bits.map(i64::from).unwrap_or(if info.is_float { 32 } else { 0 }) };
    Track {
        path: info.path.clone(),
        title: t("title"),
        artist: t("artist"),
        album: t("album"),
        album_artist: t("album_artist"),
        genre: t("genre"),
        wiki_genre: String::new(),
        composer: t("composer"),
        disc: number(&t("disc")),
        track: number(&t("track")),
        year: t("date").chars().take(4).collect(),
        duration: info.duration.unwrap_or(0.0),
        codec: info.codec.clone(),
        sample_rate: info.sample_rate as i64,
        bits,
        is_float: info.is_float,
        is_lossy: info.is_lossy,
        channels: info.channels as i64,
        bit_rate: info.bit_rate.unwrap_or(0),
        size,
        mtime_ns,
        added: 0,
    }
}

/// The tags a library song carries by name (`track_from_info()`), as a scan result keeps them.
pub const SYNCED_TAGS: [&str; 6] = ["title", "artist", "album", "album_artist", "genre", "composer"];

/// 2.6.1: give the tags of a scan result `tags` the values the library read from the file
/// now (`SYNCED_TAGS`; an empty one is removed); whether any changed.  A song's tags edited
/// in the player left its scan result with the old names, and the lyrics window looked it
/// up (and filled in "Search with other names") with those.
pub fn sync_tags(tags: &mut crate::probe::Tags, t: &Track) -> bool {
    let mut changed = false;
    for key in SYNCED_TAGS {
        let now = match key {
            "title" => &t.title,
            "artist" => &t.artist,
            "album" => &t.album,
            "album_artist" => &t.album_artist,
            "genre" => &t.genre,
            _ => &t.composer,
        };
        let was = tag(tags, key).unwrap_or("");
        if was == now.as_str() {
            continue;
        }
        changed = true;
        tags.retain(|(k, _)| k != key);
        if !now.is_empty() {
            tags.push((key.to_string(), now.clone()));
        }
    }
    changed
}

/// 2.6 (1ab): the songs removed from the library (Remove from Library), shown again by
/// Settings → Library (Python `_HIDDEN_TABLE`, the same text).
const HIDDEN_TABLE: &str = "CREATE TABLE IF NOT EXISTS hidden (path TEXT PRIMARY KEY, since INTEGER);";

/// 2.38.1: the songs whose library folder was not connected at the last reading.  Their rows
/// stay (with the date added), and `tracks()` leaves them out until the folder is back.
const UNSEEN_TABLE: &str = "CREATE TABLE IF NOT EXISTS unseen (path TEXT PRIMARY KEY);";

/// 2.40: the days on which a song was on the screen in a For You mix (`recommend::day_of()`), per
/// profile ("": the first one), for `ignored()`.
const SHOWN_TABLE: &str = "CREATE TABLE IF NOT EXISTS shown (path TEXT, day TEXT, profile TEXT NOT NULL DEFAULT '', \
     PRIMARY KEY (path, day, profile));";
/// ... kept for this many days
pub const SHOWN_DAYS: f64 = 60.0;

const PLAYS_TABLE: &str = "CREATE TABLE IF NOT EXISTS plays (id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT, \
     started REAL, seconds REAL, duration REAL, title TEXT, artist TEXT, album TEXT, album_artist TEXT, genre TEXT, \
     year TEXT, composer TEXT);";

/// 2.4: where each song was played (`places`); older databases get the columns, their plays none.
pub const PLACE_COLUMNS: [&str; 6] =
    ["place_city", "place_region", "place_country", "place_country_code", "place_latitude", "place_longitude"];
const PLACE_TYPES: [&str; 6] = ["TEXT", "TEXT", "TEXT", "TEXT", "REAL", "REAL"];

fn add_place_columns(db: &Connection) -> rusqlite::Result<()> {
    let have: Vec<String> = {
        let mut st = db.prepare("PRAGMA table_info(plays)")?;
        let rows = st.query_map([], |r| r.get::<_, String>(1))?;
        rows.filter_map(Result::ok).collect()
    };
    for (name, kind) in PLACE_COLUMNS.iter().zip(PLACE_TYPES) {
        if !have.iter().any(|h| h == name) {
            db.execute(&format!("ALTER TABLE plays ADD COLUMN {name} {kind}"), [])?;
        }
    }
    Ok(())
}

fn stat(path: &str) -> Option<(i64, i64)> {
    crate::store::stat(path).ok()
}

/// (size, mtime_ns, creation time in ns or 0) of a file (Python's `os.stat` with `created_ns`).
fn file_times(path: &str) -> Option<(i64, i64, i64)> {
    let (size, mtime) = stat(path)?;
    let created = std::fs::metadata(path).map(|m| created_ns(&m)).unwrap_or(0);
    Some((size, mtime, created))
}

/// The index's `data` of a track (the same text in both versions).
fn track_json(t: &Track) -> String {
    let style = json::Style { indent: None, compact: false, ensure_ascii: false, sort_keys: true };
    json::dumps(&t.to_json(), style)
}

/// Add a column an older index lacks (another connection may just have added it).
fn add_column(db: &Connection, table: &str, name: &str, kind: &str) -> rusqlite::Result<()> {
    let have: Vec<String> = {
        let mut st = db.prepare(&format!("PRAGMA table_info({table})"))?;
        let rows = st.query_map([], |r| r.get::<_, String>(1))?;
        rows.filter_map(Result::ok).collect()
    };
    if !have.iter().any(|h| h == name) {
        if let Err(e) = db.execute(&format!("ALTER TABLE {table} ADD COLUMN {name} {kind}"), []) {
            if !e.to_string().contains("duplicate column") {
                return Err(e);
            }
        }
    }
    Ok(())
}

/// 2.24 (item 8): the condition that keeps the plays of the profile in use, its id being
/// parameter `n` (`profiles::plays_profile()`: "" for the first profile, whose plays have
/// none).  Renaming and forgetting songs touch every profile's plays.
fn whose(n: usize) -> String {
    format!("COALESCE(profile, '') = ?{n}")
}

/// The profile a new play is logged for: NULL for the first profile, as before 2.24.
fn profile_value() -> Option<String> {
    Some(crate::profiles::plays_profile()).filter(|p| !p.is_empty())
}

pub struct Library {
    pub path: PathBuf,
    db: Connection,
}

impl Library {
    pub fn open(path: Option<&Path>) -> rusqlite::Result<Library> {
        let path = path.map(Path::to_path_buf).unwrap_or_else(default_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let db = Connection::open(&path)?;
        db.busy_timeout(std::time::Duration::from_secs(30))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS tracks (path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, data TEXT, \
             added INTEGER);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);",
        )?;
        db.execute_batch(PLAYS_TABLE)?;
        db.execute_batch(HIDDEN_TABLE)?; // 2.6 (1ab): Remove from Library
        db.execute_batch(UNSEEN_TABLE)?; // 2.38.1: a library folder that is not connected
        db.execute_batch(SHOWN_TABLE)?; // 2.40: what the mixes showed
        add_place_columns(&db)?; // 2.4
        add_column(&db, "tracks", "added", "INTEGER")?; // 2.6
        add_column(&db, "plays", "profile", "TEXT")?; // 2.24 (item 8): whose play it is (NULL: the first profile's)
        let version: Option<String> =
            db.query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get(0)).ok();
        let version = version.map(|v| v.trim().parse::<i64>().unwrap_or(0));
        if version.is_some_and(|v| v < REREAD_BELOW) {
            db.execute("DELETE FROM tracks", [])?; // read every file again for the new tags
        }
        let lib = Library { path, db };
        if version.is_none_or(|v| v < LIBRARY_VERSION) {
            lib.date_old_songs()?; // 2.6: once, not at every opening
        }
        lib.db.execute("INSERT OR REPLACE INTO meta VALUES ('version', ?1)", params![LIBRARY_VERSION.to_string()])?;
        Ok(lib)
    }

    /// The migration of 2.6 (1aa; Python `_date_old_songs`): songs the index holds without a
    /// date added (an index of 2.5 or older) take the file's creation time where the system
    /// records one, else its current modification time (`date_added(.., true)`), once.
    fn date_old_songs(&self) -> rusqlite::Result<()> {
        let rows: Vec<(String, Option<i64>, String)> = {
            let mut st = self.db.prepare("SELECT path, mtime_ns, data FROM tracks WHERE added IS NULL OR added <= 0")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1).ok().flatten(), r.get(2).unwrap_or_default())))?;
            rows.filter_map(Result::ok).collect()
        };
        if rows.is_empty() {
            return Ok(());
        }
        let now = now_ns();
        let tx = self.db.unchecked_transaction()?;
        for (path, mtime, data) in rows {
            let added = match file_times(&path) {
                Some((_, m, created)) => date_added(created, m, now, true),
                // gone: the time the index has (the next reading drops it)
                None => date_added(0, mtime.unwrap_or(0), now, true),
            };
            let data = match json::parse(&data).ok().and_then(|v| Track::from_json(&v)) {
                Some(mut t) => {
                    t.added = added;
                    track_json(&t)
                }
                None => data,
            };
            self.db.execute("UPDATE tracks SET added = ?1, data = ?2 WHERE path = ?3", params![added, data, path])?;
        }
        tx.commit()
    }

    /// Log that `t` was listened to for `seconds` from `started` (Unix time),
    /// with a copy of its tags (Python `Library.add_play`), without a place.
    pub fn add_play(&self, t: &Track, started: f64, seconds: f64) -> bool {
        self.add_play_at(t, started, seconds, None)
    }

    /// `add_play()` with the place it was played at (2.4; Python's `place=`).
    pub fn add_play_at(&self, t: &Track, started: f64, seconds: f64, place: Option<&crate::places::Place>) -> bool {
        if seconds < MIN_LOGGED_SECONDS {
            return false;
        }
        let text = |f: fn(&crate::places::Place) -> &String| place.map(|p| f(p).clone());
        self.db
            .execute(
                &format!(
                    "INSERT INTO plays (path, started, seconds, duration, title, artist, album, album_artist, genre, \
                     year, composer, {}, profile) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, \
                     ?15, ?16, ?17, ?18)",
                    PLACE_COLUMNS.join(", ")
                ),
                params![
                    t.path,
                    started,
                    seconds,
                    t.duration,
                    t.display_title(),
                    t.artist,
                    t.album,
                    t.album_artist,
                    t.genre,
                    t.year,
                    t.composer,
                    text(|p| &p.city),
                    text(|p| &p.region),
                    text(|p| &p.country),
                    text(|p| &p.country_code),
                    place.and_then(|p| p.latitude),
                    place.and_then(|p| p.longitude),
                    profile_value()
                ],
            )
            .is_ok()
    }

    /// 2.8 (item 13): plays another computer logged (`librarydata::plan()`), each with the
    /// copy of the tags it was logged with and its place, if any; returns how many were added.
    pub fn add_plays(&self, plays: &[crate::stats::Play]) -> usize {
        self.add_plays_of(&crate::profiles::plays_profile(), plays)
    }

    /// 2.58: `add_plays()` to the history of any profile (its `profiles::plays_key()`).
    pub fn add_plays_of(&self, profile: &str, plays: &[crate::stats::Play]) -> usize {
        let Ok(tx) = self.db.unchecked_transaction() else { return 0 };
        let sql = format!(
            "INSERT INTO plays (path, started, seconds, duration, title, artist, album, album_artist, genre, year, \
             composer, {}, profile) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, \
             ?17, ?18)",
            PLACE_COLUMNS.join(", ")
        );
        let mut added = 0;
        for p in plays.iter().filter(|p| !p.path.is_empty() && p.started.is_finite()) {
            let place = p.place.as_ref();
            let text = |f: fn(&crate::places::Place) -> &String| place.map(|x| f(x).clone()).filter(|s| !s.is_empty());
            added += self
                .db
                .execute(
                    &sql,
                    params![
                        p.path,
                        p.started,
                        p.seconds,
                        p.duration,
                        p.title,
                        p.artist,
                        p.album,
                        p.album_artist,
                        p.genre,
                        p.year,
                        p.composer,
                        text(|x| &x.city),
                        text(|x| &x.region),
                        text(|x| &x.country),
                        text(|x| &x.country_code),
                        place.and_then(|x| x.latitude),
                        place.and_then(|x| x.longitude),
                        Some(profile).filter(|p| !p.is_empty())
                    ],
                )
                .unwrap_or(0);
        }
        let _ = tx.commit();
        added
    }

    /// 2.8 (item 13): the database itself, for the library data kept with a library
    /// (`librarydata`), which reads and writes the analysis tables in general.
    pub fn connection(&self) -> &Connection {
        &self.db
    }

    /// 2.8 (item 13): a library folder is now at another place on this computer (another
    /// drive letter): every row of every table kept under a path inside `old` (a folder,
    /// as `librarydata::clean_root()` gives it) follows to the same path inside `new`, as
    /// `rename_path()` does for one file.  Returns the number of rows moved.
    pub fn rename_root(&self, old: &str, new: &str) -> usize {
        let pairs = self.paths_inside(old, new);
        // the write lock first (2.13, as in refresh()): rename_path() reads before it writes
        if self.db.execute_batch("BEGIN IMMEDIATE").is_err() {
            return 0;
        }
        let moved = pairs.iter().map(|(a, b)| self.rename_path(a, b)).sum();
        if self.db.execute_batch("COMMIT").is_err() {
            let _ = self.db.execute_batch("ROLLBACK");
            return 0;
        }
        moved
    }

    /// (path, its path inside `new`) of every path the tables keep inside `old`.
    fn paths_inside(&self, old: &str, new: &str) -> Vec<(String, String)> {
        let names = |sql: &str, column: usize| -> Vec<String> {
            let Ok(mut st) = self.db.prepare(sql) else { return vec![] };
            let rows = st.query_map([], |r| r.get::<_, String>(column));
            rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
        };
        let mut seen = std::collections::BTreeSet::new();
        for table in names("SELECT name FROM sqlite_master WHERE type = 'table'", 0) {
            let quoted = format!("\"{}\"", table.replace('"', "\"\""));
            if table.starts_with("sqlite_") || !names(&format!("PRAGMA table_info({quoted})"), 1).iter().any(|c| c == "path") {
                continue;
            }
            for p in names(&format!("SELECT DISTINCT path FROM {quoted}"), 0) {
                if crate::librarydata::rel_of(old, &p).is_some() {
                    seen.insert(p);
                }
            }
        }
        seen.into_iter()
            .filter_map(|p| {
                let n = crate::librarydata::rel_of(old, &p).and_then(|r| crate::librarydata::join(new, &r))?;
                Some((p, n))
            })
            .collect()
    }

    /// 2.6 (1e): how often a song was played and when it started last (Unix seconds), for
    /// the File tab of Properties: (0, None) for a song never played.
    pub fn song_plays(&self, path: &str) -> (i64, Option<f64>) {
        self.db
            .query_row(&format!("SELECT COUNT(*), MAX(started) FROM plays WHERE path = ?1 AND {}", whose(2)), params![path, crate::profiles::plays_profile()], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<f64>>(1)?))
            })
            .unwrap_or((0, None))
    }

    /// 2.35: how often each song was played by the profile in use (path -> plays; songs
    /// never played are left out), for the Albums and Artists pages sorted by plays.
    pub fn play_counts(&self) -> HashMap<String, i64> {
        let q = format!("SELECT path, COUNT(*) FROM plays WHERE {} GROUP BY path", whose(1));
        let Ok(mut st) = self.db.prepare(&q) else { return HashMap::new() };
        let rows = st.query_map(params![crate::profiles::plays_profile()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)));
        rows.map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// The plays that started in [since, until), oldest first, each with its
    /// place (None for plays logged without one, as every play before 2.4).
    pub fn plays(&self, since: f64, until: Option<f64>) -> Vec<crate::stats::Play> {
        self.plays_of(&crate::profiles::plays_profile(), since, until)
    }

    /// 2.28: the plays of any profile (its `profiles::plays_key()`), as `plays()` gives those
    /// of the profile in use: each profile's stats in Settings → Profiles.
    pub fn plays_of(&self, profile: &str, since: f64, until: Option<f64>) -> Vec<crate::stats::Play> {
        let q = format!(
            "SELECT path, started, seconds, duration, title, artist, album, album_artist, genre, year, composer, {} \
             FROM plays WHERE started >= ?1 AND started < ?2 AND {} ORDER BY started, id",
            PLACE_COLUMNS.join(", "),
            whose(3)
        );
        let Ok(mut st) = self.db.prepare(&q) else { return vec![] };
        let s = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).ok().flatten().unwrap_or_default();
        let rows = st.query_map(params![since, until.unwrap_or(f64::INFINITY), profile], |r| {
            let o = |i: usize| r.get::<_, Option<String>>(i).ok().flatten();
            let n = |i: usize| r.get::<_, Option<f64>>(i).ok().flatten().map(crate::json::Value::Float);
            let place = match (o(11), o(12), o(13)) {
                (None, None, None) => None,
                (city, region, country) => crate::places::make_place(
                    &city.unwrap_or_default(),
                    &region.unwrap_or_default(),
                    &country.unwrap_or_default(),
                    &o(14).unwrap_or_default(),
                    n(15).as_ref(),
                    n(16).as_ref(),
                ),
            };
            Ok(crate::stats::Play {
                path: s(r, 0),
                started: r.get(1)?,
                seconds: r.get(2)?,
                duration: r.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                title: s(r, 4),
                artist: s(r, 5),
                album: s(r, 6),
                album_artist: s(r, 7),
                genre: s(r, 8),
                year: s(r, 9),
                composer: s(r, 10),
                place,
            })
        });
        rows.map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// 2.58: changes whenever a play of a profile (its `profiles::plays_key()`) is added or taken
    /// away: how many there are, and the number of the newest.
    pub fn plays_mark(&self, profile: &str) -> (i64, i64) {
        let q = format!("SELECT COUNT(*), COALESCE(MAX(id), 0) FROM plays WHERE {}", whose(1));
        self.db.query_row(&q, params![profile], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or_default()
    }

    /// When the oldest logged play started (None without plays): Most Played's
    /// period control goes back no further (2.5; Python `first_play`).
    pub fn first_play(&self) -> Option<f64> {
        self.db
            .query_row(&format!("SELECT MIN(started) FROM plays WHERE {}", whose(1)), params![crate::profiles::plays_profile()], |r| {
                r.get::<_, Option<f64>>(0)
            })
            .ok()
            .flatten()
    }

    /// Clear the place of every play (2.4, Settings → Forget play locations…);
    /// the plays stay.  Returns how many plays had one.
    pub fn forget_places(&self) -> usize {
        let set = PLACE_COLUMNS.iter().map(|c| format!("{c} = NULL")).collect::<Vec<_>>().join(", ");
        let any = PLACE_COLUMNS.iter().map(|c| format!("{c} IS NOT NULL")).collect::<Vec<_>>().join(" OR ");
        self.db
            .execute(&format!("UPDATE plays SET {set} WHERE ({any}) AND {}", whose(1)), params![crate::profiles::plays_profile()])
            .unwrap_or(0)
    }

    /// How many plays have a place.
    pub fn places_count(&self) -> usize {
        let any = PLACE_COLUMNS.iter().map(|c| format!("{c} IS NOT NULL")).collect::<Vec<_>>().join(" OR ");
        self.db
            .query_row(&format!("SELECT COUNT(*) FROM plays WHERE ({any}) AND {}", whose(1)), params![crate::profiles::plays_profile()], |r| {
                r.get::<_, i64>(0)
            })
            .map(|n| n as usize)
            .unwrap_or(0)
    }

    /// The songs played last, newest first, each once.
    pub fn recently_played(&self, limit: usize) -> Vec<String> {
        let Ok(mut st) = self.db.prepare(&format!(
            "SELECT path, MAX(started) AS last FROM plays WHERE {} GROUP BY path ORDER BY last DESC, path LIMIT ?1",
            whose(2)
        )) else {
            return vec![];
        };
        st.query_map(params![limit as i64, crate::profiles::plays_profile()], |r| r.get::<_, String>(0))
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// 2.39: the songs of the last `limit` plays, newest last (shuffle's No repeats within N
    /// songs after a start of the app).
    pub fn last_plays(&self, limit: usize) -> Vec<String> {
        let q = format!("SELECT path FROM plays WHERE {} ORDER BY started DESC, id DESC LIMIT ?1", whose(2));
        let Ok(mut st) = self.db.prepare(&q) else { return vec![] };
        let mut out: Vec<String> = st
            .query_map(params![limit as i64, crate::profiles::plays_profile()], |r| r.get::<_, String>(0))
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default();
        out.reverse();
        out
    }

    /// 2.40: these songs were on the screen in a For You mix today (once a day each); what is
    /// older than `SHOWN_DAYS` goes.
    pub fn add_shown(&self, paths: &[String], now: f64) {
        let (day, who) = (crate::recommend::day_of(now), crate::profiles::plays_profile());
        if self.db.execute_batch("BEGIN IMMEDIATE").is_err() {
            return;
        }
        for p in paths {
            let _ = self.db.execute("INSERT OR IGNORE INTO shown (path, day, profile) VALUES (?1, ?2, ?3)", params![p, day, who]);
        }
        let _ = self.db.execute("DELETE FROM shown WHERE day < ?1", params![crate::recommend::day_of(now - SHOWN_DAYS * 86400.0)]);
        if self.db.execute_batch("COMMIT").is_err() {
            let _ = self.db.execute_batch("ROLLBACK");
        }
    }

    /// 2.40: on how many of the last `SHOWN_DAYS` days, today not among them, the profile in use
    /// saw each song in a mix (`recommend::Known::ignored`).  A song that was played leaves New
    /// For You, and Rediscover for `recommend::REDISCOVER_DAYS` days, so the ones still suggested
    /// were not.
    pub fn ignored(&self, now: f64) -> std::collections::HashMap<String, u32> {
        let q = "SELECT path, COUNT(*) FROM shown WHERE profile = ?1 AND day < ?2 AND day >= ?3 GROUP BY path";
        let Ok(mut st) = self.db.prepare(q) else { return Default::default() };
        let day = crate::recommend::day_of;
        st.query_map(params![crate::profiles::plays_profile(), day(now), day(now - SHOWN_DAYS * 86400.0)], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// Forget the plays of the profile in use (2.24: the other profiles keep theirs), and what
    /// the mixes showed it (2.40).
    pub fn clear_history(&self) -> usize {
        let _ = self.db.execute("DELETE FROM shown WHERE profile = ?1", params![crate::profiles::plays_profile()]);
        self.db.execute(&format!("DELETE FROM plays WHERE {}", whose(1)), params![crate::profiles::plays_profile()]).unwrap_or(0)
    }

    /// 2.24 (item 8): forget the plays of a profile that was deleted (never the first's).
    pub fn delete_profile_plays(&self, id: &str) -> usize {
        if id.is_empty() || id == crate::profiles::FIRST {
            return 0;
        }
        let _ = self.db.execute("DELETE FROM shown WHERE profile = ?1", params![id]); // 2.40
        self.db.execute("DELETE FROM plays WHERE profile = ?1", params![id]).unwrap_or(0)
    }

    /// Every song of the index but the hidden ones (2.6, Remove from Library) and those whose
    /// library folder is not connected (2.38.1).
    pub fn tracks(&self) -> Vec<Track> {
        let Ok(mut st) = self
            .db
            .prepare(
                "SELECT data, added FROM tracks WHERE path NOT IN (SELECT path FROM hidden) \
                 AND path NOT IN (SELECT path FROM unseen) ORDER BY path",
            )
        else {
            return vec![];
        };
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1).ok().flatten())));
        let Ok(rows) = rows else { return vec![] };
        rows.filter_map(|r| r.ok())
            .filter_map(|(d, added)| {
                let mut t = Track::from_json(&json::parse(&d).ok()?)?;
                if let Some(a) = added.filter(|a| *a > 0) {
                    t.added = a; // the column is what counts
                }
                Some(t)
            })
            .collect()
    }

    /// Write `t` into the index (Python `Library.put`).  A song the index already has keeps
    /// its date added (2.6): its tags, cover or lyrics written, Fix and a re-read never move
    /// it in Recently Added; a new one takes `t.added`, or now.  Returns the track as written.
    pub fn put(&self, t: &Track) -> Track {
        let mut t = t.clone();
        let kept: Option<i64> = self
            .db
            .query_row("SELECT added FROM tracks WHERE path = ?1", params![t.path], |r| r.get::<_, Option<i64>>(0))
            .ok()
            .flatten();
        if let Some(a) = kept.filter(|a| *a > 0) {
            t.added = a;
        } else if t.added <= 0 {
            t.added = now_ns();
        }
        let _ = self.db.execute(
            "INSERT OR REPLACE INTO tracks (path, size, mtime_ns, data, added) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![t.path, t.size, t.mtime_ns, track_json(&t), t.added],
        );
        let _ = self.db.execute("DELETE FROM unseen WHERE path = ?1", params![t.path]);
        t
    }

    /// Bring the library up to date with `found` (Python `Library.refresh`).  2.38.1: the songs
    /// of a folder that is not connected stay in the index, out of sight, instead of being
    /// forgotten and returning with a new date added.
    pub fn refresh(
        &mut self,
        found: &LibraryFiles,
        jobs: usize,
        progress: &mut dyn FnMut(usize, usize),
        stop: Option<&AtomicBool>,
    ) -> Vec<Track> {
        let files: Vec<String> = found.files.iter().map(|f| abspath(f)).collect();
        let wanted: std::collections::HashSet<&String> = files.iter().collect();
        let mut known: HashMap<String, (i64, i64)> = HashMap::new();
        if let Ok(mut st) = self.db.prepare("SELECT path, size, mtime_ns FROM tracks") {
            if let Ok(rows) =
                st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
            {
                for (p, s, m) in rows.flatten() {
                    known.insert(p, (s, m));
                }
            }
        }
        let first = known.is_empty(); // 2.6: a library's first reading dates its songs by their files
        let (unseen, gone): (Vec<&String>, Vec<&String>) =
            known.keys().filter(|p| !wanted.contains(p)).partition(|p| found.out_of_reach(p));
        let now = now_ns();
        // a song the index has keeps its date added (put()); a new one is dated now
        let todo: Vec<(String, i64, i64, i64)> = files
            .iter()
            .filter_map(|f| file_times(f).map(|(s, m, c)| (f.clone(), s, m, c)))
            .filter(|(f, s, m, _)| known.get(f) != Some(&(*s, *m)))
            .map(|(f, s, m, c)| {
                let added = if known.contains_key(&f) { 0 } else { date_added(c, m, now, first) };
                (f, s, m, added)
            })
            .collect();
        let results = crate::fix::run_parallel(&todo, jobs.max(1), |(path, size, mtime, added)| {
            if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                return None;
            }
            probe(path).ok().map(|info| Track { added: *added, ..track_from_info(&info, *size, *mtime) })
        });
        // 2.13: the write lock is taken first (BEGIN IMMEDIATE, which waits for another writer).
        // A deferred transaction that has read cannot take it while another connection writes:
        // SQLite answers SQLITE_BUSY at once, without waiting, and the songs just read were lost
        // (a Windows runner's library update missed two new songs while the library data check
        // opened the library).  The files are read before, so the lock is held only for the writes.
        let began = self.db.execute_batch("BEGIN IMMEDIATE").is_ok();
        for p in gone {
            let _ = self.db.execute("DELETE FROM tracks WHERE path = ?1", params![p]);
        }
        let _ = self.db.execute("DELETE FROM unseen", []);
        for p in &unseen {
            let _ = self.db.execute("INSERT OR IGNORE INTO unseen (path) VALUES (?1)", params![p]);
        }
        for (i, t) in results.into_iter().enumerate() {
            if let Some(t) = t {
                self.put(&t);
            }
            progress(i + 1, todo.len());
        }
        if began && self.db.execute_batch("COMMIT").is_err() {
            let _ = self.db.execute_batch("ROLLBACK");
        }
        if !unseen.is_empty() {
            crate::applog::info(
                "library",
                &format!(
                    "{} songs are out of reach, because their folder is not connected; they return with it. Folders: {}",
                    unseen.len(),
                    if found.away.is_empty() { "a part of one".to_string() } else { found.away.join("; ") }
                ),
            );
        }
        self.tracks()
    }

    /// A file was renamed by the app (2.5, Tag Tools; Python `Library.rename_path`):
    /// everything kept under its path follows it to the new one, in every table of the
    /// database that has a `path` column (the index with the song's date added, the play
    /// history, the moods, the MusicBrainz log, and tables added later).  A row another file left behind under
    /// the new path gives way.  Returns the number of rows moved.
    pub fn rename_path(&self, old: &str, new: &str) -> usize {
        if old.is_empty() || new.is_empty() || old == new {
            return 0;
        }
        let names = |sql: &str, column: usize| -> Vec<String> {
            let Ok(mut st) = self.db.prepare(sql) else { return vec![] };
            let rows = st.query_map([], |r| r.get::<_, String>(column));
            rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
        };
        let mut moved = 0;
        for table in names("SELECT name FROM sqlite_master WHERE type = 'table'", 0) {
            let quoted = format!("\"{}\"", table.replace('"', "\"\""));
            if table.starts_with("sqlite_") || !names(&format!("PRAGMA table_info({quoted})"), 1).iter().any(|c| c == "path") {
                continue;
            }
            let sql = format!("UPDATE OR REPLACE {quoted} SET path = ?1 WHERE path = ?2");
            moved += self.db.execute(&sql, params![new, old]).unwrap_or(0);
        }
        // the index keeps the path inside the track too
        let data: Option<String> = self.db.query_row("SELECT data FROM tracks WHERE path = ?1", params![new], |r| r.get(0)).ok();
        if let Some(mut t) = data.and_then(|d| json::parse(&d).ok()).and_then(|v| Track::from_json(&v)) {
            t.path = new.to_string();
            self.put(&t);
        }
        moved
    }

    /// Remove from Library (2.6, 1ab; Python `Library.hide`): the songs stay on the disk but
    /// the player no longer shows them (`tracks()` leaves them out) until `unhide()`.
    /// Returns how many were new.
    pub fn hide(&self, paths: &[String], now_ns: Option<i64>) -> usize {
        let now = now_ns.unwrap_or_else(self::now_ns);
        let mut seen = std::collections::HashSet::new();
        paths
            .iter()
            .filter(|p| !p.is_empty() && seen.insert(p.as_str()))
            .map(|p| self.db.execute("INSERT OR IGNORE INTO hidden (path, since) VALUES (?1, ?2)", params![p, now]).unwrap_or(0))
            .sum()
    }

    /// Bring hidden songs back (Settings → Library); returns how many were hidden.
    pub fn unhide(&self, paths: &[String]) -> usize {
        let mut seen = std::collections::HashSet::new();
        paths
            .iter()
            .filter(|p| seen.insert(p.as_str()))
            .map(|p| self.db.execute("DELETE FROM hidden WHERE path = ?1", params![p]).unwrap_or(0))
            .sum()
    }

    pub fn hidden_paths(&self) -> Vec<String> {
        let Ok(mut st) = self.db.prepare("SELECT path FROM hidden ORDER BY path") else { return vec![] };
        st.query_map([], |r| r.get::<_, String>(0)).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// The hidden songs, by title, artist and path: as the index knows them, or only by
    /// their path when it no longer has them (the file is gone or not read yet).
    pub fn hidden(&self) -> Vec<Track> {
        let Ok(mut st) = self
            .db
            .prepare("SELECT h.path, t.data, t.added FROM hidden h LEFT JOIN tracks t ON t.path = h.path ORDER BY h.path")
        else {
            return vec![];
        };
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2).ok().flatten()))
        });
        let Ok(rows) = rows else { return vec![] };
        let mut out: Vec<Track> = rows
            .filter_map(|r| r.ok())
            .map(|(path, data, added)| {
                match data.as_deref().filter(|d| !d.is_empty()).and_then(|d| json::parse(d).ok()).and_then(|v| Track::from_json(&v)) {
                    Some(mut t) => {
                        t.path = path;
                        if let Some(a) = added.filter(|a| *a > 0) {
                            t.added = a;
                        }
                        t
                    }
                    None => Track { path, ..Track::default() },
                }
            })
            .collect();
        sort_songs(&mut out);
        out
    }

    /// Delete Song… (2.6, 1ab; Python `Library.forget`): the index forgets these songs, in
    /// every table of the database with a `path` column (the index with the date added,
    /// the moods, the loudness, the MusicBrainz log, the hidden list, tables added later)
    /// except the play history, so Your Stats does not change.  Returns the rows removed.
    pub fn forget(&self, paths: &[String]) -> usize {
        let mut seen = std::collections::HashSet::new();
        let gone: Vec<&String> = paths.iter().filter(|p| !p.is_empty() && seen.insert(p.as_str())).collect();
        if gone.is_empty() {
            return 0;
        }
        let names = |sql: &str, column: usize| -> Vec<String> {
            let Ok(mut st) = self.db.prepare(sql) else { return vec![] };
            let rows = st.query_map([], |r| r.get::<_, String>(column));
            rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
        };
        let mut n = 0;
        for table in names("SELECT name FROM sqlite_master WHERE type = 'table'", 0) {
            let quoted = format!("\"{}\"", table.replace('"', "\"\""));
            if table.starts_with("sqlite_")
                || table == "plays"
                || !names(&format!("PRAGMA table_info({quoted})"), 1).iter().any(|c| c == "path")
            {
                continue;
            }
            let sql = format!("DELETE FROM {quoted} WHERE path = ?1");
            for p in &gone {
                n += self.db.execute(&sql, params![p]).unwrap_or(0);
            }
        }
        n
    }

    /// The file's tags changed but its audio did not (2.50.3: its information, lyrics or cover
    /// were written into it): its moods and measured loudness stay under its new size and time,
    /// as `ResultStore::retag()` keeps its Quality Check results, so it is not analysed again
    /// here or on the other computers of its library folder.  A song only noted for its
    /// ReplayGain tags is looked at again, because those may be what changed.  Returns the
    /// rows kept.
    pub fn retag(&self, path: &str, old_size: i64, old_mtime_ns: i64) -> usize {
        let path = abspath(path);
        let Some((size, mtime)) = stat(&path) else { return 0 };
        ["UPDATE moods SET size = ?1, mtime_ns = ?2 WHERE path = ?3 AND size = ?4 AND mtime_ns = ?5",
         "UPDATE loudness SET size = ?1, mtime_ns = ?2 WHERE path = ?3 AND size = ?4 AND mtime_ns = ?5 AND tagged = 0"]
            .iter()
            .map(|sql| self.db.execute(sql, params![size, mtime, path, old_size, old_mtime_ns]).unwrap_or(0)) // (0: no such table yet)
            .sum()
    }

    /// A file was changed by Real-Hi-Res (lyrics embedded, fixed, tags written): read it
    /// again.  Its date added stays (`put()`).
    pub fn update_file(&self, path: &str) {
        if let (Some((size, mtime)), Ok(info)) = (stat(path), probe(path)) {
            self.put(&track_from_info(&info, size, mtime));
        }
    }
}

/// What a reading of the library folders found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryFiles {
    /// every audio file in the library folders
    pub files: Vec<String>,
    /// the library folders of the settings
    pub folders: Vec<String>,
    /// 2.38.1: those of them whose songs cannot be seen now (a drive or network share that is
    /// not connected)
    pub away: Vec<String>,
}

impl LibraryFiles {
    /// Whether a song of the index that was not found is only out of reach: its library folder
    /// is away, or the file cannot be asked for (which is another answer than "no such file").
    fn out_of_reach(&self, path: &str) -> bool {
        let inside = |folders: &[String]| folders.iter().any(|f| crate::librarydata::rel_of(f, path).is_some());
        if inside(&self.away) {
            return true;
        }
        inside(&self.folders)
            && std::fs::metadata(path)
                .is_err_and(|e| !matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory))
    }
}

/// Whether nothing of a library folder can be seen: it is missing or cannot be read, or it is
/// empty, as the folder a drive is mounted at is without the drive.
fn is_away(folder: &str) -> bool {
    std::fs::read_dir(folder).map_or(true, |mut entries| !matches!(entries.next(), Some(Ok(_))))
}

/// Every audio file in the library folders, and the folders that are not connected.
pub fn library_files(cfg: &Settings) -> LibraryFiles {
    let folders: Vec<String> = cfg.library_folders.iter().filter(|f| !f.is_empty()).map(|f| abspath(f)).collect();
    let before: Vec<&String> = folders.iter().filter(|f| is_away(f)).collect();
    let here: Vec<String> = folders.iter().filter(|f| !before.contains(f)).cloned().collect();
    let files = if here.is_empty() { vec![] } else { crate::paths::collect(&here, true, &cfg.extension_set(), &mut |_| {}) };
    // asked again after the reading, for a drive taken out in the middle of it
    let away = folders.iter().filter(|f| before.contains(f) || is_away(f)).cloned().collect();
    LibraryFiles { files, folders, away }
}

// ---------------------------------------------------------------- browsing ---

pub fn sort_songs(tracks: &mut [Track]) {
    tracks.sort_by(|a, b| {
        (casefold(&a.display_title()), casefold(&a.display_artist()), &a.path).cmp(&(
            casefold(&b.display_title()),
            casefold(&b.display_artist()),
            &b.path,
        ))
    });
}

#[derive(Clone, Debug)]
pub struct Album {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub year: String,
    pub genre: String,
    pub tracks: Vec<Track>,
}

pub fn albums(tracks: &[Track]) -> Vec<Album> {
    let mut groups: Vec<(String, Vec<Track>)> = vec![];
    let mut index: HashMap<String, usize> = HashMap::new();
    for t in tracks {
        let key = t.song().album_key();
        match index.get(&key) {
            Some(i) => groups[*i].1.push(t.clone()),
            None => {
                index.insert(key.clone(), groups.len());
                groups.push((key, vec![t.clone()]));
            }
        }
    }
    let n = |x: i64| if x == 0 { 9999 } else { x };
    let mut out: Vec<Album> = groups
        .into_iter()
        .map(|(key, mut ts)| {
            ts.sort_by(|a, b| {
                (n(a.disc), n(a.track), casefold(&a.display_title()), &a.path).cmp(&(
                    n(b.disc),
                    n(b.track),
                    casefold(&b.display_title()),
                    &b.path,
                ))
            });
            let first = &ts[0];
            Album {
                key,
                title: first.display_album(),
                artist: first.album_by(),
                year: ts.iter().find(|t| !t.year.is_empty()).map(|t| t.year.clone()).unwrap_or_default(),
                genre: ts.iter().map(Track::genre_field).find(|g| !g.is_empty()).map(Cow::into_owned).unwrap_or_default(),
                tracks: ts,
            }
        })
        .collect();
    out.sort_by(|a, b| (casefold(&a.title), casefold(&a.artist)).cmp(&(casefold(&b.title), casefold(&b.artist))));
    out
}

#[derive(Clone, Debug)]
pub struct Group {
    pub name: String,
    pub tracks: Vec<Track>,
}

fn group_by(tracks: &[Track], name_of: impl Fn(&Track) -> String) -> Vec<Group> {
    let mut groups: Vec<Group> = vec![];
    let mut index: HashMap<String, usize> = HashMap::new();
    for t in tracks {
        let name = name_of(t);
        let key = casefold(crate::pyunicode::strip(&name));
        match index.get(&key) {
            Some(i) => groups[*i].tracks.push(t.clone()),
            None => {
                index.insert(key, groups.len());
                groups.push(Group { name, tracks: vec![t.clone()] });
            }
        }
    }
    for g in groups.iter_mut() {
        sort_songs(&mut g.tracks);
    }
    groups.sort_by_key(|g| casefold(&g.name));
    groups
}

// ------------------------------------------------- several artists in one ---
// 2.1 (Python musiclib "several artists in one"): ';' and "feat."/"ft."/"featuring" always
// separate artists; ", ", " & ", " x " and " / " only when one of the names they give is an
// artist of the library on its own (`known_artists()`).  Separator letters match in any case
// (ASCII only).  2.6.1 (the user's ask): the Japanese comma "、" and the full-width "，", "＆"
// and "／" separate the same way, with or without spaces around them ("X、Y").

//
// 2.31 (issue #13 item 34, the user's reports of 2026-12-13: "x (feat. y)" left y without a
// link, and "25時、ナイトコードで。 feat. 朝比奈まふゆ&暁山瑞希&初音ミク" was one artist): "feat.",
// "ft." and "featuring" are found as words however the field writes them (`always_spans()`):
// after any space (a full-width or no-break one too) or none at all after a letter that is
// not ASCII ("…で。feat.X"), with or without a space after the full stop, in full-width
// letters, and in any bracket ("( )", "[ ]", "（ ）", "［ ］", "【 】"), whose closing bracket
// ends the featured artists.  A bare "&" separates as " & " and "＆" do, except between two
// ASCII letters or digits ("R&B", "AT&T").

/// The separators that are only tried where one of the names they give is an artist of the
/// library on its own (and always among featured artists).
pub const MAYBE_SEPARATORS: [&str; 9] = [", ", " & ", " x ", " / ", "、", "，", "＆", "／", "&"];

/// The words that make the artists after them featured ones, longest first: "feat." and
/// "ft." also count without their full stop when a space follows.
const FEAT_WORDS: [&str; 3] = ["featuring", "feat", "ft"];

/// The closing bracket of an opening one a featured part may start with.
fn closing_bracket(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '（' => Some('）'),
        '［' => Some('］'),
        '【' => Some('】'),
        _ => None,
    }
}

/// `c` as ASCII where it is a full-width form of an ASCII character ("Ｆ", "．").
fn ascii_form(c: char) -> char {
    match c as u32 {
        0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// How many characters a featuring word at `i` takes ("feat." with its full stop, and the
/// spaces after it), or None where there is none: the word must not follow an ASCII letter
/// or digit ("Defeat.", "Daft Punk"), and without a full stop a space must follow it.
fn feat_word_at(chars: &[char], i: usize) -> Option<usize> {
    if i > 0 && ascii_form(chars[i - 1]).is_ascii_alphanumeric() {
        return None;
    }
    for word in FEAT_WORDS {
        let w: Vec<char> = word.chars().collect();
        let m = w.len();
        if i + m > chars.len() || !chars[i..i + m].iter().zip(&w).all(|(c, x)| ascii_form(*c).to_ascii_lowercase() == *x) {
            continue;
        }
        let mut j = i + m;
        if j < chars.len() && ascii_form(chars[j]) == '.' && word != "featuring" {
            j += 1;
        } else if j >= chars.len() || !chars[j].is_whitespace() {
            continue;
        }
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        return Some(j - i);
    }
    None
}

/// The pieces of an artist field between the separators that always separate artists (';'
/// and the featuring words of `feat_word_at()`), as ranges of its characters, each with
/// whether it is featured (it follows a featuring word rather than ';' or the start).  A
/// featuring word right after an opening bracket takes the bracket (and the spaces before
/// it) with it, and the matching closing bracket ends the featured piece; what follows it is
/// a piece of its own again.
fn always_spans(chars: &[char]) -> Vec<(usize, usize, bool)> {
    let n = chars.len();
    let (mut out, mut start, mut featured, mut i) = (vec![], 0usize, false, 0usize);
    // the featured piece's brackets: (opening, closing, depth of brackets opened inside it)
    let mut bracket: Option<(char, char, usize)> = None;
    while i < n {
        let c = chars[i];
        if c == ';' {
            out.push((start, i, featured));
            (i, start, featured, bracket) = (i + 1, i + 1, false, None);
            continue;
        }
        if let Some((open, close, depth)) = bracket.as_mut() {
            if c == *open {
                *depth += 1;
            } else if c == *close {
                if *depth == 0 {
                    out.push((start, i, featured));
                    (i, start, featured, bracket) = (i + 1, i + 1, false, None);
                    continue;
                }
                *depth -= 1;
            }
        }
        if bracket.is_none() {
            if let Some(len) = feat_word_at(chars, i) {
                // the separator starts with the spaces before it, and an opening bracket
                let mut a = i;
                while a > start && chars[a - 1].is_whitespace() {
                    a -= 1;
                }
                let mut opened = None;
                if a > start {
                    if let Some(close) = closing_bracket(chars[a - 1]) {
                        opened = Some((chars[a - 1], close, 0));
                        a -= 1;
                        while a > start && chars[a - 1].is_whitespace() {
                            a -= 1;
                        }
                    }
                }
                // only after a name ("Feat. X" alone is not cut)
                if chars[start..a].iter().any(|c| !c.is_whitespace()) {
                    out.push((start, a, featured));
                    (i, start, featured, bracket) = (i + len, i + len, true, opened);
                    continue;
                }
            }
        }
        i += 1;
    }
    out.push((start, n, featured));
    out
}

/// Characters that join names, taken off the ends of a piece (" & Z" after "(feat. Y)").
fn is_joiner(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | '&' | '/' | '、' | '，' | '＆' | '／')
}

/// Where the parts of `text` cut at every separator of `seps` (the longest that matches at
/// a place) are, as ranges of its characters.
fn split_spans(chars: &[char], seps: &[&str]) -> Vec<(usize, usize)> {
    let mut seps: Vec<Vec<char>> = seps.iter().map(|s| s.chars().collect()).collect();
    seps.sort_by_key(|s| std::cmp::Reverse(s.len())); // stable, as Python's sorted()
    let (mut out, mut start, mut i, n) = (vec![], 0usize, 0usize, chars.len());
    'outer: while i < n {
        for sep in &seps {
            let m = sep.len();
            // (2.31) a bare "&" between two ASCII letters or digits is part of a name ("R&B")
            if *sep == ['&'] && i > 0 && i + 1 < n && chars[i - 1].is_ascii_alphanumeric() && chars[i + 1].is_ascii_alphanumeric() {
                continue;
            }
            if i + m <= n
                && chars[i..i + m].iter().zip(sep).all(|(c, x)| c == x || (c.is_ascii() && c.to_ascii_lowercase() == *x))
            {
                out.push((start, i));
                i += m;
                start = i;
                continue 'outer;
            }
        }
        i += 1;
    }
    out.push((start, n));
    out
}

fn clean_names(parts: Vec<String>) -> Vec<String> {
    let mut out = vec![];
    for p in parts {
        // (2.31: and the "&" or "," left at an end, as after "(feat. Y)" in "X (feat. Y) & Z")
        let mut p = p.trim_matches(is_joiner).to_string();
        if p.ends_with(')') && p.matches('(').count() < p.matches(')').count() {
            p.pop(); // "A (feat. B)" leaves "B)"
            p = p.trim_matches(is_joiner).to_string();
        }
        if !p.is_empty() {
            out.push(p);
        }
    }
    out
}

/// The artists an artist field always stands for (split at ';' and "feat.").
pub fn artist_pieces(name: &str) -> Vec<String> {
    artist_pieces_featured(name).into_iter().map(|(n, _)| n).collect()
}

/// `artist_pieces()`, each with whether it is featured: it follows "feat.", "ft." or
/// "featuring" (rather than ';' or the start of the field), `always_spans()`.
fn artist_pieces_featured(name: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = name.chars().collect();
    let mut out = vec![];
    for (a, b, featured) in always_spans(&chars) {
        if let Some(n) = clean_names(vec![chars[a..b].iter().collect()]).pop() {
            out.push((n, featured));
        }
    }
    out
}

/// Casefolded names that stand on their own in an artist or album artist field, and (as
/// `lead_key()`) those that lead a field rather than follow "feat.".
pub fn known_artists(tracks: &[Track]) -> std::collections::HashSet<String> {
    let mut known = std::collections::HashSet::new();
    for t in tracks {
        for field in [&t.artist, &t.album_artist] {
            for (piece, featured) in artist_pieces_featured(field) {
                if !featured {
                    known.insert(lead_key(&piece));
                }
                known.insert(casefold(&piece));
            }
        }
    }
    known
}

/// The key `known_artists()` keeps for a name that leads an artist field (before any
/// "feat."); it never equals a casefolded name.
fn lead_key(name: &str) -> String {
    format!("\u{0}{}", casefold(name))
}

// 2.6 (1ad, 1ae): names that are one artist although they hold ", ", " & ", " x " or " / "
// are never split: the well-known ones below, the user's own list (Settings → Library →
// Artist names that are never split, `set_whole_artist_names()`), and, inside a field of
// several artists, a run of its parts that is the whole artist field of another song and
// none of whose own parts is an artist on its own ("Tyler, the Creator & Kali Uchis" is
// split only around "Tyler, the Creator").  That last case was the user's: one field
// naming Tyler, the Creator with another artist of the library split every separator of
// the field, so "Tyler" and "the Creator" became two artists.

/// Well-known artists whose names hold a separator of `MAYBE_SEPARATORS` (or, 2.65.3, the "/" of
/// a composer field, `composer_pieces()`), never split.
pub const COMMON_ARTISTS: [&str; 35] = [
    "Tyler, the Creator",
    "Earth, Wind & Fire",
    "Crosby, Stills, Nash & Young",
    "Crosby, Stills & Nash",
    "Emerson, Lake & Palmer",
    "Blood, Sweat & Tears",
    "Simon & Garfunkel",
    "Hall & Oates",
    "Daryl Hall & John Oates",
    "Mumford & Sons",
    "Florence + the Machine",
    "Marina & the Diamonds",
    "Belle & Sebastian",
    "Iron & Wine",
    "Kool & the Gang",
    "Sly & the Family Stone",
    "Echo & the Bunnymen",
    "Huey Lewis & the News",
    "Tom Petty & the Heartbreakers",
    "Bob Marley & the Wailers",
    "Katrina & the Waves",
    "Hootie & the Blowfish",
    "Martha & the Vandellas",
    "Smokey Robinson & the Miracles",
    "Prince & the Revolution",
    "Ike & Tina Turner",
    "Sam & Dave",
    "Brooks & Dunn",
    "Big & Rich",
    "Above & Beyond",
    "Chase & Status",
    "Angus & Julia Stone",
    "Black Country, New Road",
    "Now, Now",
    "AC/DC",
];

/// An artist's name as names are compared: stripped, without case.
fn artist_key(name: &str) -> String {
    casefold(crate::pyunicode::strip(name))
}

/// The names never split (`artist_key()`s): `COMMON_ARTISTS` and the user's own list
/// (empty until `set_whole_artist_names()` is called).
static WHOLE_NAMES: std::sync::RwLock<Option<std::sync::Arc<std::collections::HashSet<String>>>> =
    std::sync::RwLock::new(None);

/// `COMMON_ARTISTS` and `extra` as `artist_key()`s.
pub fn whole_name_set(extra: &[String]) -> std::collections::HashSet<String> {
    COMMON_ARTISTS.iter().map(|n| artist_key(n)).chain(extra.iter().map(|n| artist_key(n))).filter(|k| !k.is_empty()).collect()
}

/// Sets the user's names that are never split (2.6, 1ae: the setting `artist_whole_names`),
/// for every split of this process from now on; the app groups its library again after.
pub fn set_whole_artist_names(names: &[String]) {
    let set = std::sync::Arc::new(whole_name_set(names));
    *WHOLE_NAMES.write().unwrap_or_else(|e| e.into_inner()) = Some(set);
}

/// The names never split now: `COMMON_ARTISTS` and the names last set.
pub fn whole_artist_names() -> std::sync::Arc<std::collections::HashSet<String>> {
    if let Some(set) = WHOLE_NAMES.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return set.clone();
    }
    let set = std::sync::Arc::new(whole_name_set(&[]));
    *WHOLE_NAMES.write().unwrap_or_else(|e| e.into_inner()) = Some(set.clone());
    set
}

/// The artists of an artist field, in order and without repeats, with the names that are
/// never split now (`whole_artist_names()`).
pub fn split_artists(name: &str, known: &std::collections::HashSet<String>) -> Vec<String> {
    split_artists_with(name, known, &whole_artist_names())
}

/// The artists of an artist field, in order and without repeats: ';' and "feat." always
/// separate them (`artist_pieces()`); a piece in `whole` stays whole; any other piece is cut
/// at ", ", " & ", " x ", " / ", "、", "，", "＆", "／" and "&" (`MAYBE_SEPARATORS`), its parts joined again (longest run first) where they make
/// a name of `whole`, or the field of another song none of whose parts is known on its own,
/// and split only when one of what is left is a known artist (or a name of `whole`).
pub fn split_artists_with(
    name: &str,
    known: &std::collections::HashSet<String>,
    whole: &std::collections::HashSet<String>,
) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut seen = std::collections::HashSet::new();
    // 2.28 (the user's report: "Clean Bandit feat. Kandaka Moore, Nikki Cislyn" was one
    // artist after "feat."): the featured artists are always cut at ", ", " & " and the rest
    let composers = known.contains(COMPOSERS); // 2.65.3: "/" separates them
    for (piece, featured) in artist_pieces_featured(name) {
        for piece in if composers { composer_pieces(&piece, known, whole) } else { vec![piece] } {
            for n in split_piece(&piece, known, whole, featured) {
                if seen.insert(casefold(&n)) {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// 2.65.3: what `known_composers()` keeps beside the names, so that `split_artists()` cuts a
/// field at its slashes too (`composer_pieces()`); it never equals a casefolded name.
const COMPOSERS: &str = "\u{0}/";

/// Where the parts of `chars` between its slashes ("/" or "／", with or without spaces) are; a
/// slash in brackets separates nothing ("Ann Lind (ASCAP/BMI)").
fn slash_spans(chars: &[char]) -> Vec<(usize, usize)> {
    let (mut out, mut start, mut depth) = (vec![], 0, 0usize);
    for (i, c) in chars.iter().enumerate() {
        match c {
            '(' | '[' | '（' | '［' => depth += 1,
            ')' | ']' | '）' | '］' => depth = depth.saturating_sub(1),
            '/' | '／' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push((start, chars.len()));
    out
}

/// 2.65.3 (the user's report of 2026-12-28, "Al Nichol/Howard Kaylan/Jim Pons/John Barbata/Mark
/// Volman" was one composer): the composers of a piece of a composer field between its slashes,
/// which separate people there whether or not one of them is known, unlike in an artist field
/// ("AC/DC").  The piece stays whole when it is a name of `whole` or no list of names: a part
/// has no letters ("1685/1750"), or, with no part a whole name (two words) or known, one is
/// under three letters ("N/A") or an artist of the library is called that.
fn composer_pieces(
    piece: &str,
    known: &std::collections::HashSet<String>,
    whole: &std::collections::HashSet<String>,
) -> Vec<String> {
    let chars: Vec<char> = piece.chars().collect();
    let parts = slash_spans(&chars);
    if parts.len() < 2 || whole.contains(&artist_key(piece)) {
        return vec![piece.to_string()];
    }
    let text = |i: usize, j: usize| -> String { chars[parts[i].0..parts[j - 1].1].iter().collect() };
    let mut runs = vec![]; // (a name of `whole` beside others stays together)
    join_runs(0, parts.len(), &|i, j| whole.contains(&artist_key(&text(i, j))), &mut runs);
    let names = clean_names(runs.iter().map(|&(i, j, _)| text(i, j)).collect());
    let letters = |n: &String| n.chars().filter(|c| c.is_alphabetic()).count();
    let short = |n: &String| n.is_ascii() && letters(n) < 3;
    let sure = names.iter().any(|n| n.split_whitespace().count() > 1 || known.contains(&casefold(n)));
    let list = sure || !(names.iter().any(short) || known.contains(&lead_key(piece)));
    if names.len() > 1 && list && names.iter().all(|n| letters(n) > 0) {
        names
    } else {
        vec![piece.to_string()]
    }
}

/// 2.65.2: whether a piece of a composer field is certainly a list of people ("Isaac Hayes, David
/// Porter", "常田大希、中村佳穂") although none of them is known on their own: its first part and one
/// more are whole names (two words, or 3 to 8 letters with a kanji or Hangul among them).  Not one
/// person's name turned around ("Bach, Johann Sebastian", "Vaughan Williams, Ralph, 1872-1958"),
/// one with "Jr.", a band's ("神様、僕は気づいてしまった"), or a name that is never split.
fn lists_people(piece: &str) -> bool {
    if whole_artist_names().contains(&artist_key(piece)) {
        return false;
    }
    let chars: Vec<char> = piece.chars().collect();
    let parts: Vec<String> = split_spans(&chars, &[", ", " / ", "、", "，", "／"])
        .into_iter()
        .map(|(a, b)| chars[a..b].iter().collect::<String>().trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    let named = |p: &String| {
        let east = |c: char| matches!(c, '\u{3400}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7A3}');
        p.split_whitespace().count() > 1 || (p.chars().any(east) && (3..=8).contains(&p.chars().count()))
    };
    let no_name = |p: &String| {
        let p = p.trim_end_matches('.').to_lowercase();
        ["jr", "sr", "ii", "iii"].contains(&p.as_str()) || !p.chars().any(char::is_alphabetic)
    };
    parts.first().is_some_and(named) && parts.iter().filter(|p| named(p)).count() > 1 && !parts.iter().any(no_name)
}

/// The artists of one piece of an artist field (between ';' and "feat."), as
/// `split_artists_with()` describes.  2.28: a piece of featured artists (`featured`, after
/// "feat.") is cut even when none of its parts is known on its own: only names of `whole`,
/// runs that are the whole field of another song, and a piece that leads another song's
/// field stay together there.
fn split_piece(
    piece: &str,
    known: &std::collections::HashSet<String>,
    whole: &std::collections::HashSet<String>,
    featured: bool,
) -> Vec<String> {
    if whole.contains(&artist_key(piece)) {
        return vec![piece.to_string()];
    }
    let chars: Vec<char> = piece.chars().collect();
    let parts = split_spans(&chars, &MAYBE_SEPARATORS);
    let n = parts.len();
    if n < 2 {
        return vec![piece.to_string()];
    }
    let text = |i: usize, j: usize| -> String { chars[parts[i].0..parts[j - 1].1].iter().collect() };
    let cleaned = |t: String| clean_names(vec![t]).pop();
    let is_known = |t: &str| {
        let k = casefold(t);
        known.contains(&k) || whole.contains(&k)
    };
    let single_known: Vec<bool> = (0..n).map(|i| cleaned(text(i, i + 1)).is_some_and(|t| is_known(&t))).collect();
    let joins = |i: usize, j: usize| -> bool {
        if j - i == 1 {
            return single_known[i];
        }
        if j - i >= n {
            return false; // the whole piece: only a name of `whole`, checked above
        }
        let Some(t) = cleaned(text(i, j)) else { return false };
        let k = casefold(&t);
        whole.contains(&k) || (known.contains(&k) && !single_known[i..j].iter().any(|x| *x))
    };
    let mut runs = vec![];
    join_runs(0, n, &joins, &mut runs);
    let units: Vec<(String, bool)> =
        runs.iter().filter_map(|&(i, j, k)| cleaned(text(i, j)).map(|t| (t, k))).collect();
    // a featured piece that leads another song's field ("Peter, Bjorn & John") stays whole
    let alone = featured && !known.contains(&lead_key(piece));
    if units.len() > 1 && (alone || units.iter().any(|(_, k)| *k)) {
        units.into_iter().map(|(t, _)| t).collect()
    } else {
        vec![piece.to_string()]
    }
}

/// As `group_by()`, but a track may belong to several groups (once to each).
fn group_by_many(tracks: &[Track], names_of: impl Fn(&Track) -> Vec<String>) -> Vec<Group> {
    let mut groups: Vec<Group> = vec![];
    let mut index: HashMap<String, usize> = HashMap::new();
    for t in tracks {
        let mut done = std::collections::HashSet::new();
        for name in names_of(t) {
            let key = casefold(crate::pyunicode::strip(&name));
            if !done.insert(key.clone()) {
                continue;
            }
            match index.get(&key) {
                Some(i) => groups[*i].tracks.push(t.clone()),
                None => {
                    index.insert(key, groups.len());
                    groups.push(Group { name, tracks: vec![t.clone()] });
                }
            }
        }
    }
    for g in groups.iter_mut() {
        sort_songs(&mut g.tracks);
    }
    groups.sort_by_key(|g| casefold(&g.name));
    groups
}

/// Per performing artist: each artist of the track's artist field (`split_artists()`), two
/// with the same name apart (2.62, `samename.rs`; album artists and composers too).
pub fn artists(tracks: &[Track]) -> Vec<Group> {
    let known = known_artists(tracks);
    let mut cache: HashMap<String, Vec<String>> = HashMap::new();
    let mut names = |field: String| -> Vec<String> {
        cache
            .entry(field.clone())
            .or_insert_with(|| {
                let v = split_artists(&field, &known);
                if v.is_empty() { vec![field] } else { v }
            })
            .clone()
    };
    let lists: Vec<Vec<String>> = tracks.iter().map(|t| samename::page_names(names(t.display_artist()), t)).collect();
    let by_path: HashMap<&str, usize> = tracks.iter().enumerate().map(|(i, t)| (t.path.as_str(), i)).collect();
    group_by_many(tracks, |t| lists[by_path[t.path.as_str()]].clone())
}

/// Per album artist (else the track's artist), each artist of the field on its own.
pub fn album_artists(tracks: &[Track]) -> Vec<Group> {
    let known = known_artists(tracks);
    let mut cache: HashMap<String, Vec<String>> = HashMap::new();
    let lists: Vec<Vec<String>> = tracks
        .iter()
        .map(|t| {
            let a = crate::pyunicode::strip(&t.album_artist);
            let field = if a.is_empty() { t.display_artist() } else { a.to_string() };
            let names = cache
                .entry(field.clone())
                .or_insert_with(|| {
                    let v = split_artists(&field, &known);
                    if v.is_empty() { vec![field] } else { v }
                })
                .clone();
            samename::page_names(names, t)
        })
        .collect();
    let by_path: HashMap<&str, usize> = tracks.iter().enumerate().map(|(i, t)| (t.path.as_str(), i)).collect();
    group_by_many(tracks, |t| lists[by_path[t.path.as_str()]].clone())
}

/// Casefolded names that stand on their own in a composer field, or as an artist (2.9.1:
/// the composers' own `known_artists()`, so that "X、Y" is split when X wrote or sang a
/// song alone).  2.65.2: and everyone of a field that is certainly a list (`lists_people()`), or
/// that is split for one of its names: who has a page has it for the songs of every field.
/// 2.65.3: and everyone between slashes (`composer_pieces()`).
pub fn known_composers(tracks: &[Track]) -> std::collections::HashSet<String> {
    let mut known = known_artists(tracks);
    known.insert(COMPOSERS.to_string());
    let never_split = whole_artist_names();
    let mut whole: Vec<String> = vec![]; // the pieces of several parts not split so far
    let mut seen = std::collections::HashSet::new();
    for t in tracks {
        if t.composer.is_empty() || !seen.insert(t.composer.as_str()) {
            continue;
        }
        let pieces = artist_pieces(&t.composer);
        for piece in pieces.iter().flat_map(|p| composer_pieces(p, &known, &never_split)).collect::<Vec<_>>() {
            let chars: Vec<char> = piece.chars().collect();
            let parts = split_spans(&chars, &MAYBE_SEPARATORS);
            if lists_people(&piece) {
                known.extend(clean_names(parts.iter().map(|&(a, b)| chars[a..b].iter().collect()).collect()).iter().map(|n| casefold(n)));
            } else if parts.len() > 1 || slash_spans(&chars).len() > 1 {
                whole.push(piece.clone());
            }
            known.insert(casefold(&piece));
        }
    }
    loop {
        let (before, left) = (known.len(), whole.len());
        whole.retain(|piece| {
            let names = split_artists(piece, &known);
            if names.len() > 1 {
                known.extend(names.iter().map(|n| casefold(n)));
            }
            names.len() < 2
        });
        if known.len() == before || whole.len() == left {
            return known;
        }
    }
}

/// Per composer.  2.9.1 (the user's ask: a song by "常田大希、中村佳穂" was missing from
/// 常田大希's page): each composer of a field of several on its own, split as artist fields
/// are (`split_artists()` with `known_composers()`); "Unknown Composer" for songs without one.
pub fn composers(tracks: &[Track]) -> Vec<Group> {
    let known = known_composers(tracks);
    let mut cache: HashMap<String, Vec<String>> = HashMap::new();
    let lists: Vec<Vec<String>> = tracks
        .iter()
        .map(|t| {
            let c = crate::pyunicode::strip(&t.composer);
            if c.is_empty() {
                return vec!["Unknown Composer".to_string()];
            }
            let names = cache
                .entry(c.to_string())
                .or_insert_with(|| {
                    let v = split_artists(c, &known);
                    if v.is_empty() { vec![c.to_string()] } else { v }
                })
                .clone();
            samename::page_names(names, t)
        })
        .collect();
    let by_path: HashMap<&str, usize> = tracks.iter().enumerate().map(|(i, t)| (t.path.as_str(), i)).collect();
    group_by_many(tracks, |t| lists[by_path[t.path.as_str()]].clone())
}

/// Per year, newest first, "Unknown Year" last.
pub fn years(tracks: &[Track]) -> Vec<Group> {
    let mut g = group_by(tracks, |t| {
        if t.year.len() == 4 && t.year.bytes().all(|b| b.is_ascii_digit()) {
            t.year.clone()
        } else {
            "Unknown Year".into()
        }
    });
    g.sort_by(|a, b| {
        let k = |x: &Group| (x.name == "Unknown Year", -x.name.parse::<i64>().unwrap_or(0), x.name.clone());
        k(a).cmp(&k(b))
    });
    g
}

/// Disc, track number, title (as on an album).
pub fn album_sorted(tracks: &mut [Track]) {
    let n = |x: i64| if x == 0 { 9999 } else { x };
    tracks.sort_by(|a, b| {
        (n(a.disc), n(a.track), casefold(&a.display_title()), &a.path).cmp(&(
            n(b.disc),
            n(b.track),
            casefold(&b.display_title()),
            &b.path,
        ))
    });
}

/// (subfolders, songs) of `folder`: the folders right under it that hold songs,
/// as (path, name, songs in it and below), sorted by name, and the songs
/// directly in it, in album order (Python `folder_view`).
pub fn folder_view(tracks: &[Track], folder: &str) -> (Vec<(String, String, usize)>, Vec<Track>) {
    let folder = abspath(folder);
    let sep = std::path::MAIN_SEPARATOR;
    let prefix = format!("{}{sep}", folder.trim_end_matches(sep));
    let mut subs: HashMap<String, usize> = HashMap::new();
    let mut here = vec![];
    for t in tracks {
        if parent(&t.path) == folder {
            here.push(t.clone());
        } else if let Some(rest) = t.path.strip_prefix(&prefix) {
            let first = rest.split(sep).next().unwrap_or("");
            *subs.entry(format!("{prefix}{first}")).or_insert(0) += 1;
        }
    }
    let mut folders: Vec<(String, String, usize)> = subs.into_iter().map(|(p, n)| (p.clone(), file_name(&p), n)).collect();
    folders.sort_by(|a, b| (casefold(&a.1), &a.0).cmp(&(casefold(&b.1), &b.0)));
    album_sorted(&mut here);
    (folders, here)
}

/// Per genre: each genre of the track's genre field (`split_genres()`, 2.6 1d), the songs
/// without one under "Unknown Genre".
pub fn genres(tracks: &[Track]) -> Vec<Group> {
    let known = known_genres(tracks);
    let mut cache: HashMap<String, Vec<String>> = HashMap::new();
    let lists: Vec<Vec<String>> = tracks
        .iter()
        .map(|t| {
            let field = t.genre_field();
            cache
                .entry(field.to_string())
                .or_insert_with(|| {
                    let v = split_genres(&field, &known);
                    if v.is_empty() { vec!["Unknown Genre".into()] } else { v }
                })
                .clone()
        })
        .collect();
    let by_path: HashMap<&str, usize> = tracks.iter().enumerate().map(|(i, t)| (t.path.as_str(), i)).collect();
    group_by_many(tracks, |t| lists[by_path[t.path.as_str()]].clone())
}

// -------------------------------------------------- several genres in one ---
// 2.6 (1d, spec "1d. Genres are links"): ';' always separates genres, and so does ','
// (1ah, "Country Pop, Dance, Dance-Pop, …") except inside a known genre that holds one
// ("Folk, World, & Country"); a piece that is a
// known genre stays whole ("R&B", "Drum & Bass"); any other piece is cut at "/" and "&",
// neighbouring parts joined again (longest run first) where they make a known genre, and
// split only when a part left is a known genre.  Known genres: `COMMON_GENRES`, the user's
// own list (2.6.1, 1bc: Settings → Library → Genre names that are never split), and the
// genres that stand alone in some song's field (`known_genres()`), compared by
// `genre_key()`.

/// Common genre names with "/", "&" or "," in them, never cut.
pub const COMMON_GENRES: [&str; 17] = [
    "R&B",
    "R&B/Soul",
    "R&B/Hip-Hop",
    "Rhythm & Blues",
    "Drum & Bass",
    "Rock & Roll",
    "Hip-Hop/Rap",
    "Hip Hop/Rap",
    "Singer/Songwriter",
    "Christian & Gospel",
    "Gospel & Religious",
    "Country & Western",
    "Dance/Electronic",
    "Electronic/Dance",
    "Pop/Rock",
    "Soundtrack/Score",
    "Folk, World, & Country",
];

/// A genre as genres are compared: without case and without the spaces around "/", "&"
/// and "," ("R & B" and "r&b" are the same genre).
pub fn genre_key(name: &str) -> String {
    let s = casefold(crate::pyunicode::strip(name));
    let mut out = String::with_capacity(s.len());
    let mut after_sep = false;
    for c in s.chars() {
        if c == '/' || c == '&' || c == ',' {
            out.truncate(out.trim_end().len());
            out.push(c);
            after_sep = true;
        } else if !(after_sep && c.is_whitespace()) {
            after_sep = false;
            out.push(c);
        }
    }
    out
}

/// `field[a..b]` stripped, as a range of `field` (None when nothing is left).
fn stripped_span(field: &str, a: usize, b: usize) -> Option<(usize, usize)> {
    let s = &field[a..b];
    let t = crate::pyunicode::strip(s);
    if t.is_empty() {
        return None;
    }
    let off = t.as_ptr() as usize - s.as_ptr() as usize;
    Some((a + off, a + off + t.len()))
}

/// The pieces of a genre field between ';' (step 1), stripped, as ranges of `field`.
fn semicolon_spans(field: &str) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut start = 0;
    for (i, _) in field.match_indices(';').chain(std::iter::once((field.len(), ""))) {
        out.extend(stripped_span(field, start, i));
        start = i + 1;
    }
    out
}

/// The genres between the commas of the piece `field[a..b]` (2.6, 1ah), stripped, as
/// ranges of `field`: a piece that is a known genre stays whole, neighbouring parts are
/// joined again (longest run first) where they make a known genre ("Folk, World, &
/// Country"), and every other part is a piece of its own.
fn comma_spans(field: &str, a: usize, b: usize, known: &std::collections::HashSet<String>) -> Vec<(usize, usize)> {
    let piece = &field[a..b];
    if !piece.contains(',') || known.contains(&genre_key(piece)) {
        return vec![(a, b)];
    }
    let mut parts = vec![];
    let mut start = a;
    for (i, _) in piece.match_indices(',') {
        parts.push((start, a + i));
        start = a + i + 1;
    }
    parts.push((start, b));
    let run = |i: usize, j: usize| stripped_span(field, parts[i].0, parts[j - 1].1);
    let known_run = |i: usize, j: usize| j - i > 1 && run(i, j).is_some_and(|(x, y)| known.contains(&genre_key(&field[x..y])));
    let mut runs = vec![];
    join_runs(0, parts.len(), &known_run, &mut runs);
    runs.iter().filter_map(|&(i, j, _)| run(i, j)).collect()
}

/// The pieces of a genre field between ';' and ',' (steps 1 and 1ah), stripped, as
/// ranges of `field`.
fn separated_spans(field: &str, known: &std::collections::HashSet<String>) -> Vec<(usize, usize)> {
    semicolon_spans(field).into_iter().flat_map(|(a, b)| comma_spans(field, a, b, known)).collect()
}

/// Parts `lo..hi` grouped into runs: the longest runs that are known genres first, the
/// parts left one by one; (first part, end, known).
fn join_runs(lo: usize, hi: usize, known_run: &dyn Fn(usize, usize) -> bool, out: &mut Vec<(usize, usize, bool)>) {
    for len in (2..=hi - lo).rev() {
        for i in lo..=hi - len {
            if known_run(i, i + len) {
                join_runs(lo, i, known_run, out);
                out.push((i, i + len, true));
                join_runs(i + len, hi, known_run, out);
                return;
            }
        }
    }
    out.extend((lo..hi).map(|i| (i, i + 1, known_run(i, i + 1))));
}

/// The genres of the piece `field[a..b]` (steps 2 and 3), as ranges of `field`.
fn piece_spans(field: &str, a: usize, b: usize, known: &std::collections::HashSet<String>) -> Vec<(usize, usize)> {
    let piece = &field[a..b];
    if !piece.contains(['/', '&']) || known.contains(&genre_key(piece)) {
        return vec![(a, b)];
    }
    let mut parts = vec![];
    let mut start = a;
    for (i, _) in piece.match_indices(['/', '&']) {
        parts.push((start, a + i));
        start = a + i + 1;
    }
    parts.push((start, b));
    let run = |i: usize, j: usize| stripped_span(field, parts[i].0, parts[j - 1].1);
    let known_run = |i: usize, j: usize| run(i, j).is_some_and(|(x, y)| known.contains(&genre_key(&field[x..y])));
    let mut runs = vec![];
    join_runs(0, parts.len(), &known_run, &mut runs);
    let spans: Vec<((usize, usize), bool)> = runs.iter().filter_map(|&(i, j, k)| run(i, j).map(|s| (s, k))).collect();
    if spans.len() > 1 && spans.iter().any(|(_, k)| *k) {
        spans.into_iter().map(|(s, _)| s).collect()
    } else {
        vec![(a, b)]
    }
}

/// Where the genres of a genre field are, in order (repeats kept), as byte ranges of
/// `field`: what lies between two of them is the field's own separator.
pub fn genre_spans(field: &str, known: &std::collections::HashSet<String>) -> Vec<(usize, usize)> {
    separated_spans(field, known).into_iter().flat_map(|(a, b)| piece_spans(field, a, b, known)).collect()
}

/// The genres of a genre field, in order and without repeats ("Pop Rap;Trap" → Pop Rap,
/// Trap; "R&B" stays R&B); none for an empty field.
pub fn split_genres(field: &str, known: &std::collections::HashSet<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    genre_spans(field, known).into_iter().map(|(a, b)| field[a..b].to_string()).filter(|g| seen.insert(casefold(g))).collect()
}

/// The genre names never split (`genre_key()`s): `COMMON_GENRES` and the user's own list
/// (2.6.1, 1bc; empty until `set_whole_genre_names()` is called).
static WHOLE_GENRES: std::sync::RwLock<Option<std::sync::Arc<std::collections::HashSet<String>>>> =
    std::sync::RwLock::new(None);

/// `COMMON_GENRES` and `extra` as `genre_key()`s.
pub fn whole_genre_set(extra: &[String]) -> std::collections::HashSet<String> {
    COMMON_GENRES.iter().map(|g| genre_key(g)).chain(extra.iter().map(|g| genre_key(g))).filter(|k| !k.is_empty()).collect()
}

/// Sets the user's genre names that are never split (2.6.1, 1bc: the setting
/// `genre_whole_names`), for every split of this process from now on, as
/// `set_whole_artist_names()` does for artists; the app groups its library again after.
pub fn set_whole_genre_names(names: &[String]) {
    let set = std::sync::Arc::new(whole_genre_set(names));
    *WHOLE_GENRES.write().unwrap_or_else(|e| e.into_inner()) = Some(set);
}

/// The genre names never split now: `COMMON_GENRES` and the names last set.
pub fn whole_genre_names() -> std::sync::Arc<std::collections::HashSet<String>> {
    if let Some(set) = WHOLE_GENRES.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return set.clone();
    }
    let set = std::sync::Arc::new(whole_genre_set(&[]));
    *WHOLE_GENRES.write().unwrap_or_else(|e| e.into_inner()) = Some(set.clone());
    set
}

/// The known genres (`genre_key()`s) of these genre fields: `COMMON_GENRES` (with the
/// user's names that are never split, `whole_genre_names()`), every piece
/// between ';' and ',' without "/" or "&", and every piece with them that the rule keeps
/// whole.  Only `COMMON_GENRES` and the user's names keep a comma inside a genre here, so a
/// field "Pop, Rock" makes Pop and Rock known, never "Pop, Rock".
pub fn known_genres_in<'a>(fields: impl IntoIterator<Item = &'a str>) -> std::collections::HashSet<String> {
    known_genres_with(fields, &whole_genre_names())
}

/// `known_genres_in()` with `whole` (`whole_genre_set()`) as the names never split.
pub fn known_genres_with<'a>(
    fields: impl IntoIterator<Item = &'a str>,
    whole: &std::collections::HashSet<String>,
) -> std::collections::HashSet<String> {
    let common = whole.clone();
    let mut known = common.clone();
    let mut joined: std::collections::HashSet<&'a str> = std::collections::HashSet::new();
    for field in fields {
        for (a, b) in separated_spans(field, &common) {
            let piece = &field[a..b];
            if piece.contains(['/', '&']) {
                joined.insert(piece);
            } else {
                known.insert(genre_key(piece));
            }
        }
    }
    let whole: Vec<String> = joined.into_iter().filter(|p| piece_spans(p, 0, p.len(), &known).len() == 1).map(genre_key).collect();
    known.extend(whole);
    known
}

/// The known genres of the library (`known_genres_in()` of every song's genre tag), and of
/// those from Wikipedia (2.65) the ones with "/" or "&" in them, which stay whole; the others
/// do not count, so that they never split a tag that was whole before ("Rock/Pop").
pub fn known_genres(tracks: &[Track]) -> std::collections::HashSet<String> {
    let mut known = known_genres_in(tracks.iter().map(|t| t.genre.as_str()));
    let wiki: std::collections::HashSet<&str> = tracks.iter().flat_map(|t| t.wiki_genre.split(", ")).collect();
    known.extend(wiki.into_iter().filter(|g| g.contains(['/', '&'])).map(genre_key));
    known
}

/// The genre field after its genres named in `from` become `to` (renaming or merging
/// genres, 2.6 1d): in a field of several only those change, the others and the
/// separators stay, and a genre the field would then have twice is kept once; a field
/// without genres becomes `to` when "Unknown Genre" is in `from` (2.65: a song without a
/// genre of its own can be in a genre that comes from Wikipedia).
pub fn renamed_genres(field: &str, from: &[String], to: &str, known: &std::collections::HashSet<String>) -> String {
    let spans = genre_spans(field, known);
    let from: std::collections::HashSet<String> = from.iter().map(|f| casefold(crate::pyunicode::strip(f))).collect();
    if spans.is_empty() {
        return if from.contains(&casefold("Unknown Genre")) { to.to_string() } else { field.to_string() };
    }
    let mut seen = std::collections::HashSet::new();
    let (mut out, mut last) = (String::new(), None::<usize>);
    for (a, b) in spans {
        let g = &field[a..b];
        let name = if from.contains(&casefold(g)) { to } else { g };
        if seen.insert(casefold(name)) {
            if let Some(e) = last.filter(|_| !out.is_empty()) {
                out.push_str(&field[e..a]);
            }
            out.push_str(name);
        }
        last = Some(b);
    }
    out
}

/// 2.6 (1o): the artist (or album artist) field after its artists named in `from` become
/// `to` (renaming or merging artists): in a field of several (`split_artists()`) only those
/// change, the others, the separators and anything around them stay, and an artist the
/// field would then name twice is kept once (with the separator before it dropped).  An
/// empty field (the songs of "Unknown Artist") becomes `to` when "Unknown Artist" is in
/// `from`; a field naming none of `from` comes back as it is.
pub fn renamed_artists(field: &str, from: &[String], to: &str, known: &std::collections::HashSet<String>) -> String {
    let from: std::collections::HashSet<String> = from.iter().map(|f| casefold(crate::pyunicode::strip(f))).collect();
    if crate::pyunicode::strip(field).is_empty() {
        return if from.contains(&casefold("Unknown Artist")) { to.to_string() } else { field.to_string() };
    }
    // where each artist of the field is, in order (the names are pieces of the field as written)
    let mut spans: Vec<(usize, usize)> = vec![];
    let mut at = 0;
    for n in split_artists(field, known) {
        if let Some(i) = field[at..].find(n.as_str()) {
            spans.push((at + i, at + i + n.len()));
            at += i + n.len();
        }
    }
    if !spans.iter().any(|&(a, b)| from.contains(&casefold(&field[a..b]))) {
        return field.to_string();
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = String::from(&field[..spans[0].0]);
    let mut last: Option<usize> = None;
    for &(a, b) in &spans {
        let g = &field[a..b];
        let name = if from.contains(&casefold(g)) { to } else { g };
        if seen.insert(casefold(name)) {
            if let Some(e) = last {
                out.push_str(&field[e..a]);
            }
            out.push_str(name);
        }
        last = Some(b);
    }
    out.push_str(&field[spans[spans.len() - 1].1..]);
    out
}

/// 2.6 (1o): what a song gets when the artists `from` become `to` (renaming or merging
/// artists or album artists, on either page): its artist and its album artist field change
/// where they name one of them (`renamed_artists()`, the other artists of a field stay); an
/// empty album artist stays empty, an empty artist only changes for the songs of "Unknown
/// Artist" (no artist and no album artist).  Empty when nothing changes.
pub fn artist_changes(t: &Track, from: &[String], to: &str, known: &std::collections::HashSet<String>) -> Vec<(String, String)> {
    let mut out = vec![];
    let (artist, album_artist) = (crate::pyunicode::strip(&t.artist), crate::pyunicode::strip(&t.album_artist));
    if !artist.is_empty() || album_artist.is_empty() {
        let a = renamed_artists(artist, from, to, known);
        if a != artist {
            out.push(("artist".to_string(), a));
        }
    }
    if !album_artist.is_empty() {
        let a = renamed_artists(album_artist, from, to, known);
        if a != album_artist {
            out.push(("album_artist".to_string(), a));
        }
    }
    out
}

/// 2.6 (1o): whether songs of two different albums of `albums` have the same disc and track
/// number (a song without a disc number is on disc 1; songs without a track number never
/// clash), so that merged they would be mixed up.
pub fn albums_clash(albums: &[&Album]) -> bool {
    let mut seen: HashMap<(i64, i64), usize> = HashMap::new();
    for (i, a) in albums.iter().enumerate() {
        for t in &a.tracks {
            if t.track <= 0 {
                continue;
            }
            match seen.get(&(t.disc.max(1), t.track)) {
                Some(&j) if j != i => return true,
                Some(_) => {}
                None => {
                    seen.insert((t.disc.max(1), t.track), i);
                }
            }
        }
    }
    false
}

/// 2.6 (1o): (path, changes) for the songs of `albums` when they become one album named
/// `title` by `artist` (renaming an album, or merging albums): the album name where it
/// differs, and the album artist where the song's own (its album artist, else its artist)
/// is another, so that every song gets the same album key.  With `renumber` the discs are
/// numbered on in the albums' order (the first album's discs first, an album without disc
/// numbers counting as one disc) and written as "disc/total".  Songs that need no change
/// are left out.
pub fn merged_album_changes(albums: &[&Album], title: &str, artist: &str, renumber: bool) -> Vec<(String, Vec<(String, String)>)> {
    let total: i64 = albums.iter().map(|a| a.tracks.iter().map(|t| t.disc).max().unwrap_or(0).max(1)).sum();
    let mut offset = 0;
    let mut out = vec![];
    for a in albums {
        for t in &a.tracks {
            let mut changes = vec![];
            if t.album != title {
                changes.push(("album".to_string(), title.to_string()));
            }
            let own = if crate::pyunicode::strip(&t.album_artist).is_empty() { t.display_artist() } else { t.album_artist.clone() };
            if casefold(crate::pyunicode::strip(&own)) != casefold(crate::pyunicode::strip(artist)) {
                changes.push(("album_artist".to_string(), artist.to_string()));
            }
            if renumber {
                changes.push(("disc".to_string(), format!("{}/{total}", offset + t.disc.max(1))));
            }
            if !changes.is_empty() {
                out.push((t.path.clone(), changes));
            }
        }
        offset += a.tracks.iter().map(|t| t.disc).max().unwrap_or(0).max(1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two short songs FFmpeg writes into `dir`.
    fn two_songs(dir: &Path) -> Vec<String> {
        std::fs::create_dir_all(dir).unwrap();
        (1..=2)
            .map(|n| {
                let f = dir.join(format!("song {n}.wav"));
                let ok = crate::probe::command(crate::probe::tool("ffmpeg"))
                    .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=0.3"])
                    .arg(&f)
                    .status()
                    .is_ok_and(|s| s.success());
                assert!(ok, "ffmpeg made {}", f.display());
                f.to_string_lossy().into_owned()
            })
            .collect()
    }

    #[test]
    fn songs_read_while_another_connection_writes_are_kept_213() {
        // 2.13 (found by a Windows runner): while another connection held the write lock, a
        // refresh whose transaction had read got SQLITE_BUSY at once and lost the new songs
        let dir = std::env::temp_dir().join(format!("rhr-musiclib-busy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = dir.join("library.sqlite");
        let mut lib = Library::open(Some(&db)).unwrap();
        let files = two_songs(&dir.join("Music"));
        // another connection (the library data check, the moods) writes for a moment
        let other = Connection::open(&db).unwrap();
        other.execute_batch("BEGIN IMMEDIATE; INSERT OR REPLACE INTO meta VALUES ('other', '1');").unwrap();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(800));
            other.execute_batch("COMMIT").unwrap();
        });
        let tracks = lib.refresh(&LibraryFiles { files: files.clone(), ..Default::default() }, 2, &mut |_, _| {}, None);
        writer.join().unwrap();
        let mut paths: Vec<String> = tracks.iter().map(|t| t.path.clone()).collect();
        paths.sort();
        let mut want: Vec<String> = files.iter().map(|f| abspath(f)).collect();
        want.sort();
        assert_eq!(paths, want, "the songs read are in the index");
        assert_eq!(Library::open(Some(&db)).unwrap().tracks().len(), 2, "and stay there");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn songs_of_a_folder_that_is_not_connected_keep_their_dates_2381() {
        let dir = std::env::temp_dir().join(format!("rhr-musiclib-away-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::open(Some(&dir.join("library.sqlite"))).unwrap();
        let (disk, drive) = (dir.join("Music"), dir.join("Drive"));
        two_songs(&disk);
        two_songs(&drive);
        let cfg = Settings {
            library_folders: vec![disk.to_string_lossy().into_owned(), drive.to_string_lossy().into_owned()],
            ..Default::default()
        };
        let mut read = |cfg: &Settings| lib.refresh(&library_files(cfg), 2, &mut |_, _| {}, None);
        let dates = |tracks: &[Track]| tracks.iter().map(|t| (t.path.clone(), t.added)).collect::<HashMap<_, _>>();
        let all = dates(&read(&cfg));
        assert_eq!(all.len(), 4);
        let on_drive = |p: &str| Path::new(p).starts_with(&drive);

        // the drive is taken out: its folder is gone, or the empty one it was mounted at is left
        let unplugged = dir.join("unplugged");
        for empty in [false, true] {
            std::fs::rename(&drive, &unplugged).unwrap();
            if empty {
                std::fs::create_dir(&drive).unwrap();
            }
            assert_eq!(library_files(&cfg).away, [drive.to_string_lossy().into_owned()]);
            for _ in 0..2 {
                let shown = read(&cfg);
                assert_eq!(shown.len(), 2, "only the songs that can be played are shown");
                assert!(shown.iter().all(|t| !on_drive(&t.path)));
            }
            if empty {
                std::fs::remove_dir(&drive).unwrap();
            }
            std::fs::rename(&unplugged, &drive).unwrap();
            let back = read(&cfg);
            assert_eq!(dates(&back), all, "the songs return with the dates they had");
        }

        // a song deleted from a folder that is there is forgotten, as before
        let gone = all.keys().find(|p| on_drive(p)).unwrap();
        std::fs::remove_file(gone).unwrap();
        assert_eq!(read(&cfg).len(), 3);
        // and so are the songs of a folder the user takes out of the library, there or not
        std::fs::rename(&drive, &unplugged).unwrap();
        assert_eq!(read(&cfg).len(), 2);
        let only_disk = Settings { library_folders: cfg.library_folders[..1].to_vec(), ..Default::default() };
        assert_eq!(read(&only_disk).len(), 2);
        let rows = |table: &str| lib.db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((rows("tracks"), rows("unseen")), (2, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renamed_artists_change_only_the_artists_named() {
        let known: std::collections::HashSet<String> = ["kali uchis", "tyler, the creator", "daft punk", "the weeknd"].iter().map(|s| s.to_string()).collect();
        let r = |field: &str, from: &[&str], to: &str| {
            let from: Vec<String> = from.iter().map(|s| s.to_string()).collect();
            renamed_artists(field, &from, to, &known)
        };
        assert_eq!(r("Tyler, the Creator & Kali Uchis", &["kali uchis"], "Karly Uchis"), "Tyler, the Creator & Karly Uchis");
        assert_eq!(r("Tyler, the Creator & Kali Uchis", &["Tyler, the Creator"], "Tyler"), "Tyler & Kali Uchis");
        assert_eq!(r("Daft Punk feat. The Weeknd", &["The Weeknd"], "Abel"), "Daft Punk feat. Abel");
        assert_eq!(r("Daft Punk (feat. The Weeknd)", &["The Weeknd"], "Abel"), "Daft Punk (feat. Abel)");
        // merged into an artist the field already names: kept once
        assert_eq!(r("Kali Uchis & Daft Punk", &["Kali Uchis"], "Daft Punk"), "Daft Punk");
        assert_eq!(r("Daft Punk & Kali Uchis feat. The Weeknd", &["Kali Uchis"], "Daft Punk"), "Daft Punk feat. The Weeknd");
        // the whole field, another field, an empty one
        assert_eq!(r("Kali Uchis", &["KALI UCHIS"], "Kali"), "Kali");
        assert_eq!(r("Daft Punk", &["Kali Uchis"], "Kali"), "Daft Punk");
        assert_eq!(r("", &["Unknown Artist"], "Someone"), "Someone");
        assert_eq!(r("", &["Kali Uchis"], "Someone"), "");
    }

    #[test]
    fn artists_and_albums_renamed_and_merged() {
        let known: std::collections::HashSet<String> = ["kali uchis", "daft punk"].iter().map(|s| s.to_string()).collect();
        let t = |path: &str, artist: &str, album_artist: &str, album: &str, disc: i64, track: i64| Track {
            path: path.into(),
            artist: artist.into(),
            album_artist: album_artist.into(),
            album: album.into(),
            disc,
            track,
            ..Default::default()
        };
        let from = vec!["Kali Uchis".to_string()];
        // both fields change where they name the artist; the others stay
        let c = artist_changes(&t("a", "Kali Uchis & Daft Punk", "Kali Uchis", "", 0, 0), &from, "Kali", &known);
        assert_eq!(c, vec![("artist".into(), "Kali & Daft Punk".into()), ("album_artist".into(), "Kali".into())]);
        assert!(artist_changes(&t("b", "Daft Punk", "", "", 0, 0), &from, "Kali", &known).is_empty());
        // an empty artist changes only for Unknown Artist; an empty album artist stays empty
        let unknown = vec!["Unknown Artist".to_string()];
        assert_eq!(artist_changes(&t("c", "", "", "", 0, 0), &unknown, "Someone", &known), vec![("artist".into(), "Someone".into())]);
        assert_eq!(artist_changes(&t("d", "", "Kali Uchis", "", 0, 0), &from, "Kali", &known), vec![("album_artist".into(), "Kali".into())]);

        // two discs that were two albums: they clash, and are numbered on when asked
        let one = Album {
            key: "x".into(),
            title: "Live (Disc 1)".into(),
            artist: "Daft Punk".into(),
            year: String::new(),
            genre: String::new(),
            tracks: vec![t("1", "Daft Punk", "", "Live (Disc 1)", 0, 1), t("2", "Daft Punk", "", "Live (Disc 1)", 0, 2)],
        };
        let two = Album {
            key: "y".into(),
            title: "Live (Disc 2)".into(),
            artist: "Daft Punk".into(),
            year: String::new(),
            genre: String::new(),
            tracks: vec![t("3", "Daft Punk feat. Kali Uchis", "", "Live (Disc 2)", 1, 1)],
        };
        assert!(albums_clash(&[&one, &two]));
        assert!(!albums_clash(&[&one]));
        let plain = merged_album_changes(&[&one, &two], "Live", "Daft Punk", false);
        assert_eq!(plain[0], ("1".to_string(), vec![("album".to_string(), "Live".to_string())]));
        // the song whose artist names another gets the album artist, so its album key matches
        assert_eq!(
            plain[2],
            ("3".to_string(), vec![("album".to_string(), "Live".to_string()), ("album_artist".to_string(), "Daft Punk".to_string())])
        );
        let numbered = merged_album_changes(&[&one, &two], "Live (Disc 1)", "Daft Punk", true);
        assert_eq!(numbered[0], ("1".to_string(), vec![("disc".to_string(), "1/2".to_string())]));
        assert_eq!(numbered[2].1.last().unwrap(), &("disc".to_string(), "2/2".to_string()));
        // renaming one album: only the name
        assert_eq!(merged_album_changes(&[&one], "Live (Disc 1)", "Daft Punk", false), vec![]);
    }

    /// A library.sqlite as 2.5 (or older) left it: no `added` column.
    fn old_index(path: &Path, rows: &[Track], version: &str) {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE tracks (path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, data TEXT);
             CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);",
        )
        .unwrap();
        db.execute("INSERT INTO meta VALUES ('version', ?1)", params![version]).unwrap();
        for t in rows {
            let Value::Object(mut items) = t.to_json() else { unreachable!() };
            items.retain(|(k, _)| k != "added");
            let style = json::Style { indent: None, compact: false, ensure_ascii: false, sort_keys: true };
            let data = json::dumps(&Value::Object(items), style);
            db.execute("INSERT INTO tracks VALUES (?1, ?2, ?3, ?4)", params![t.path, t.size, t.mtime_ns, data])
                .unwrap();
        }
    }

    fn columns(lib: &Library) -> Vec<String> {
        let mut st = lib.db.prepare("PRAGMA table_info(tracks)").unwrap();
        let rows = st.query_map([], |r| r.get::<_, String>(1)).unwrap();
        rows.flatten().collect()
    }

    /// 2.6 (1aa; Python `test_an_old_index_is_migrated_once`): an index of 2.5 keeps its songs
    /// and dates them once by their files; one older than version 2 is still read again; a
    /// song written again keeps its date; a rename takes it along.
    /// 2.6 (1ab): Remove from Library hides songs from `tracks()` (and from a refresh) until
    /// they are brought back, the hidden list follows a rename, and Delete Song… forgets a
    /// song in every table but the play history.
    #[test]
    fn hidden_songs_and_forgotten_songs() {
        let tmp = std::env::temp_dir().join(format!("rhr-musiclib-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let lib = Library::open(Some(&tmp.join("library.sqlite"))).unwrap();
        let track = |name: &str, title: &str| Track { path: format!("/m/{name}"), title: title.into(), added: 5, ..Default::default() };
        for t in [track("a.flac", "Zed"), track("b.flac", "Alpha"), track("c.flac", "Mid")] {
            lib.put(&t);
        }
        let paths = |ts: Vec<Track>| ts.into_iter().map(|t| t.path).collect::<Vec<_>>();
        let hide = vec!["/m/a.flac".to_string(), "/m/b.flac".to_string(), "/m/gone.flac".to_string(), "/m/a.flac".to_string()];
        assert_eq!(lib.hide(&hide, Some(7)), 3);
        assert_eq!(lib.hide(&hide[..1], Some(8)), 0, "hidden already");
        assert_eq!(paths(lib.tracks()), ["/m/c.flac"]);
        // by title (the path when the index does not know the song), then artist and path
        assert_eq!(paths(lib.hidden()), ["/m/b.flac", "/m/gone.flac", "/m/a.flac"]);
        assert_eq!(lib.hidden()[0].title, "Alpha");
        assert_eq!(lib.hidden_paths(), ["/m/a.flac", "/m/b.flac", "/m/gone.flac"]);
        lib.rename_path("/m/a.flac", "/m/a2.flac");
        assert_eq!(lib.hidden_paths(), ["/m/a2.flac", "/m/b.flac", "/m/gone.flac"]);
        assert_eq!(lib.unhide(&["/m/b.flac".to_string(), "/m/none.flac".to_string()]), 1);
        assert_eq!(paths(lib.tracks()), ["/m/b.flac", "/m/c.flac"]);
        let t = lib.tracks().into_iter().find(|t| t.path == "/m/c.flac").unwrap();
        assert!(lib.add_play(&t, 1_700_000_000.0, 60.0));
        // 2.6 (1e): the File tab's play count and last play
        assert!(lib.add_play(&t, 1_700_000_500.0, 60.0));
        assert_eq!(lib.song_plays("/m/c.flac"), (2, Some(1_700_000_500.0)));
        assert_eq!(lib.song_plays("/m/b.flac"), (0, None));
        // 2.35: the counts the card pages sort by
        assert_eq!(lib.play_counts(), HashMap::from([("/m/c.flac".to_string(), 2)]));
        assert_eq!(lib.forget(&["/m/c.flac".to_string(), "/m/a2.flac".to_string()]), 3, "two tracks, one hidden row");
        assert_eq!(paths(lib.tracks()), ["/m/b.flac"]);
        assert_eq!(lib.hidden_paths(), ["/m/gone.flac"]);
        assert_eq!(lib.plays(0.0, None).len(), 2, "the play history stays");
        drop(lib);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn an_old_index_is_migrated_once_and_dates_are_kept() {
        let tmp = std::env::temp_dir().join(format!("rhr-musiclib-added-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let file = |name: &str| {
            let p = tmp.join(name);
            std::fs::write(&p, name).unwrap();
            abspath(&p.to_string_lossy())
        };
        let (one, two) = (file("one.flac"), file("two.flac"));
        let two_mtime = stat(&two).unwrap().1;
        let past = 1_600_000_000 * 1_000_000_000_i64;
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(past as u64);
        std::fs::File::options().write(true).open(&one).unwrap().set_modified(t).unwrap();
        let gone = abspath(&tmp.join("gone.flac").to_string_lossy());
        let rows = [
            Track { path: one.clone(), title: "Kept title".into(), size: 8, mtime_ns: past, ..Default::default() },
            Track { path: two.clone(), title: "Two".into(), size: 8, mtime_ns: two_mtime, ..Default::default() },
            Track { path: gone.clone(), title: "Gone".into(), size: 9, mtime_ns: past - 5, ..Default::default() },
        ];
        let db = tmp.join("old.sqlite");
        old_index(&db, &rows, "2");
        let date = |p: &str| {
            let (_, m, c) = file_times(p).unwrap();
            date_added(c, m, now_ns(), true)
        };
        let want: HashMap<String, i64> =
            [(one.clone(), date(&one)), (two.clone(), date(&two)), (gone.clone(), past - 5)].into_iter().collect();
        let lib = Library::open(Some(&db)).unwrap();
        assert_eq!(columns(&lib), ["path", "size", "mtime_ns", "data", "added"]);
        let version: String =
            lib.db.query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get(0)).unwrap();
        assert_eq!(version, "3");
        let got: HashMap<String, Track> = lib.tracks().into_iter().map(|t| (t.path.clone(), t)).collect();
        assert_eq!(got[&one].title, "Kept title", "not read again");
        assert_eq!(got.iter().map(|(p, t)| (p.clone(), t.added)).collect::<HashMap<_, _>>(), want);
        if created_ns(&std::fs::metadata(&one).unwrap()) == 0 {
            assert_eq!(got[&one].added, past, "the modification time where no creation time is recorded");
        }
        // put() keeps a song's date, whatever it is given; rename_path() takes it along
        let mut again = got[&two].clone();
        again.added = 1;
        again.mtime_ns += 7;
        assert_eq!(lib.put(&again).added, want[&two]);
        let moved = abspath(&tmp.join("moved.flac").to_string_lossy());
        assert!(lib.rename_path(&two, &moved) >= 1);
        let after: HashMap<String, i64> = lib.tracks().into_iter().map(|t| (t.path.clone(), t.added)).collect();
        assert_eq!(after[&moved], want[&two]);
        // a song new to the index is dated now
        let start = now_ns();
        let new = lib.put(&Track { path: abspath(&tmp.join("new.flac").to_string_lossy()), ..Default::default() });
        assert!(new.added >= start && new.added <= now_ns());
        drop(lib);
        // once: opening it again changes nothing
        let lib = Library::open(Some(&db)).unwrap();
        assert_eq!(lib.tracks().into_iter().find(|t| t.path == one).unwrap().added, want[&one]);
        drop(lib);
        // a fresh index has the same columns; one older than version 2 is read again
        let fresh = Library::open(Some(&tmp.join("fresh.sqlite"))).unwrap();
        assert_eq!(columns(&fresh), ["path", "size", "mtime_ns", "data", "added"]);
        drop(fresh);
        old_index(&tmp.join("v1.sqlite"), &rows, "1");
        assert!(Library::open(Some(&tmp.join("v1.sqlite"))).unwrap().tracks().is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn genre_songs(genres: &[&str]) -> Vec<Track> {
        genres
            .iter()
            .enumerate()
            .map(|(i, g)| Track { path: format!("/m/{i}.flac"), title: format!("Song {i}"), genre: g.to_string(), ..Default::default() })
            .collect()
    }

    fn artist_songs(artists: &[&str]) -> Vec<Track> {
        artists
            .iter()
            .enumerate()
            .map(|(i, a)| Track { path: format!("/m/a{i}.flac"), title: format!("Song {i}"), artist: a.to_string(), ..Default::default() })
            .collect()
    }

    /// 2.6.1: a scan result's tags follow the library's song after an edit.
    #[test]
    fn sync_tags_takes_the_files_names_now() {
        let mut tags: crate::probe::Tags =
            vec![("title".into(), "Old".into()), ("artist".into(), "A".into()), ("genre".into(), "Pop".into()), ("track".into(), "3".into())];
        let t = Track { title: "New".into(), artist: "A".into(), album: "Album".into(), ..Default::default() };
        assert!(sync_tags(&mut tags, &t));
        let get = |k: &str| tag(&tags, k).map(str::to_string);
        assert_eq!((get("title"), get("artist"), get("album")), (Some("New".into()), Some("A".into()), Some("Album".into())));
        assert_eq!((get("genre"), get("track")), (None, Some("3".into())), "an emptied tag goes, others stay");
        assert!(!sync_tags(&mut tags, &t), "nothing changed the second time");
    }

    /// 2.6.1: the Japanese comma and the full-width comma, & and / separate artists as
    /// ", " does: only when one of the names is an artist of the library on its own.
    #[test]
    fn split_artists_at_japanese_and_full_width_separators() {
        let lib = artist_songs(&["宇多田ヒカル", "椎名林檎", "LiSA", "Aimer"]);
        let (known, whole) = (known_artists(&lib), whole_name_set(&[]));
        let split = |field: &str| split_artists_with(field, &known, &whole);
        assert_eq!(split("宇多田ヒカル、椎名林檎"), ["宇多田ヒカル", "椎名林檎"]);
        assert_eq!(split("宇多田ヒカル 、 椎名林檎"), ["宇多田ヒカル", "椎名林檎"], "spaces around it");
        assert_eq!(split("LiSA，Aimer"), ["LiSA", "Aimer"]);
        assert_eq!(split("LiSA＆Aimer"), ["LiSA", "Aimer"]);
        assert_eq!(split("LiSA ／ Aimer ＆ 新人"), ["LiSA", "Aimer", "新人"]);
        assert_eq!(split("Aimer、LiSA, 椎名林檎"), ["Aimer", "LiSA", "椎名林檎"], "mixed with ASCII ones");
        // none of the names known on its own: one artist, as with ", "
        assert_eq!(split("サカナ、クション"), ["サカナ、クション"]);
        assert_eq!(split("ゆず＆いきものがかり"), ["ゆず＆いきものがかり"]);
        // a name of the user's list stays whole beside a known artist
        let mine = whole_name_set(&["サカナ、クション".to_string()]);
        assert_eq!(split_artists_with("サカナ、クション、LiSA", &known, &mine), ["サカナ、クション", "LiSA"]);
    }

    /// 2.9.1 (the user's screenshots): a song of several composers is on each one's page,
    /// split as artist fields are; one artist is still never cut into two.
    #[test]
    fn composers_of_one_field_each_have_the_song() {
        let song = |i: usize, artist: &str, composer: &str| Track {
            path: format!("/m/c{i}.flac"),
            title: format!("Song {i}"),
            artist: artist.into(),
            composer: composer.into(),
            ..Default::default()
        };
        let lib = vec![
            song(0, "millennium parade", "常田大希"),
            song(1, "millennium parade", "常田大希、中村佳穂"),
            song(2, "☆Taku Takahashi", "☆Taku Takahashi"),
            song(3, "TeddyLoid", "☆Taku Takahashi, TeddyLoid"),
            song(4, "Earth, Wind & Fire", "Earth, Wind & Fire"),
            song(5, "Lena Frost", "Lena Frost; Ann Lind"),
            song(6, "Ann Lind", "サカナ、クション"),
            song(7, "Ann Lind", ""),
            // the composer known only as a performer: split all the same
            song(8, "中村佳穂", "中村佳穂、Mabanua"),
        ];
        let groups = composers(&lib);
        let page = |name: &str| -> Vec<String> {
            let g = groups.iter().find(|g| g.name == name).unwrap_or_else(|| {
                panic!("{name:?} has no page: {:?}", groups.iter().map(|g| &g.name).collect::<Vec<_>>())
            });
            g.tracks.iter().map(|t| t.path.clone()).collect()
        };
        assert_eq!(page("常田大希"), ["/m/c0.flac", "/m/c1.flac"]);
        assert_eq!(page("中村佳穂"), ["/m/c1.flac", "/m/c8.flac"]);
        assert_eq!(page("☆Taku Takahashi"), ["/m/c2.flac", "/m/c3.flac"]);
        assert_eq!(page("TeddyLoid"), ["/m/c3.flac"]);
        assert_eq!(page("Earth, Wind & Fire"), ["/m/c4.flac"], "a known name with a comma stays whole");
        assert_eq!(page("Ann Lind"), ["/m/c5.flac"], "';' always separates");
        assert_eq!(page("サカナ、クション"), ["/m/c6.flac"], "no part known on its own: one composer");
        assert_eq!(page("Mabanua"), ["/m/c8.flac"]);
        assert_eq!(page("Unknown Composer"), ["/m/c7.flac"]);
        assert!(!groups.iter().any(|g| g.name.contains('、') && g.name != "サカナ、クション" || g.name.contains(", T")));
        // renaming one composer of a field changes only that one
        let known = known_composers(&lib);
        let from = ["常田大希".to_string()];
        assert_eq!(renamed_artists("常田大希、中村佳穂", &from, "Daiki Tsuneta", &known), "Daiki Tsuneta、中村佳穂");
        // the artist pages split ", " the same way already (2.1)
        let artists_known = known_artists(&lib);
        assert_eq!(split_artists("☆Taku Takahashi, TeddyLoid", &artists_known), ["☆Taku Takahashi", "TeddyLoid"]);
    }

    /// 2.65.2 (the user's log of 2026-12-28, where "Jack Patterson, Ina Wroldsen, Steve Mac, Ammar
    /// Malik" was looked up as one composer, beside a Jack Patterson of his own): everyone of a
    /// list of people has a page, and who has a page has it for every field that names them.
    #[test]
    fn everyone_of_a_list_of_composers_has_a_page() {
        let names = |fields: &[&str]| -> Vec<String> {
            let song = |(i, c): (usize, &&str)| Track { path: format!("/m/l{i}.flac"), artist: "Clean Bandit".into(), composer: c.to_string(), ..Default::default() };
            composers(&fields.iter().enumerate().map(song).collect::<Vec<_>>()).into_iter().map(|g| format!("{} {}", g.name, g.tracks.len())).collect()
        };
        assert_eq!(names(&["Jack Patterson, Ina Wroldsen, Steve Mac"]), ["Ina Wroldsen 1", "Jack Patterson 1", "Steve Mac 1"]);
        assert_eq!(names(&["Isaac Hayes, David Porter", "David Porter & Isaac Hayes"]), ["David Porter 2", "Isaac Hayes 2"]);
        assert_eq!(names(&["Ann Lind, Bo Penner & Cleo Marsh"]), ["Ann Lind 1", "Bo Penner 1", "Cleo Marsh 1"]);
        assert_eq!(names(&["Jack Patterson, Skrillex, Diplo"]), ["Jack Patterson, Skrillex, Diplo 1"], "one whole name is not enough");
        assert_eq!(names(&["常田大希、中村佳穂"]), ["中村佳穂 1", "常田大希 1"]);
        // through one another: Skrillex beside a known name, so in the next field too
        assert_eq!(names(&["Diplo", "Diplo, Skrillex", "Skrillex, Benga"]), ["Benga 1", "Diplo 2", "Skrillex 2"]);
        // one person's name turned around, or a duo, is none
        for one in [
            "Bach, Johann Sebastian",
            "Dvořák, Antonín",
            "Vaughan Williams, Ralph",
            "Vaughan Williams, Ralph, 1872-1958",
            "Harry Connick, Jr., Marc Shaiman",
            "Earth, Wind & Fire",
            "Crosby, Stills, Nash & Young",
            "Burt Bacharach & Hal David",
            "神様、僕は気づいてしまった",
        ] {
            assert_eq!(names(&[one]), [format!("{one} 1")]);
        }
        // renaming one of them changes that name only
        let t = Track { composer: "Isaac Hayes, David Porter".into(), ..Default::default() };
        let known = known_composers(std::slice::from_ref(&t));
        assert_eq!(renamed_artists(&t.composer, &["David Porter".to_string()], "D. Porter", &known), "Isaac Hayes, D. Porter");
    }

    /// 2.65.3 (the user's report of 2026-12-28): composers written with slashes between them,
    /// without spaces, each have a page.
    #[test]
    fn slashes_separate_composers() {
        let songs = |fields: &[(&str, &str)]| -> Vec<Track> {
            let song = |(i, (a, c)): (usize, &(&str, &str))| Track { path: format!("/m/s{i}.flac"), artist: a.to_string(), composer: c.to_string(), ..Default::default() };
            fields.iter().enumerate().map(song).collect()
        };
        let names = |fields: &[(&str, &str)]| -> Vec<String> {
            composers(&songs(fields)).into_iter().map(|g| format!("{} {}", g.name, g.tracks.len())).collect()
        };
        let one = |c: &str| names(&[("The Turtles", c)]);
        let turtles = "Al Nichol/Howard Kaylan/Jim Pons/John Barbata/Mark Volman";
        assert_eq!(one(turtles), ["Al Nichol 1", "Howard Kaylan 1", "Jim Pons 1", "John Barbata 1", "Mark Volman 1"]);
        assert_eq!(names(&[("The Turtles", turtles), ("The Turtles", "Howard Kaylan")])[1], "Howard Kaylan 2");
        assert_eq!(one("Lennon/McCartney"), ["Lennon 1", "McCartney 1"]);
        assert_eq!(one("Lennon / McCartney"), ["Lennon 1", "McCartney 1"]);
        assert_eq!(one("椎名林檎／伊澤一葉"), ["伊澤一葉 1", "椎名林檎 1"]);
        // a name turned around, a list and a name that is never split between the slashes
        assert_eq!(one("Bach, Johann Sebastian/Stokowski, Leopold"), ["Bach, Johann Sebastian 1", "Stokowski, Leopold 1"]);
        assert_eq!(one("Isaac Hayes, David Porter/Booker T. Jones"), ["Booker T. Jones 1", "David Porter 1", "Isaac Hayes 1"]);
        assert_eq!(one("AC/DC/Ann Lind"), ["AC/DC 1", "Ann Lind 1"]);
        // short names once one of them is known
        assert_eq!(one("Ai/Ado"), ["Ai/Ado 1"]);
        assert_eq!(names(&[("X", "Ai/Ado"), ("X", "Ado")]), ["Ado 2", "Ai 1"]);
        for whole in ["AC/DC", "N/A", "Ann Lind (ASCAP/BMI)", "Ann Lind 1685/1750"] {
            assert_eq!(one(whole), [format!("{whole} 1")]);
        }
        assert_eq!(names(&[("Love/Hate", "Love/Hate")]), ["Love/Hate 1"], "an artist of the library");
        // an artist field is not cut at them
        let lib = songs(&[("AC/DC", turtles), ("Ann Lind/Bo Penner", turtles)]);
        assert_eq!(artists(&lib).into_iter().map(|g| g.name).collect::<Vec<_>>(), ["AC/DC", "Ann Lind/Bo Penner"]);
        // renaming one of them changes that name only
        let known = known_composers(&lib);
        let renamed = renamed_artists(turtles, &["Jim Pons".to_string()], "James Pons", &known);
        assert_eq!(renamed, "Al Nichol/Howard Kaylan/James Pons/John Barbata/Mark Volman");
    }

    /// 2.6 (1ad, 1ae): names with a comma, & or / that are one artist stay whole.
    #[test]
    fn split_artists_keeps_whole_names_by_the_rule_of_1ad() {
        let builtin = whole_name_set(&[]);
        let split = |field: &str, lib: &[Track], whole: &std::collections::HashSet<String>| {
            split_artists_with(field, &known_artists(lib), whole)
        };
        // the user's case: a field naming Tyler, the Creator with an artist of the library
        // split at every separator, so "Tyler" and "the Creator" became two artists
        let lib = artist_songs(&["Tyler, the Creator", "Kali Uchis", "Tyler, the Creator & Kali Uchis"]);
        let none = std::collections::HashSet::new();
        assert_eq!(split("Tyler, the Creator & Kali Uchis", &lib, &none), ["Tyler, the Creator", "Kali Uchis"]);
        assert_eq!(split("Tyler, the Creator & Kali Uchis", &lib, &builtin), ["Tyler, the Creator", "Kali Uchis"]);
        // without a song of its own, the built-in list keeps it whole
        let lib = artist_songs(&["Kali Uchis", "Tyler, The Creator x Kali Uchis"]);
        assert_eq!(split("Tyler, The Creator x Kali Uchis", &lib, &builtin), ["Tyler, The Creator", "Kali Uchis"]);
        assert_eq!(split("Tyler, The Creator x Kali Uchis", &lib, &none), ["Tyler", "The Creator", "Kali Uchis"]);
        // "Tyler" and "the Creator" known on their own: still one artist, alone or with others
        let lib = artist_songs(&["Tyler", "the Creator", "Tyler, the Creator", "Tyler, the Creator feat. Frank Ocean"]);
        assert_eq!(split("Tyler, the Creator", &lib, &builtin), ["Tyler, the Creator"]);
        assert_eq!(split("Tyler, the Creator", &lib, &none), ["Tyler", "the Creator"]);
        assert_eq!(split("Tyler, the Creator feat. Frank Ocean", &lib, &builtin), ["Tyler, the Creator", "Frank Ocean"]);
        // the built-in names, also beside a known artist
        let lib = artist_songs(&["Simon", "Earth", "Drake", "Sons"]);
        for name in COMMON_ARTISTS {
            assert_eq!(split(name, &lib, &builtin), [name], "{name}");
        }
        assert_eq!(split("Earth, Wind & Fire & Drake", &lib, &builtin), ["Earth, Wind & Fire", "Drake"]);
        assert_eq!(split("Drake / Simon & Garfunkel", &lib, &builtin), ["Drake", "Simon & Garfunkel"]);
        assert_eq!(split("mumford & sons", &lib, &builtin), ["mumford & sons"]);
        // a duet field of known artists is not glued to a third one
        let lib = artist_songs(&["Mariah Carey", "Michael Bublé", "Drake", "Mariah Carey, Michael Bublé"]);
        assert_eq!(split("Mariah Carey, Michael Bublé & Drake", &lib, &builtin), ["Mariah Carey", "Michael Bublé", "Drake"]);
        // 1ae: the user's own list, case ignored
        let lib = artist_songs(&["Peter", "Peter, Bjorn & John"]);
        assert_eq!(split("Peter, Bjorn & John", &lib, &builtin), ["Peter", "Bjorn", "John"]);
        let mine = whole_name_set(&["peter, bjorn & JOHN".to_string(), "  ".to_string()]);
        assert_eq!(split("Peter, Bjorn & John", &lib, &mine), ["Peter, Bjorn & John"]);
        assert_eq!(split("Peter, Bjorn & John x Peter", &lib, &mine), ["Peter, Bjorn & John", "Peter"]);
        assert!(mine.contains("tyler, the creator") && !mine.contains(""));
        // the cases 2.1's rule already held
        let lib = artist_songs(&["Michael Bublé", "Rihanna", "A"]);
        for (field, want) in [
            ("Mariah Carey, Michael Bublé", vec!["Mariah Carey", "Michael Bublé"]),
            ("Michael Bublé & Someone x Other / More", vec!["Michael Bublé", "Someone", "Other", "More"]),
            ("Drake (feat. Rihanna)", vec!["Drake", "Rihanna"]),
            ("Earth, Wind", vec!["Earth, Wind"]),
            ("A FEAT. b, B", vec!["A", "b"]),
            ("", vec![]),
        ] {
            assert_eq!(split(field, &lib, &builtin), want, "{field:?}");
        }
        // 2.28 (the user's report): the featured artists after "feat." are each an artist,
        // cut at ", " and " & " although none of them is known on its own
        let lib = artist_songs(&[
            "Clean Bandit feat. Kandaka Moore, Nikki Cislyn",
            "Clean Bandit feat. Nikki Cislyn & Javeon",
            "Peter, Bjorn & John",
        ]);
        for (field, want) in [
            ("Clean Bandit feat. Kandaka Moore, Nikki Cislyn", vec!["Clean Bandit", "Kandaka Moore", "Nikki Cislyn"]),
            ("Clean Bandit feat. Nikki Cislyn & Javeon", vec!["Clean Bandit", "Nikki Cislyn", "Javeon"]),
            ("Clean Bandit (feat. Kandaka Moore & Nikki Cislyn)", vec!["Clean Bandit", "Kandaka Moore", "Nikki Cislyn"]),
            ("Clean Bandit ft. A x B / C", vec!["Clean Bandit", "A", "B", "C"]),
            // a name that is never split, or that leads another song's field, stays whole
            ("Drake feat. Earth, Wind & Fire", vec!["Drake", "Earth, Wind & Fire"]),
            ("Drake feat. Earth, Wind & Fire, Javeon", vec!["Drake", "Earth, Wind & Fire", "Javeon"]),
            ("Drake feat. Peter, Bjorn & John", vec!["Drake", "Peter, Bjorn & John"]),
            // before "feat." the rule of 1ad holds as before: no part known, one artist
            ("Kandaka Moore, Someone feat. Javeon", vec!["Kandaka Moore, Someone", "Javeon"]),
            ("Mariah Carey; Kandaka Moore, Someone", vec!["Mariah Carey", "Kandaka Moore, Someone"]),
        ] {
            assert_eq!(split(field, &lib, &builtin), want, "{field:?}");
        }
        let names: Vec<String> = artists(&lib).into_iter().map(|g| g.name).collect();
        assert_eq!(names, ["Clean Bandit", "Javeon", "Kandaka Moore", "Nikki Cislyn", "Peter, Bjorn & John"]);
        // the groupings follow: one "Tyler, the Creator" on the Artists page
        let lib = artist_songs(&["Tyler, the Creator", "Kali Uchis", "Tyler, the Creator & Kali Uchis"]);
        let names: Vec<String> = artists(&lib).into_iter().map(|g| g.name).collect();
        assert_eq!(names, ["Kali Uchis", "Tyler, the Creator"]);
    }

    /// 2.31 (issue #13 item 34, the user's reports of 2026-12-13): featured artists are found
    /// however "feat." is written, and a bare "&" separates them too.
    #[test]
    fn featured_artists_by_the_rule_of_item_34() {
        let builtin = whole_name_set(&[]);
        let lib = artist_songs(&["25時、ナイトコードで。", "初音ミク", "Drake", "R&B Allstars"]);
        let known = known_artists(&lib);
        let split = |field: &str| split_artists_with(field, &known, &builtin);
        // the user's field: four artists, the group's own name kept whole
        let four = ["25時、ナイトコードで。", "朝比奈まふゆ", "暁山瑞希", "初音ミク"];
        assert_eq!(split("25時、ナイトコードで。 feat. 朝比奈まふゆ&暁山瑞希&初音ミク"), four);
        // however the spaces around "feat." are written: full-width, no-break, none
        assert_eq!(split("25時、ナイトコードで。\u{3000}feat.\u{3000}朝比奈まふゆ&暁山瑞希&初音ミク"), four);
        assert_eq!(split("25時、ナイトコードで。\u{a0}feat.\u{a0}朝比奈まふゆ&暁山瑞希&初音ミク"), four);
        assert_eq!(split("25時、ナイトコードで。feat.朝比奈まふゆ&暁山瑞希&初音ミク"), four);
        assert_eq!(split("25時、ナイトコードで。 ｆｅａｔ． 朝比奈まふゆ＆暁山瑞希＆初音ミク"), four);
        // in brackets of every kind, with what follows the closing bracket an artist again
        for field in [
            "Drake (feat. Rihanna)",
            "Drake(feat. Rihanna)",
            "Drake [feat. Rihanna]",
            "Drake（feat. Rihanna）",
            "Drake ［ft. Rihanna］",
            "Drake【feat. Rihanna】",
            "Drake (Feat.Rihanna)",
            "Drake (featuring Rihanna)",
            "Drake ( feat. Rihanna )",
        ] {
            assert_eq!(split(field), ["Drake", "Rihanna"], "{field:?}");
        }
        assert_eq!(split("Drake (feat. Rihanna & Future)"), ["Drake", "Rihanna", "Future"]);
        assert_eq!(split("Drake (feat. Rihanna) & Future"), ["Drake", "Rihanna", "Future"]);
        assert_eq!(split("Drake (feat. Lil (Junior) Baby)"), ["Drake", "Lil (Junior) Baby"], "brackets inside it");
        assert_eq!(split("Drake feat Rihanna"), ["Drake", "Rihanna"]);
        assert_eq!(split("Drake ft Rihanna"), ["Drake", "Rihanna"]);
        // words that only hold the letters stay whole
        for field in ["Daft Punk", "Defeat. Now", "Feather Ft", "Swift Feathers", "Feat. Someone"] {
            assert_eq!(split(field), [field], "{field:?}");
        }
        // a bare "&": between ASCII letters part of a name, between others a separator where
        // a name is known (always among featured artists), as " & " and "＆"
        assert_eq!(split("R&B Allstars"), ["R&B Allstars"]);
        assert_eq!(split("Drake feat. AT&T Choir"), ["Drake", "AT&T Choir"]);
        assert_eq!(split("初音ミク&鏡音リン"), ["初音ミク", "鏡音リン"]);
        assert_eq!(split("ゆず&いきものがかり"), ["ゆず&いきものがかり"], "no name known: one artist, as with \"＆\"");
        assert_eq!(split("Drake feat. ゆず&いきものがかり"), ["Drake", "ゆず", "いきものがかり"]);
        // a name that is one artist of the library stays whole among featured artists
        let lib = artist_songs(&["ゆず&いきものがかり", "Drake"]);
        assert_eq!(split_artists_with("Drake feat. ゆず&いきものがかり", &known_artists(&lib), &builtin), ["Drake", "ゆず&いきものがかり"]);
        // renaming one of them changes only that one, the field written as before
        let known = known_artists(&artist_songs(&["初音ミク"]));
        let from = ["初音ミク".to_string()];
        assert_eq!(
            renamed_artists("25時、ナイトコードで。 feat. 朝比奈まふゆ&暁山瑞希&初音ミク", &from, "Hatsune Miku", &known),
            "25時、ナイトコードで。 feat. 朝比奈まふゆ&暁山瑞希&Hatsune Miku"
        );
        assert_eq!(renamed_artists("Drake（feat. 初音ミク）", &from, "Miku", &known), "Drake（feat. Miku）");
        // the Artists page has a page for each
        let lib = artist_songs(&["25時、ナイトコードで。 feat. 朝比奈まふゆ&暁山瑞希&初音ミク", "Drake (feat. Rihanna)"]);
        let names: Vec<String> = artists(&lib).into_iter().map(|g| g.name).collect();
        assert_eq!(names, ["25時、ナイトコードで。", "Drake", "Rihanna", "初音ミク", "暁山瑞希", "朝比奈まふゆ"]);
    }

    /// 2.6 (1d): the cases of the spec and the to-do entry, in a library that knows no genre
    /// of its own and in one where Pop Rap and Trap stand alone.
    #[test]
    fn split_genres_by_the_rule_of_1d() {
        let none = known_genres(&[]);
        let split = |field: &str, known: &std::collections::HashSet<String>| split_genres(field, known);
        for (field, want) in [
            ("R&B", vec!["R&B"]),
            ("R&B/Soul", vec!["R&B/Soul"]),
            ("R&B/Trap", vec!["R&B", "Trap"]),
            ("R&B & Trap", vec!["R&B", "Trap"]),
            ("Pop Rap;Trap", vec!["Pop Rap", "Trap"]),
            ("Pop Rap ; Trap ;", vec!["Pop Rap", "Trap"]),
            ("Foo/Bar", vec!["Foo/Bar"]),
            // unknown parts stay together until one of them is known
            ("Pop Rap/Trap", vec!["Pop Rap/Trap"]),
            ("Pop Rap&Trap", vec!["Pop Rap&Trap"]),
            // the built-in list, compared without case and the spaces around "/" and "&"
            ("Rhythm & Blues", vec!["Rhythm & Blues"]),
            ("Drum & Bass", vec!["Drum & Bass"]),
            ("Rock & Roll", vec!["Rock & Roll"]),
            ("hip-hop / rap", vec!["hip-hop / rap"]),
            ("Singer/Songwriter", vec!["Singer/Songwriter"]),
            ("Christian & Gospel", vec!["Christian & Gospel"]),
            ("R & B/Trap", vec!["R & B", "Trap"]),
            ("Rock & Roll/R&B", vec!["Rock & Roll", "R&B"]),
            // repeats once, empty fields none
            ("Jazz;jazz", vec!["Jazz"]),
            ("", vec![]),
            (" ; ", vec![]),
            ("Trap/", vec!["Trap/"]),
        ] {
            assert_eq!(split(field, &none), want, "{field:?}");
        }
        assert!(none.contains(&genre_key("r & b")) && genre_key(" Hip-Hop / Rap ") == "hip-hop/rap");

        // Pop Rap and Trap stand alone in some song's field: "/" and "&" now cut between them
        let lib = genre_songs(&["Pop Rap", "Trap", "Pop Rap/Trap", "Foo/Bar", "Pop Rap & Trap"]);
        let known = known_genres(&lib);
        for (field, want) in [
            ("Pop Rap/Trap", vec!["Pop Rap", "Trap"]),
            ("Pop Rap&Trap", vec!["Pop Rap", "Trap"]),
            ("Pop Rap & Trap", vec!["Pop Rap", "Trap"]),
            ("Foo/Bar", vec!["Foo/Bar"]),
            ("Foo/Bar/Trap", vec!["Foo/Bar", "Trap"]),
            ("R&B", vec!["R&B"]),
            ("R&B/Soul", vec!["R&B/Soul"]),
        ] {
            assert_eq!(split(field, &known), want, "{field:?}");
        }
        assert!(known.contains("foo/bar") && !known.contains("pop rap/trap"), "a field the rule keeps whole stands alone");

        // the spans keep the field's own separators between the genres
        let f = "R&B & Trap";
        let spans = genre_spans(f, &none);
        assert_eq!(spans.iter().map(|&(a, b)| &f[a..b]).collect::<Vec<_>>(), ["R&B", "Trap"]);
        assert_eq!(&f[spans[0].1..spans[1].0], " & ");

        // the Genres page: the song in both genres' groups, not in "Pop Rap;Trap"
        let lib = genre_songs(&["Pop Rap;Trap", "Trap", "R&B", "", "R&B/Trap"]);
        let groups: Vec<(String, usize)> = genres(&lib).into_iter().map(|g| (g.name, g.tracks.len())).collect();
        let want = [("Pop Rap", 1), ("R&B", 2), ("Trap", 3), ("Unknown Genre", 1)];
        assert_eq!(groups, want.map(|(n, c)| (n.to_string(), c)));
    }

    /// 2.6 (1ah): a field separated by commas is split too, except inside a known genre.
    #[test]
    fn split_genres_keeps_the_users_whole_names_of_1bc() {
        // without the list: "Funk & Soul" is cut where a part is a genre of its own, and
        // "Rap, Hip-Hop" at its comma
        let lib = ["Funk", "Soul", "Funk & Soul", "Rap, Hip-Hop", "Jazz/Funk & Soul"];
        let plain = known_genres_with(lib, &whole_genre_set(&[]));
        assert_eq!(split_genres("Funk & Soul", &plain), ["Funk", "Soul"]);
        assert_eq!(split_genres("Rap, Hip-Hop", &plain), ["Rap", "Hip-Hop"]);
        // with them (case and the spaces around '&' and ',' do not matter): whole, also
        // inside a field of several genres, and R&B stays whole as before
        let whole = whole_genre_set(&["funk&soul".into(), "Rap,Hip-Hop".into(), " ".into()]);
        assert!(whole.contains("r&b") && !whole.contains(""));
        let known = known_genres_with(lib, &whole);
        for (field, want) in [
            ("Funk & Soul", vec!["Funk & Soul"]),
            ("Rap, Hip-Hop", vec!["Rap, Hip-Hop"]),
            ("Jazz/Funk & Soul", vec!["Jazz", "Funk & Soul"]),
            ("Pop; Rap, Hip-Hop, Trap", vec!["Pop", "Rap, Hip-Hop", "Trap"]),
            ("R&B/Funk & Soul", vec!["R&B", "Funk & Soul"]),
        ] {
            assert_eq!(split_genres(field, &known), want, "{field:?}");
        }
    }

    #[test]
    fn split_genres_at_commas_by_the_rule_of_1ah() {
        let none = known_genres(&[]);
        let user = "Country Pop, Dance, Dance-Pop, Electro House, Electronic, Electropop, Folk Pop, House, Pop, Progressive House";
        let want: Vec<&str> = user.split(", ").collect();
        assert_eq!(want.len(), 10);
        assert_eq!(split_genres(user, &none), want);
        for (field, want) in [
            ("Folk, World, & Country", vec!["Folk, World, & Country"]),
            ("folk,world,&country", vec!["folk,world,&country"]),
            ("Folk, World, & Country, Pop", vec!["Folk, World, & Country", "Pop"]),
            ("Pop, R&B/Soul", vec!["Pop", "R&B/Soul"]),
            ("Pop, Rock; Jazz,Blues", vec!["Pop", "Rock", "Jazz", "Blues"]),
            ("Pop,, Rock ,", vec!["Pop", "Rock"]),
            ("R&B, Trap/R&B", vec!["R&B", "Trap"]),
            (",", vec![]),
        ] {
            assert_eq!(split_genres(field, &none), want, "{field:?}");
        }
        // a field with commas makes its pieces known, never the whole field
        let lib = genre_songs(&["Pop, Rock", "Pop Rap, Trap", "Pop Rap/Trap"]);
        let known = known_genres(&lib);
        assert!(known.contains("pop") && known.contains("rock") && !known.contains("pop,rock"));
        assert_eq!(split_genres("Pop Rap/Trap", &known), ["Pop Rap", "Trap"]);
        // the Genres page: one group per genre of the field
        let groups: Vec<String> = genres(&genre_songs(&[user])).into_iter().map(|g| g.name).collect();
        let mut sorted = want.iter().map(|g| g.to_string()).collect::<Vec<_>>();
        sorted.sort_by_key(|g| casefold(g));
        assert_eq!(groups, sorted);
        // renaming one keeps the field's ", " separators
        let from = vec!["Dance".to_string()];
        assert_eq!(renamed_genres("Pop, Dance, House", &from, "Disco", &none), "Pop, Disco, House");
        assert_eq!(renamed_genres("Pop, Dance, House", &from, "House", &none), "Pop, House");
    }

    /// 2.6 (1d): renaming or merging a genre changes only that genre in a field of several.
    #[test]
    fn renamed_genres_keep_the_others_and_the_separators() {
        let known = known_genres(&genre_songs(&["Pop Rap", "Trap"]));
        let from = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(renamed_genres("Pop Rap;Trap", &from(&["Trap"]), "Drill", &known), "Pop Rap;Drill");
        assert_eq!(renamed_genres("Pop Rap / Trap", &from(&["pop rap"]), "Hip-Hop", &known), "Hip-Hop / Trap");
        assert_eq!(renamed_genres("R&B & Trap", &from(&["R&B"]), "Soul", &known), "Soul & Trap");
        // merged into a genre the field has already: kept once
        assert_eq!(renamed_genres("Pop Rap;Trap;Jazz", &from(&["Trap"]), "Pop Rap", &known), "Pop Rap;Jazz");
        assert_eq!(renamed_genres("Pop Rap;Trap", &from(&["Pop Rap", "Trap"]), "Rap", &known), "Rap");
        // a field of one genre, and the songs without a genre
        assert_eq!(renamed_genres("Jazz", &from(&["Jazz"]), "Bebop", &known), "Bebop");
        assert_eq!(renamed_genres("", &from(&["Unknown Genre"]), "Folk", &known), "Folk");
        assert_eq!(renamed_genres("Jazz", &from(&["Folk"]), "Bebop", &known), "Jazz");
    }
}
