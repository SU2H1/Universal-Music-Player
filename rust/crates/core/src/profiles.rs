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
pub const PERSONAL_SETTINGS: [&str; 11] = [
    "language",
    "font_family",
    "text_size",
    "show_streaks",
    "library_layout",
    "theme",
    "scrobble",
    "scrobble_now_playing",
    "monthly_mix",
    "play_location",
    "device_eq_wins",
];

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
        Some(Profile {
            name: if name.is_empty() { default_name() } else { name },
            colour: if colour.is_empty() { COLOURS[0].to_string() } else { colour },
            created: v.get("created").and_then(Value::as_f64).filter(|t| t.is_finite()).unwrap_or(0.0),
            settings,
            id,
        })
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
        let Some(v) = std::fs::read_to_string(&p).ok().and_then(|t| json::parse(&t).ok()) else {
            return Profiles::default();
        };
        Profiles::from_json(&v)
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
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut tmp = p.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        let style = json::Style { indent: Some(2), compact: false, ensure_ascii: false, sort_keys: false };
        std::fs::write(&tmp, json::dumps(&self.to_json(), style) + "\n")?;
        std::fs::rename(&tmp, &p)?;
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
    /// the same language and look) and nothing else; its id.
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
        let used: Vec<&str> = self.profiles.iter().map(|p| p.colour.as_str()).collect();
        let colour = COLOURS.iter().find(|c| !used.contains(c)).unwrap_or(&COLOURS[self.profiles.len() % COLOURS.len()]);
        self.profiles.push(Profile { id: id.clone(), name, colour: colour.to_string(), created: now, settings: personal_of(cfg) });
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
    Profile { id: FIRST.into(), name: default_name(), colour: COLOURS[0].into(), created: now, settings: vec![] }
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
    let dir = profile_dir(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(plays)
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
    let id = active();
    if id == FIRST {
        String::new()
    } else {
        id
    }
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
}

/// The player state of the profile in use, with the computer's shared parts.
pub fn load_state() -> PlayerState {
    match other_dir() {
        None => playerstate::load(None),
        Some(dir) => {
            let mut st = playerstate::load(Some(&dir.join(playerstate::FILE_NAME)));
            copy_shared(&playerstate::load(None), &mut st);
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
            let mut base = playerstate::load(None);
            let before = base.clone();
            copy_shared(st, &mut base);
            if base != before {
                playerstate::save(&base, None)?;
            }
            Ok(saved)
        }
    }
}
