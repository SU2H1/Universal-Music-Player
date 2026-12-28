//! 2.24 (issue #13 item 8): profiles, like a streaming service's accounts, over one library.
//!
//! Everyone who shares the computer can have a profile of their own: their likes and
//! dislikes, play history and Your Stats, playlists, For You, layout, equalizer and the
//! other things `player.json` keeps, the yearly recaps, the scrobbling services, and the
//! personal settings (`PERSONAL_SETTINGS`: the appearance with the theme and the language,
//! scrobbling, the monthly For You playlist, play locations, which equalizer wins).  The
//! library itself, the Quality Check results, the moods and loudness measured, the themes,
//! tabs and add-ons installed and the other settings are shared.
//!
//! Profiles are off until the user turns them on (Settings → Profiles).  The data the user
//! has then becomes the first profile (`FIRST`), whose files stay where they always were
//! (`player.json`, `recaps.json`, `scrobbling.json`, the playlists' covers, the plays of
//! `library.sqlite` without a profile), so turning profiles off again, or an older version,
//! finds them unchanged.  Every other profile keeps its files in `profiles/<id>/` beside
//! `player.json`, and its plays in `library.sqlite` with its id in the column `profile`.
//!
//! The profiles, which of them was used last and each one's personal settings are kept in
//! `profiles.json` beside `player.json` (`$REALHIRES_PROFILES` for tests).  `settings.json`
//! always holds the personal settings of the profile in use: they are kept in its entry when
//! another profile is chosen (`Profiles::keep_settings()`), and the chosen one's are put into
//! the settings (`Profiles::settings_for()`).
//!
//! A few things of `player.json` belong to the computer rather than to a person
//! (`copy_shared()`: the places and players of the network, the library of another computer
//! in use, the converter's encoders, the CD ripper's folder and drives' read offsets); they
//! are kept in the first profile's file and shared by every profile.
//!
//! 2.28: each profile has a picture (`Profile::picture`): the first letter of its name in its
//! colour (as before), one of the app's own premade pictures (`PREMADE`, drawn by the app),
//! or a picture of the user's own, kept as a square PNG in `profile-pictures/<id>.png`
//! beside `profiles.json` (`save_picture()`); the file the user chose is only read.
//!
//! The profile in use is process-wide (`set_active()`), like the language: the play history
//! (`musiclib::Library`) logs and reads only its plays, and the recaps, scrobbling and
//! playlist covers go to its folder (`other_dir()`).

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::json::{self, Obj, Value};
use crate::playerstate::{self, PlayerState};
use crate::pyunicode::casefold;
use crate::settings::Settings;

pub const FILE_NAME: &str = "profiles.json";
pub const ENV: &str = "REALHIRES_PROFILES";
pub const FORMAT: &str = "universal-music-player-profiles";
pub const VERSION: i64 = 1;
/// The id of the first profile: the data the user had before profiles were turned on.
pub const FIRST: &str = "main";
/// The folder beside `player.json` that holds the other profiles' folders.
pub const FOLDER: &str = "profiles";
/// Characters of a profile's name.
pub const MAX_NAME: usize = 40;
/// Profiles a computer can have.
pub const MAX_PROFILES: usize = 12;

/// The settings each profile has its own value of (the rest are the computer's).
pub const PERSONAL_SETTINGS: [&str; 13] = [
    "language",
    "font_family",
    "text_size",
    "show_streaks",
    "library_layout",
    "theme",
    "scrobble",
    "scrobble_now_playing",
    "discord_status",
    "monthly_mix",
    "play_location",
    "device_eq_wins",
    "leave_out_instrumental",
];

/// 2.28: the premade pictures a profile can have (key, English name), drawn by the app in the
/// profile's colour (`profilewin.rs`); none comes from anywhere else.
pub const PREMADE: [(&str, &str); 12] = [
    ("record", "Record"),
    ("notes", "Musical Notes"),
    ("headphones", "Headphones"),
    ("equalizer", "Equalizer"),
    ("wave", "Sound Wave"),
    ("cassette", "Cassette"),
    ("star", "Star"),
    ("moon", "Crescent Moon"),
    ("sun", "Sunshine"),
    ("speaker", "Speaker"),
    ("heart", "Heart"),
    ("planet", "Planet"),
];
/// 2.28: `Profile::picture` of a profile with a picture of the user's own.
pub const OWN_PICTURE: &str = "own";
/// 2.28: the folder beside `profiles.json` that keeps the profiles' own pictures.
pub const PICTURES_FOLDER: &str = "profile-pictures";
/// 2.28: the size of a profile's own picture, in pixels.
pub const PICTURE_PX: u32 = 256;
pub const UNREADABLE_PICTURE: &str = "That file is not a picture FFmpeg can read.";
pub const PICTURE_NOT_SAVED: &str = "The picture could not be saved.";

/// The colours of the profiles' pictures, given in this order (the colour labels' colours
/// without grey, then a few more).
pub const COLOURS: [&str; 10] =
    ["#007aff", "#ff3b30", "#34c759", "#ff9500", "#af52de", "#ffcc00", "#5ac8fa", "#ff2d55", "#a2845e", "#00c7be"];

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// "#rrggbb", the colour of its picture
    pub colour: String,
    /// 2.28: its picture: "" (the first letter of its name), a key of `PREMADE`, or
    /// `OWN_PICTURE` (`picture_file()`)
    pub picture: String,
    /// when it was made (Unix seconds)
    pub created: f64,
    /// its personal settings as `Settings::get()` gives them, kept while another profile is in
    /// use (`PERSONAL_SETTINGS`; others are ignored)
    pub settings: Vec<(String, Value)>,
}

impl Profile {
    pub fn is_first(&self) -> bool {
        self.id == FIRST
    }

    /// The letter shown in its picture: the first letter of its name, in capitals.
    pub fn initial(&self) -> String {
        self.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default()
    }

    fn to_json(&self) -> Value {
        Obj::new()
            .put("id", self.id.clone())
            .put("name", self.name.clone())
            .put("colour", self.colour.clone())
            .put("picture", self.picture.clone())
            .put("created", self.created)
            .put("settings", Value::Object(self.settings.clone()))
            .build()
    }

    fn from_json(v: &Value) -> Option<Profile> {
        let id = clean_id(v.get("id")?.as_str()?)?;
        let name = clean_name(v.get("name").and_then(Value::as_str).unwrap_or(""));
        let colour = crate::playerstate::clean_label_color(v.get("colour").and_then(Value::as_str).unwrap_or(""));
        let settings = v
            .get("settings")
            .and_then(Value::as_object)
            .map(|o| o.iter().filter(|(k, _)| PERSONAL_SETTINGS.contains(&k.as_str())).cloned().collect())
            .unwrap_or_default();
        let picture = clean_picture(v.get("picture").and_then(Value::as_str).unwrap_or(""));
        Some(Profile {
            picture,
            name: if name.is_empty() { default_name() } else { name },
            colour: if colour.is_empty() { COLOURS[0].to_string() } else { colour },
            created: v.get("created").and_then(Value::as_f64).filter(|t| t.is_finite()).unwrap_or(0.0),
            settings,
            id,
        })
    }
}

/// 2.58: the profiles as a paired computer is told of them: their names, colours and premade
/// pictures (one of its own stays here: the first letter stands for it).
pub fn shared_json(list: &[Profile]) -> Value {
    let one = |p: &Profile| {
        let picture = if p.picture == OWN_PICTURE { "" } else { &p.picture };
        Obj::new().put("id", p.id.as_str()).put("name", p.name.as_str()).put("colour", p.colour.as_str()).put("picture", picture).build()
    };
    Value::Array(list.iter().map(one).collect())
}

/// 2.58: what `shared_json()` of another computer says.
pub fn shared_from(v: Option<&Value>) -> Vec<Profile> {
    let mut list: Vec<Profile> = v.and_then(Value::as_array).into_iter().flatten().filter_map(Profile::from_json).take(MAX_PROFILES).collect();
    // (a photo of their own is a file there: the first letter is shown)
    list.iter_mut().filter(|p| p.picture == OWN_PICTURE).for_each(|p| p.picture.clear());
    list
}

/// A picture as `profiles.json` may hold it: "" for anything unknown (the first letter).
fn clean_picture(p: &str) -> String {
    if p == OWN_PICTURE || PREMADE.iter().any(|(k, _)| *k == p) {
        p.to_string()
    } else {
        String::new()
    }
}

/// An id as `profiles.json` may hold it: `FIRST`, or letters and digits (a folder name on
/// every system); None for anything else.
fn clean_id(id: &str) -> Option<String> {
    let ok = id == FIRST || (!id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric()));
    ok.then(|| id.to_string())
}

/// A name as it is kept: spaces joined, at most `MAX_NAME` characters.
pub fn clean_name(name: &str) -> String {
    let joined = name.split(|c: char| crate::pyunicode::is_space(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    joined.chars().take(MAX_NAME).collect()
}

/// The name of the first profile: the name the user signs in to the computer with, else "Me".
pub fn default_name() -> String {
    let user = ["USERNAME", "USER", "LOGNAME"].iter().find_map(|k| std::env::var(k).ok()).unwrap_or_default();
    let name = clean_name(&user);
    if name.is_empty() {
        "Me".into()
    } else {
        name
    }
}

/// Why a name cannot be used.
#[derive(Clone, Debug, PartialEq)]
pub enum NameProblem {
    Empty,
    /// another profile has this name (any letter case)
    Taken(String),
    /// `MAX_PROFILES` are there already
    TooMany,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profiles {
    /// whether profiles are on (off: the first profile is used, the others are kept)
    pub enabled: bool,
    /// the profile used last
    pub last: String,
    pub profiles: Vec<Profile>,
}

impl Default for Profiles {
    fn default() -> Self {
        Profiles { enabled: false, last: FIRST.into(), profiles: vec![] }
    }
}

/// The folder of the first profile's files: the one `player.json` is in.
pub fn base_dir() -> PathBuf {
    let player = playerstate::default_path();
    player.parent().map(Path::to_path_buf).unwrap_or_else(crate::store::data_dir)
}

/// Where the profiles are kept: `$REALHIRES_PROFILES`, else `profiles.json` beside `player.json`.
pub fn path() -> PathBuf {
    std::env::var_os(ENV).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| base_dir().join(FILE_NAME))
}

/// The folder of a profile's own files (the first profile's: `base_dir()`).
pub fn profile_dir(id: &str) -> PathBuf {
    if id == FIRST || id.is_empty() {
        base_dir()
    } else {
        base_dir().join(FOLDER).join(id)
    }
}

impl Profiles {
    pub fn load(path: Option<&Path>) -> Profiles {
        let p = path.map(Path::to_path_buf).unwrap_or_else(self::path);
        crate::keepfile::load(&p).value().map(|v| Profiles::from_json(&v)).unwrap_or_default()
    }

    pub fn from_json(v: &Value) -> Profiles {
        let mut list: Vec<Profile> = vec![];
        for p in v.get("profiles").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            if let Some(p) = Profile::from_json(p) {
                if !list.iter().any(|q| q.id == p.id) && list.len() < MAX_PROFILES {
                    list.push(p);
                }
            }
        }
        // the first profile is always there once there are profiles, and first in the list
        if !list.is_empty() {
            match list.iter().position(Profile::is_first) {
                Some(0) => {}
                Some(i) => {
                    let first = list.remove(i);
                    list.insert(0, first);
                }
                None => list.insert(0, first_profile(0.0)),
            }
        }
        let last = v.get("last").and_then(Value::as_str).unwrap_or(FIRST).to_string();
        let enabled = v.get("enabled").and_then(Value::as_bool).unwrap_or(false) && !list.is_empty();
        let mut out = Profiles { enabled, last, profiles: list };
        if out.get(&out.last).is_none() {
            out.last = FIRST.into();
        }
        out
    }

    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("format", FORMAT)
            .put("version", VERSION)
            .put("enabled", self.enabled)
            .put("last", self.last.clone())
            .put("profiles", Value::Array(self.profiles.iter().map(Profile::to_json).collect()))
            .build()
    }

    pub fn save(&self, path: Option<&Path>) -> std::io::Result<PathBuf> {
        let p = path.map(Path::to_path_buf).unwrap_or_else(self::path);
        let style = json::Style { indent: Some(2), compact: false, ensure_ascii: false, sort_keys: false };
        crate::keepfile::save(&p, &(json::dumps(&self.to_json(), style) + "\n"))?;
        Ok(p)
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// The profile to use: the one used last while profiles are on, else the first.
    pub fn in_use(&self) -> &str {
        if self.enabled && self.get(&self.last).is_some() {
            &self.last
        } else {
            FIRST
        }
    }

    /// Turn profiles on or off; the first time on, the data the user has becomes the first
    /// profile, named `name`.  Off, the first profile is used and the others are kept.
    pub fn set_enabled(&mut self, on: bool, name: &str, now: f64) {
        if on && self.profiles.is_empty() {
            let mut first = first_profile(now);
            let clean = clean_name(name);
            if !clean.is_empty() {
                first.name = clean;
            }
            self.profiles.push(first);
        }
        self.enabled = on && !self.profiles.is_empty();
        if !self.enabled {
            self.last = FIRST.into();
        }
    }

    /// A name the user typed, cleaned, or why it cannot be used (`renaming`: the id of the
    /// profile being renamed, whose own name is allowed).
    pub fn check_name(&self, name: &str, renaming: &str) -> Result<String, NameProblem> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(NameProblem::Empty);
        }
        let key = casefold(&name);
        if self.profiles.iter().any(|p| casefold(&p.name) == key && p.id != renaming) {
            return Err(NameProblem::Taken(name));
        }
        Ok(name)
    }

    /// A new profile called `name`, with the personal settings `cfg` has (so it starts in
    /// the same language and look) and nothing else; its id.  What is shown to other people
    /// (`discord_status`) starts off, whatever `cfg` has: each profile turns it on itself.
    pub fn add(&mut self, name: &str, cfg: &Settings, now: f64) -> Result<String, NameProblem> {
        if self.profiles.len() >= MAX_PROFILES {
            return Err(NameProblem::TooMany);
        }
        let name = self.check_name(name, "")?;
        let id = loop {
            let id: String = crate::librarydata::new_id().chars().take(12).collect();
            if self.get(&id).is_none() && id != FIRST {
                break id;
            }
        };
        let cfg = Settings { discord_status: false, ..cfg.clone() };
        let used: Vec<&str> = self.profiles.iter().map(|p| p.colour.as_str()).collect();
        let colour = COLOURS.iter().find(|c| !used.contains(c)).unwrap_or(&COLOURS[self.profiles.len() % COLOURS.len()]);
        self.profiles.push(Profile {
            id: id.clone(),
            name,
            colour: colour.to_string(),
            picture: String::new(),
            created: now,
            settings: personal_of(&cfg),
        });
        Ok(id)
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<String, NameProblem> {
        let name = self.check_name(name, id)?;
        if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
            p.name = name.clone();
        }
        Ok(name)
    }

    /// Take a profile out of the list (never the first); its files are deleted with
    /// `delete_files()`.  Returns whether it was there.
    pub fn remove(&mut self, id: &str) -> bool {
        if id == FIRST {
            return false;
        }
        let before = self.profiles.len();
        self.profiles.retain(|p| p.id != id);
        if self.last == id {
            self.last = FIRST.into();
        }
        self.profiles.len() != before
    }

    /// 2.28: give profile `id` another picture ("" for the first letter, a key of `PREMADE`,
    /// `OWN_PICTURE` once `save_picture()` has written it).  A picture of its own that is
    /// replaced is deleted.  Returns whether the profile is there.
    pub fn set_picture(&mut self, id: &str, picture: &str) -> bool {
        let picture = clean_picture(picture);
        let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) else { return false };
        if p.picture == OWN_PICTURE && picture != OWN_PICTURE {
            let _ = std::fs::remove_file(picture_file(id));
        }
        p.picture = picture;
        true
    }

    /// Keep the personal settings of `cfg` as those of profile `id` (when another profile is
    /// chosen, `cfg` being the settings in use).
    pub fn keep_settings(&mut self, id: &str, cfg: &Settings) {
        if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
            p.settings = personal_of(cfg);
        }
    }

    /// `cfg` with the personal settings of profile `id` (those it has kept; the others as in `cfg`).
    pub fn settings_for(&self, id: &str, cfg: &Settings) -> Settings {
        let Some(p) = self.get(id) else { return cfg.clone() };
        let Value::Object(mut items) = cfg.to_json() else { return cfg.clone() };
        for (k, v) in &p.settings {
            if let Some(slot) = items.iter_mut().find(|(n, _)| n == k) {
                slot.1 = v.clone();
            }
        }
        Settings::from_json(&Value::Object(items))
    }
}

fn first_profile(now: f64) -> Profile {
    Profile { id: FIRST.into(), name: default_name(), colour: COLOURS[0].into(), picture: String::new(), created: now, settings: vec![] }
}

/// The personal settings of `cfg`, as a profile keeps them.
pub fn personal_of(cfg: &Settings) -> Vec<(String, Value)> {
    PERSONAL_SETTINGS.iter().filter_map(|n| cfg.get(n).map(|v| (n.to_string(), v.to_json()))).collect()
}

/// Delete the files of profile `id` (never the first's): its folder, with its player.json,
/// recaps, scrobbling services and playlist covers, and its plays in `lib`.  Returns the
/// number of plays deleted.
pub fn delete_files(id: &str, lib: Option<&crate::musiclib::Library>) -> std::io::Result<usize> {
    if id == FIRST || clean_id(id).is_none() {
        return Ok(0);
    }
    let plays = lib.map(|l| l.delete_profile_plays(id)).unwrap_or(0);
    let _ = std::fs::remove_file(picture_file(id)); // 2.28: its own picture
    let dir = profile_dir(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(plays)
}

// ------------------------------------------------------------------- pictures ---

/// 2.28: the folder of the profiles' own pictures, beside `profiles.json`.
pub fn pictures_dir() -> PathBuf {
    path().parent().map(Path::to_path_buf).unwrap_or_else(base_dir).join(PICTURES_FOLDER)
}

/// Where profile `id`'s own picture is kept (whether or not it has one).
pub fn picture_file(id: &str) -> PathBuf {
    let stem = clean_id(id).unwrap_or_else(|| "invalid".into());
    pictures_dir().join(format!("{stem}.png"))
}

/// Make `data` (any picture FFmpeg reads) the own picture of profile `id`: square,
/// `PICTURE_PX` pixels, written through a temporary file; then `Profiles::set_picture(id,
/// OWN_PICTURE)`.  The error is `UNREADABLE_PICTURE` or `PICTURE_NOT_SAVED`.
pub fn save_picture(id: &str, data: &[u8]) -> Result<PathBuf, String> {
    if clean_id(id).is_none() {
        return Err(PICTURE_NOT_SAVED.into());
    }
    let png = crate::covers::square_png(data, PICTURE_PX).ok_or_else(|| UNREADABLE_PICTURE.to_string())?;
    let file = picture_file(id);
    let dir = pictures_dir();
    std::fs::create_dir_all(&dir).map_err(|_| PICTURE_NOT_SAVED.to_string())?;
    let tmp = dir.join(format!(".{id}.tmp"));
    std::fs::write(&tmp, &png).map_err(|_| PICTURE_NOT_SAVED.to_string())?;
    std::fs::rename(&tmp, &file).map_err(|_| {
        let _ = std::fs::remove_file(&tmp);
        PICTURE_NOT_SAVED.to_string()
    })?;
    Ok(file)
}

/// 2.28: the player state of profile `id` (any profile, not only the one in use), for its
/// stats in Settings → Profiles.
pub fn state_of(id: &str) -> PlayerState {
    peek_state(id).unwrap_or_default()
}

/// `state_of()`, or Err when its file cannot be read now (2.58).
pub fn peek_state(id: &str) -> Result<PlayerState, ()> {
    playerstate::peek(Some(&player_file(id))).map(Option::unwrap_or_default)
}

fn player_file(id: &str) -> PathBuf {
    if id == FIRST || id.is_empty() {
        playerstate::default_path()
    } else {
        profile_dir(id).join(playerstate::FILE_NAME)
    }
}

/// 2.58: changes the lists of profile `id` while another one is in use (a paired phone has the
/// lists of its own profile), and saves them when `change` says so.  A file that cannot be read
/// now is left alone.
pub fn change_state(id: &str, change: impl FnOnce(&mut PlayerState) -> bool) -> Result<(), String> {
    if clean_id(id).is_none() {
        return Err("There is no such profile.".into());
    }
    let mut st = peek_state(id).map_err(|()| "Its player.json could not be read now.".to_string())?;
    if change(&mut st) {
        playerstate::save(&st, Some(&player_file(id))).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 2.63: songs have new names (old, new): the likes and playlists of every profile follow them,
/// except those of the profile `held`, which the app has in memory.
pub fn songs_renamed(pairs: &[(String, String)], held: Option<&str>) {
    let known = crate::keepfile::peek(&path()).ok().flatten().map(|v| Profiles::from_json(&v)).unwrap_or_default();
    let others = known.profiles.into_iter().map(|p| p.id).filter(|id| id != FIRST);
    for id in std::iter::once(FIRST.to_string()).chain(others).filter(|id| held != Some(id.as_str())) {
        let follow = |st: &mut PlayerState| pairs.iter().fold(false, |any, (old, new)| st.rename_path(old, new) || any);
        if let Err(e) = change_state(&id, follow) {
            crate::applog::error("profiles", &format!("The lists of profile {id} do not follow renamed songs: {e}"));
        }
    }
}

/// 2.28: the key the play history keeps for profile `id` ("" for the first).
pub fn plays_key(id: &str) -> String {
    if id == FIRST {
        String::new()
    } else {
        id.to_string()
    }
}

// ------------------------------------------------------------ the profile in use ---

static ACTIVE: RwLock<String> = RwLock::new(String::new());

/// Use profile `id` from now on (`FIRST` or "" for the first).
pub fn set_active(id: &str) {
    let id = if id.is_empty() { FIRST } else { id };
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = id.to_string();
}

/// The profile in use (`FIRST` until another one is chosen).
pub fn active() -> String {
    let id = ACTIVE.read().unwrap_or_else(|e| e.into_inner()).clone();
    if id.is_empty() {
        FIRST.into()
    } else {
        id
    }
}

/// The id the play history keeps for the profile in use: "" for the first (whose plays have
/// no profile, as before 2.24).
pub fn plays_profile() -> String {
    plays_key(&active())
}

/// The folder of the profile in use when it is not the first (whose files stay where they
/// were, `$REALHIRES_*` paths included).
pub fn other_dir() -> Option<PathBuf> {
    let id = active();
    (id != FIRST).then(|| profile_dir(&id))
}

/// The `player.json` of the profile in use.
pub fn player_path() -> PathBuf {
    match other_dir() {
        Some(dir) => dir.join(playerstate::FILE_NAME),
        None => playerstate::default_path(),
    }
}

/// Copy what `player.json` keeps for the computer rather than for a person.
pub fn copy_shared(from: &PlayerState, to: &mut PlayerState) {
    to.network_places = from.network_places.clone();
    to.remote_paired = from.remote_paired.clone();
    to.remote_links = from.remote_links.clone();
    to.connected_library = from.connected_library.clone();
    to.encoders = from.encoders.clone();
    to.convert_format = from.convert_format.clone();
    to.convert_folder = from.convert_folder.clone();
    to.rip_folder = from.rip_folder.clone();
    to.cd_offsets = from.cd_offsets.clone();
    to.audiobooks = from.audiobooks.clone(); // 2.28: a song is an audiobook for everyone
    to.video_urls = from.video_urls.clone(); // 2.30: and its music video's address
    to.video_files = from.video_files.clone(); // 2.57: or its video file
    to.hidden_albums = from.hidden_albums.clone(); // 2.42: and whose albums are not whose
    to.same_names = from.same_names.clone(); // 2.62: and which artists only share a name
    to.genre_names = from.genre_names.clone(); // 2.65: and what genres from Wikipedia are called
    to.own_pictures = from.own_pictures.clone(); // 2.61: and an artist's picture, as the photo chosen for it is
}

/// The player state of the profile in use, with the computer's shared parts.
pub fn load_state() -> PlayerState {
    match other_dir() {
        None => playerstate::load(None),
        Some(dir) => {
            let mut st = playerstate::load(Some(&dir.join(playerstate::FILE_NAME)));
            match crate::keepfile::load(&playerstate::default_path()) {
                // 2.38.1: the profile's own copy of the shared parts, rather than none
                crate::keepfile::Loaded::Lost => {}
                first => copy_shared(&first.value().map(|v| PlayerState::from_json(&v)).unwrap_or_default(), &mut st),
            }
            st
        }
    }
}

/// Save the player state of the profile in use; the computer's shared parts also go into
/// the first profile's file, which keeps them for every profile.
pub fn save_state(st: &PlayerState) -> std::io::Result<PathBuf> {
    match other_dir() {
        None => playerstate::save(st, None),
        Some(dir) => {
            let saved = playerstate::save(st, Some(&dir.join(playerstate::FILE_NAME)))?;
            // 2.38.1: the first profile's file is another person's.  When it cannot be read now
            // it is left alone (reading it as empty put an empty one in its place), and the
            // shared parts go into it with a later save.
            let Ok(base) = playerstate::peek(None) else {
                crate::applog::warning("profiles", "The first profile's player.json could not be read now; it was left as it is.");
                return Ok(saved);
            };
            let mut base = base.unwrap_or_default();
            let before = base.clone();
            copy_shared(st, &mut base);
            if base != before {
                playerstate::save(&base, None)?;
            }
            Ok(saved)
        }
    }
}
