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
//! * 2.58 (the user's ask of 2026-12-26, "I would like mood changes to be transferred to pc"):
//!   the moods too ([`Moods`]): the other computer shows them as they are shown there, and the
//!   user's choices and own moods made on it are changes like the others.
//! * 2.58 (the same ask, "If there are profiles on PC, you should be able to select them"): the
//!   snapshot names the profiles of the computer with the songs.  The other one may ask for the
//!   lists of any of them, whichever is in use there, and its changes say whose they are.
//! * 2.59 (the user's report of 2026-12-26, "limited options for ..."): the songs the user made
//!   audiobooks, or took out of them, for every profile (`PlayerState::audiobooks`).
//! * 2.59.1 (the user's report of 2026-12-27, "I selected no instrumentals for shuffle but I got
//!   it"): the songs marked instrumental ([`Marks`]), read once a device asks for the library.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::json::{self, Obj, Value};
use crate::librarydata::{plays_from, plays_json};
use crate::moods::{self, Mood, OwnMood};
use crate::musiclib::Track;
use crate::netshare::song_hash;
use crate::playerstate::{PlayerState, Playlist};
use crate::profiles::Profile;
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

/// The part of a player's state that belongs to its library and is shared: likes, dislikes,
/// playlists, (2.58) the user's choices for the songs' moods and own moods, and (2.59) for the
/// audiobooks (paths, or the song's addresses on the other computer).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub liked: Vec<String>,
    pub disliked: Vec<String>,
    pub playlists: Vec<Playlist>,
    pub song_moods: BTreeMap<String, Vec<String>>,
    pub own_moods: Vec<OwnMood>,
    pub audiobooks: BTreeMap<String, bool>,
}

impl Data {
    pub fn of(state: &PlayerState) -> Data {
        Data {
            liked: state.liked.clone(),
            disliked: state.disliked.clone(),
            playlists: state.playlists.clone(),
            song_moods: state.song_moods.clone(),
            own_moods: state.own_moods.clone(),
            audiobooks: state.audiobooks.clone(),
        }
    }

    /// Puts this data into `state` in place of its own.
    pub fn put_into(&self, state: &mut PlayerState) {
        state.liked = self.liked.clone();
        state.disliked = self.disliked.clone();
        state.playlists = self.playlists.clone();
        state.song_moods = self.song_moods.clone();
        state.own_moods = self.own_moods.clone();
        state.audiobooks = self.audiobooks.clone();
    }

    /// 2.58: its part of an offer's generation: another one when any of it changed.
    pub fn hash_into(&self, h: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        (&self.liked, &self.disliked, &self.song_moods, &self.audiobooks).hash(h);
        for p in &self.playlists {
            (&p.id, &p.name, &p.songs, p.created.to_bits()).hash(h);
        }
        for o in &self.own_moods {
            (&o.name, o.auto).hash(h);
        }
    }
}

/// 2.58: the moods of a library's songs, by code.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moods {
    /// the moods of the user's own
    pub own: Vec<OwnMood>,
    /// the user's choices (`PlayerState::song_moods`)
    pub choices: BTreeMap<String, Vec<String>>,
    /// each analysed or edited song's mood as it is shown there (`moods::with_choices()`),
    /// without its sound
    pub shown: HashMap<String, Mood>,
}

impl Moods {
    fn of(tracks: &[Track], data: &Data, shown: &HashMap<String, Mood>) -> Moods {
        let mut out = Moods { own: data.own_moods.clone(), ..Default::default() };
        for t in tracks.iter().filter(|t| !crate::upnp::is_network_path(&t.path)) {
            let (choices, mood) = (data.song_moods.get(&t.path), shown.get(&t.path));
            if choices.is_none() && mood.is_none() {
                continue;
            }
            let code = song_hash(&t.path);
            if let Some(c) = choices {
                out.choices.insert(code.clone(), c.clone());
            }
            if let Some(m) = mood {
                out.shown.insert(code, Mood { sound: vec![], ..m.clone() });
            }
        }
        out
    }

    fn to_json(&self) -> Value {
        let strs = |v: &[String]| Value::Array(v.iter().map(|s| Value::Str(s.clone())).collect());
        let mut shown: Vec<(&String, &Mood)> = self.shown.iter().collect();
        shown.sort_by_key(|(code, _)| *code);
        let tenth = |x: f64| (x * 10.0).round() / 10.0;
        Obj::new()
            .put("own", moods::own_moods_json(&self.own))
            .put("choices", Value::Object(self.choices.iter().map(|(c, v)| (c.clone(), strs(v))).collect()))
            .put(
                "shown",
                Value::Object(
                    shown
                        .into_iter()
                        .map(|(code, m)| {
                            let row: Vec<Value> = vec![
                                m.mood.as_str().into(),
                                m.also.join(";").into(), // (the name of a mood has no semicolon)
                                m.by.into(),
                                m.bpm.into(),
                                tenth(m.energy).into(),
                                m.brightness.round().into(),
                                m.tempo.as_str().into(),
                                m.energy_label.as_str().into(),
                                m.key.as_str().into(),
                                m.mode.as_str().into(),
                            ];
                            (code.clone(), Value::Array(row))
                        })
                        .collect(),
                ),
            )
            .build()
    }

    fn from_json(v: &Value) -> Moods {
        let own = moods::own_moods_from(v.get("own"));
        let entries = |k: &str| v.get(k).and_then(Value::as_object).into_iter().flatten();
        let choices = entries("choices")
            .map(|(code, c)| (code.clone(), moods::clean_choices(c.as_array().into_iter().flatten().filter_map(Value::as_str), &own)))
            .filter(|(_, c)| !c.is_empty())
            .collect();
        let shown = entries("shown")
            .filter_map(|(code, row)| {
                let row = row.as_array()?;
                let s = |i: usize| row.get(i).and_then(Value::as_str).unwrap_or("").to_string();
                let n = |i: usize| row.get(i).and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(0.0);
                let by = [moods::BY_YOU, moods::BY_LEARNING].into_iter().find(|b| *b == s(2)).unwrap_or(moods::BY_ANALYSIS);
                let also = s(1).split(';').filter(|m| !m.is_empty()).map(str::to_string).collect();
                let (bpm, energy, brightness) = (n(3) as i64, n(4), n(5));
                let m = Mood { mood: s(0), also, by, bpm, energy, brightness, tempo: s(6), energy_label: s(7), key: s(8), mode: s(9), ..Default::default() };
                Some((code.clone(), m))
            })
            .collect();
        Moods { own, choices, shown }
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

/// 2.58: what a device has of the library from the answer before, told with its next question, so
/// that a like or a play does not bring everything again.  (For 10,000 songs and 20,000 plays an
/// answer is about 2 MB, also when it is packed, and one comes after every song that was played:
/// too much where mobile data is saved.)  An older version sends everything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Have {
    /// the marks of its songs and moods (`mark_of()`; "": none, or an answer of an older version)
    songs: String,
    moods: String,
    /// how many plays, and their mark: later ones are added to them
    plays: usize,
    heard: String,
}

impl Have {
    /// Whether the answer came from a version that leaves out what is known.
    pub fn is_told(&self) -> bool {
        !self.songs.is_empty()
    }

    pub fn to_query(&self) -> String {
        format!("{}-{}-{}-{}", self.songs, self.moods, self.plays, self.heard)
    }

    /// (anything else is a device that has nothing)
    pub fn from_query(text: &str) -> Have {
        let v: Vec<&str> = text.split('-').collect();
        let [songs, moods, plays, heard] = v[..] else { return Have::default() };
        let s = str::to_string;
        plays.parse().map(|plays| Have { songs: s(songs), moods: s(moods), plays, heard: s(heard) }).unwrap_or_default()
    }
}

/// A short mark of a part of the answer, another one whenever the part is.
fn mark_of(part: &Value) -> String {
    song_hash(&json::dumps(part, json::Style::COMPACT))
}

/// ... of the times of plays: one that was added in between or taken out changes it.
fn heard_mark(plays: &[Play]) -> String {
    use std::fmt::Write;
    let mut times = String::with_capacity(16 * plays.len());
    for p in plays {
        let _ = write!(times, "{:016x}", p.started.to_bits());
    }
    song_hash(&times)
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
    /// 2.58: the moods (None: from an older version, which does not tell them)
    pub moods: Option<Moods>,
    /// 2.59: the user's choices for the audiobooks, by code (None: from an older version, which
    /// does not tell them)
    pub audiobooks: Option<BTreeMap<String, bool>>,
    /// 2.59.1: the songs marked instrumental, by code
    pub instrumental: Marks,
    /// 2.58: that computer's profiles (none: they are off there, or it is an older version), and
    /// the id of the one whose likes, playlists, moods and plays these are
    pub profiles: Vec<Profile>,
    pub profile: String,
}

/// 2.59.1: the songs with LRCGET's instrumental mark, which stands in the lyrics file next to a
/// song or in its tags, where only the computer that has the songs can read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Marks {
    /// that computer has an older version, which does not tell them
    #[default]
    Untold,
    /// it is still reading them
    Reading,
    Songs(Vec<String>),
}

impl Marks {
    /// `songs` turned into what `f` makes of each (codes into addresses).
    fn map(&self, f: impl Fn(&String) -> Option<String>) -> Marks {
        match self {
            Marks::Songs(songs) => Marks::Songs(songs.iter().filter_map(f).collect()),
            other => other.clone(),
        }
    }

    fn from_json(v: Option<&Value>) -> Marks {
        match v {
            None => Marks::Untold,
            Some(Value::Array(a)) => Marks::Songs(a.iter().filter_map(Value::as_str).map(str::to_string).collect()),
            Some(_) => Marks::Reading,
        }
    }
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
    /// 2.58: each song's mood as it is shown there (None: that computer does not tell them)
    pub moods: Option<HashMap<String, Mood>>,
    /// 2.59: whether that computer tells its audiobooks (they are in `data`)
    pub tells_audiobooks: bool,
    /// 2.59.1: the songs marked instrumental there
    pub instrumental: Marks,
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
            moods: None,
            audiobooks: Some(data.audiobooks.iter().filter_map(|(p, v)| Some((code_of.get(p.as_str())?.clone(), *v))).collect()),
            instrumental: Marks::Untold,
            profiles: vec![],
            profile: String::new(),
        }
    }

    /// 2.58: with the moods, `shown` being each song's as this computer shows it.
    pub fn with_moods(mut self, tracks: &[Track], data: &Data, shown: &HashMap<String, Mood>) -> Snapshot {
        self.moods = Some(Moods::of(tracks, data, shown));
        self
    }

    /// 2.59.1: with the songs marked instrumental (None: they are still being read).
    pub fn with_instrumental(mut self, tracks: &[Track], marked: Option<&HashSet<String>>) -> Snapshot {
        self.instrumental = match marked {
            None => Marks::Reading,
            Some(m) => {
                let own = tracks.iter().filter(|t| m.contains(&t.path) && !crate::upnp::is_network_path(&t.path));
                Marks::Songs(own.map(|t| song_hash(&t.path)).collect())
            }
        };
        self
    }

    pub fn to_json(&self) -> String {
        self.to_json_without(&Have::default())
    }

    /// 2.58: ... without what the device that asks has already.
    pub fn to_json_without(&self, have: &Have) -> String {
        let strs = |v: &[String]| Value::Array(v.iter().map(|s| Value::Str(s.clone())).collect());
        let playlists = self
            .playlists
            .iter()
            .map(|p| Obj::new().put("id", p.id.as_str()).put("name", p.name.as_str()).put("created", p.created).put("songs", strs(&p.songs)).build())
            .collect();
        let songs = Value::Array(self.songs.iter().map(Track::to_json).collect());
        let songs_mark = mark_of(&songs);
        let moods = self.moods.as_ref().map(Moods::to_json);
        let moods_mark = moods.as_ref().map(mark_of).unwrap_or_default();
        let (has_songs, has_moods) = (have.songs == songs_mark, moods.is_some() && have.moods == moods_mark);
        let known = self.plays.get(..have.plays).filter(|p| !p.is_empty() && heard_mark(p) == have.heard).map_or(0, <[Play]>::len);
        let left: Vec<Value> = [(has_songs, "songs"), (has_moods, "moods"), (known > 0, "plays")].into_iter().filter(|(has, _)| *has).map(|(_, what)| what.into()).collect();
        let body = Obj::new()
            .put("format", FORMAT)
            .put("version", VERSION)
            .put("name", self.name.as_str())
            .put("generation", self.generation as i64)
            .put("media_port", self.media_port as i64)
            .put_if("left", !left.is_empty(), || Value::Array(left))
            .put_if("songs", !has_songs, || songs)
            .put("songs_mark", songs_mark.as_str())
            .put("liked", strs(&self.liked))
            .put("disliked", strs(&self.disliked))
            .put("playlists", Value::Array(playlists))
            .put("plays", plays_json(&self.plays[known..], true))
            .put_if("moods", moods.is_some() && !has_moods, || moods.unwrap_or(Value::Null))
            .put_if("moods_mark", !moods_mark.is_empty(), || moods_mark.as_str().into())
            .put_if("audiobooks", self.audiobooks.is_some(), || {
                Value::Object(self.audiobooks.iter().flatten().map(|(c, v)| (c.clone(), Value::Bool(*v))).collect())
            })
            .put_if("instrumental", self.instrumental != Marks::Untold, || match &self.instrumental {
                Marks::Songs(codes) => strs(codes),
                _ => Value::Null,
            })
            .put_if("profiles", !self.profiles.is_empty(), || crate::profiles::shared_json(&self.profiles))
            .put_if("profile", !self.profile.is_empty(), || self.profile.as_str().into())
            .build();
        json::dumps(&body, json::Style::COMPACT)
    }

    pub fn from_json(text: &str) -> Result<Snapshot, String> {
        Snapshot::from_answer(text, None).map(|(snap, _)| snap)
    }

    /// 2.58: the snapshot of an answer, what it leaves out taken from the one `before`; and what to
    /// say with the next question.
    pub fn from_answer(text: &str, before: Option<&Snapshot>) -> Result<(Snapshot, Have), String> {
        let v = json::parse(text).map_err(|_| BAD_LIBRARY.to_string())?;
        if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(BAD_LIBRARY.into());
        }
        let left = |what: &str| v.get("left").and_then(Value::as_array).is_some_and(|l| l.iter().any(|x| x.as_str() == Some(what)));
        let mark = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let before = match before {
            Some(b) => b,
            None if v.get("left").is_some() => return Err(BAD_LIBRARY.into()),
            None => &Snapshot::default(),
        };
        let strs = |v: Option<&Value>| -> Vec<String> {
            v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
        };
        let songs = match v.get("songs").and_then(Value::as_array) {
            _ if left("songs") => before.songs.clone(),
            Some(a) => a.iter().filter_map(Track::from_json).collect(),
            None => vec![],
        };
        let mut plays = if left("plays") { before.plays.clone() } else { vec![] };
        plays.extend(plays_from(v.get("plays")));
        let moods = if left("moods") { before.moods.clone() } else { v.get("moods").filter(|m| m.as_object().is_some()).map(Moods::from_json) };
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
        let have = Have { songs: mark("songs_mark"), moods: mark("moods_mark"), plays: plays.len(), heard: heard_mark(&plays) };
        let snap = Snapshot {
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            generation: v.get("generation").and_then(Value::as_i64).unwrap_or(0).max(0) as u64,
            media_port: v.get("media_port").and_then(Value::as_i64).filter(|p| (1..=65535).contains(p)).unwrap_or(0) as u16,
            songs,
            liked: strs(v.get("liked")),
            disliked: strs(v.get("disliked")),
            playlists,
            plays,
            moods,
            audiobooks: v.get("audiobooks").and_then(Value::as_object).map(|o| o.iter().filter_map(|(c, v)| Some((c.clone(), v.as_bool()?))).collect()),
            instrumental: Marks::from_json(v.get("instrumental")),
            profiles: crate::profiles::shared_from(v.get("profiles")),
            profile: v.get("profile").and_then(Value::as_str).unwrap_or("").to_string(),
        };
        Ok((snap, have))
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
        let moods = self.moods.as_ref();
        let song_moods = moods.map(|m| m.choices.iter().filter_map(|(c, v)| Some((of_code(c)?, v.clone()))).collect()).unwrap_or_default();
        Local {
            name: self.name.clone(),
            generation: self.generation,
            tracks,
            data: Data {
                liked,
                disliked,
                playlists: self.playlists.iter().map(|p| Playlist { songs: urls(&p.songs), ..p.clone() }).collect(),
                song_moods,
                own_moods: moods.map(|m| m.own.clone()).unwrap_or_default(),
                audiobooks: self.audiobooks.iter().flatten().filter_map(|(c, v)| Some((of_code(c)?, *v))).collect(),
            },
            plays: self.plays.iter().filter_map(|p| Some(Play { path: url(&p.path)?, ..p.clone() })).collect(),
            moods: moods.map(|m| m.shown.iter().filter_map(|(c, v)| Some((of_code(c)?, v.clone()))).collect()),
            tells_audiobooks: self.audiobooks.is_some(),
            instrumental: self.instrumental.map(of_code),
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
    /// 2.58: a new mood of the user's own, or the one called `old` with another name or `auto`
    OwnMood { old: Option<String>, name: String, auto: bool },
    DeleteOwnMood { name: String },
    /// 2.58: all the user's choices for a song's moods (none: the analysis decides again)
    SongMoods { code: String, choices: Vec<String> },
    /// 2.58: a new profile of that computer (its app makes it, `apply()` leaves it out)
    NewProfile { name: String },
    /// 2.59: the user's choice whether a song is an audiobook (None: its genre or file type
    /// decides again), for every profile of that computer
    Audiobook { code: String, choice: Option<bool> },
}

/// 2.58: what changed in the moods, the own moods first: the songs' choices name them.
fn diff_moods(before: &Data, after: &Data, out: &mut Vec<Change>) {
    // (the state as the other computer has it once it has applied what is sent so far, so that a
    // new name is not also sent for every song in the mood)
    let mut there = PlayerState { own_moods: before.own_moods.clone(), song_moods: before.song_moods.clone(), ..Default::default() };
    let same_count = before.own_moods.len() == after.own_moods.len();
    for o in before.own_moods.iter().filter(|o| !same_count && !after.own_moods.iter().any(|a| a.name == o.name)) {
        there.delete_own_mood(&o.name);
        out.push(Change::DeleteOwnMood { name: o.name.clone() });
    }
    for (i, a) in after.own_moods.iter().enumerate() {
        // one mood is changed at a time, and it keeps its place
        let was = if same_count { before.own_moods.get(i) } else { before.own_moods.iter().find(|o| o.name == a.name) };
        if was == Some(a) {
            continue;
        }
        let old = was.map(|o| o.name.clone());
        let _ = there.save_own_mood(old.as_deref(), &a.name, a.auto);
        out.push(Change::OwnMood { old, name: a.name.clone(), auto: a.auto });
    }
    let songs: std::collections::BTreeSet<&String> = there.song_moods.keys().chain(after.song_moods.keys()).collect();
    for url in songs {
        let now = after.song_moods.get(url).map(Vec::as_slice).unwrap_or(&[]);
        if there.song_moods_of(url) != now {
            if let Some(code) = code_of_url(url) {
                out.push(Change::SongMoods { code, choices: now.to_vec() });
            }
        }
    }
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
    if (&before.own_moods, &before.song_moods) != (&after.own_moods, &after.song_moods) {
        diff_moods(before, after, &mut out);
    }
    let songs: std::collections::BTreeSet<&String> = before.audiobooks.keys().chain(after.audiobooks.keys()).collect();
    for url in songs {
        let choice = after.audiobooks.get(url).copied();
        if before.audiobooks.get(url).copied() != choice {
            out.extend(code_of_url(url).map(|code| Change::Audiobook { code, choice }));
        }
    }
    out
}

/// Plays made on this computer, for the other one (by code).
pub fn plays_change(plays: &[Play]) -> Option<Change> {
    let plays: Vec<Play> = plays.iter().filter_map(|p| Some(Play { path: code_of_url(&p.path)?, ..p.clone() })).collect();
    (!plays.is_empty()).then_some(Change::Plays(plays))
}

/// The body of a request with changes, to the lists of the profile `profile` ("": of whoever
/// uses that computer now).
pub fn changes_to_json(changes: &[Change], profile: &str) -> String {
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
            Change::OwnMood { old, name, auto } => Obj::new()
                .put("kind", "own_mood")
                .put_if("old", old.is_some(), || old.as_deref().unwrap_or("").into())
                .put("name", name.as_str())
                .put("auto", *auto)
                .build(),
            Change::DeleteOwnMood { name } => Obj::new().put("kind", "delete_own_mood").put("name", name.as_str()).build(),
            Change::NewProfile { name } => Obj::new().put("kind", "new_profile").put("name", name.as_str()).build(),
            Change::Audiobook { code, choice } => {
                Obj::new().put("kind", "audiobook").put("code", code.as_str()).put_if("on", choice.is_some(), || Value::Bool(*choice == Some(true))).build()
            }
            Change::SongMoods { code, choices } => Obj::new().put("kind", "song_moods").put("code", code.as_str()).put("choices", strs(choices)).build(),
        })
        .collect();
    let body = Obj::new().put("format", FORMAT).put_if("profile", !profile.is_empty(), || profile.into()).put("changes", Value::Array(list)).build();
    json::dumps(&body, json::Style::COMPACT)
}

/// The changes of a request, and whose lists they are for.
pub fn changes_from_json(text: &str) -> Option<(String, Vec<Change>)> {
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
            "own_mood" => Change::OwnMood { old: Some(s(c, "old")).filter(|o| !o.is_empty()), name: s(c, "name"), auto: c.get("auto").is_some_and(Value::truthy) },
            "delete_own_mood" => Change::DeleteOwnMood { name: s(c, "name") },
            "new_profile" => Change::NewProfile { name: s(c, "name") },
            "song_moods" => Change::SongMoods { code: s(c, "code"), choices: strs(c, "choices").unwrap_or_default() },
            "audiobook" => Change::Audiobook { code: s(c, "code"), choice: c.get("on").and_then(Value::as_bool) },
            _ => continue, // a kind of a newer version
        };
        out.push(change);
    }
    Some((s(&v, "profile"), out))
}

/// What [`apply()`] did.
#[derive(Debug, Default, PartialEq)]
pub struct Applied {
    /// the state changed (save it)
    pub changed: bool,
    /// plays for the history, by path
    pub plays: Vec<Play>,
    /// 2.58: the moods changed (they are among what is `changed`)
    pub moods: bool,
    /// 2.58: the own moods that have another name now (before, after), and the deleted ones
    pub renamed_moods: Vec<(String, String)>,
    pub deleted_moods: Vec<String>,
    /// 2.59: the choices for the audiobooks changed (they are among what is `changed`)
    pub audiobooks: bool,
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
            Change::OwnMood { old, name, auto } => {
                // (one that is not there any more, or was made here meanwhile: nothing to change;
                // a name that is taken here is refused, and the next snapshot says so)
                let old = old.as_deref().filter(|o| state.own_moods.iter().any(|m| m.name == *o));
                let had = state.own_moods.clone();
                if let Ok(now) = state.save_own_mood(old, name, *auto) {
                    if let Some(old) = old.filter(|o| *o != now) {
                        out.renamed_moods.push((old.to_string(), now));
                    }
                    out.moods |= state.own_moods != had;
                }
            }
            Change::DeleteOwnMood { name } => {
                if state.own_moods.iter().any(|m| m.name == *name) {
                    state.delete_own_mood(name);
                    out.deleted_moods.push(name.clone());
                    out.moods = true;
                }
            }
            Change::SongMoods { code, choices } => {
                let Some(path) = path_of(code) else { continue };
                let now = moods::clean_choices(choices.iter().map(String::as_str), &state.own_moods);
                if state.song_moods_of(&path) != now {
                    match now.is_empty() {
                        true => state.song_moods.remove(&path),
                        false => state.song_moods.insert(path, now),
                    };
                    out.moods = true;
                }
            }
            Change::NewProfile { .. } => {}
            Change::Audiobook { code, choice } => {
                let Some(path) = path_of(code) else { continue };
                let before = state.audiobooks.get(&path).copied();
                match choice {
                    Some(on) => state.audiobooks.insert(path, *on),
                    None => state.audiobooks.remove(&path),
                };
                out.audiobooks |= before != *choice;
            }
        }
    }
    out.changed |= out.moods || out.audiobooks;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.58: the moods as the computer with the songs shows them, and the changes made on the
    /// other one, which end the same on both.
    /// 2.58: an answer leaves out what the device has from the one before.
    #[test]
    fn what_a_device_has_is_not_sent_again() {
        let track = |n: usize| Track { path: format!("/m/{n}.flac"), title: format!("Song {n}"), ..Default::default() };
        let mut tracks: Vec<Track> = (0..200).map(track).collect();
        let play = |n: usize, at: f64| Play { path: format!("/m/{n}.flac"), started: at, seconds: 100.5, ..Default::default() };
        let mut plays: Vec<Play> = (0..300).map(|i| play(i % 200, 1000.25 + i as f64)).collect();
        let mut shown: HashMap<String, Mood> = tracks.iter().map(|t| (t.path.clone(), Mood { mood: "Sad".into(), bpm: 90, ..Default::default() })).collect();
        let mut data = Data::default();
        let answer = |tracks: &[Track], data: &Data, plays: &[Play], shown: &HashMap<String, Mood>, have: &Have| {
            let snap = Snapshot::of("PC", 1, 7, tracks, data, plays).with_moods(tracks, data, shown);
            (snap.to_json_without(have), snap)
        };
        let (text, whole) = answer(&tracks, &data, &plays, &shown, &Have::default());
        let (mut snap, mut have) = Snapshot::from_answer(&text, None).unwrap();
        assert_eq!(snap, whole);
        assert!(have.is_told() && Have::from_query(&have.to_query()) == have);
        let everything = text.len();

        // a like and a play, as after every song: a small answer, and the same as a whole one
        data.liked.push("/m/3.flac".into());
        plays.push(play(3, 5000.0));
        let (text, whole) = answer(&tracks, &data, &plays, &shown, &have);
        assert!(text.len() * 40 < everything, "{} of {everything}", text.len());
        (snap, have) = Snapshot::from_answer(&text, Some(&snap)).unwrap();
        assert_eq!(snap, whole);

        // a play in between, a play taken out, other moods, another song: that part comes whole
        plays.insert(5, play(9, 1004.5));
        let (text, whole) = answer(&tracks, &data, &plays, &shown, &have);
        assert!(text.contains("\"left\":[\"songs\",\"moods\"]"));
        (snap, have) = Snapshot::from_answer(&text, Some(&snap)).unwrap();
        assert_eq!(snap, whole);
        plays.remove(0);
        shown.get_mut("/m/1.flac").unwrap().mood = "Happy".into();
        tracks.push(track(200));
        let (text, whole) = answer(&tracks, &data, &plays, &shown, &have);
        assert!(!text.contains("\"left\""));
        (snap, have) = Snapshot::from_answer(&text, Some(&snap)).unwrap();
        assert_eq!(snap, whole);

        // no plays yet; what is no answer to this device; an older version's
        let (text, whole) = answer(&tracks, &data, &[], &shown, &have);
        assert_eq!(Snapshot::from_answer(&text, Some(&snap)).unwrap().0, whole);
        let (text, _) = answer(&tracks, &data, &plays, &shown, &have);
        assert_eq!(Snapshot::from_answer(&text, None).unwrap_err(), BAD_LIBRARY);
        assert_eq!(Have::from_query("what-ever"), Have::default());
        assert_eq!(Have::from_query("a-b-many-c"), Have::default());
        let old = "{\"format\": \"".to_string() + FORMAT + "\", \"songs\": []}";
        assert!(!Snapshot::from_answer(&old, None).unwrap().1.is_told());
    }

    #[test]
    fn moods_come_and_go_back() {
        let track = |p: &str| Track { path: p.into(), title: p.into(), ..Default::default() };
        let tracks = [track("/m/a.flac"), track("/m/b.flac"), track("/m/c.flac")];
        let mut pc = PlayerState::default();
        pc.save_own_mood(None, "Drive", true).unwrap();
        pc.set_song_mood(&["/m/a.flac".to_string()], "Drive");
        let shown: HashMap<String, Mood> = [
            ("/m/a.flac", Mood { mood: "Sad".into(), also: vec!["Drive".into()], by: moods::BY_YOU, bpm: 80, energy: -20.04, ..Default::default() }),
            ("/m/b.flac", Mood { mood: "Happy".into(), bpm: 128, tempo: "Up-tempo".into(), key: "A".into(), mode: "minor".into(), sound: vec![1, 2], ..Default::default() }),
        ]
        .map(|(p, m)| (p.to_string(), m))
        .into();
        let data = Data::of(&pc);
        let snap = Snapshot::of("PC", 1, 52100, &tracks, &data, &[]).with_moods(&tracks, &data, &shown);
        let snap = Snapshot::from_json(&snap.to_json()).unwrap();
        let there = snap.for_host("192.168.1.5");
        let url = |i: usize| there.tracks[i].path.clone();
        let moods_there = there.moods.as_ref().unwrap();
        assert_eq!(moods_there.len(), 2);
        let a = &moods_there[&url(0)];
        assert_eq!((a.mood.as_str(), &a.also[..], a.by, a.energy), ("Sad", &["Drive".to_string()][..], moods::BY_YOU, -20.0));
        let b = &moods_there[&url(1)];
        assert_eq!((b.bpm, b.tempo.as_str(), b.key.as_str(), b.mode.as_str(), b.by, b.sound.len()), (128, "Up-tempo", "A", "minor", moods::BY_ANALYSIS, 0));
        assert_eq!(there.data.song_moods[&url(0)], ["Drive"]);

        // on the phone: another name, a song put into it, one taken back to the analysis, a new
        // mood, and one deleted
        let mut phone = PlayerState::default();
        there.data.put_into(&mut phone);
        let path_of = |code: &str| tracks.iter().find(|t| song_hash(&t.path) == code).map(|t| t.path.clone());
        let mut step = |phone: &mut PlayerState, change: &dyn Fn(&mut PlayerState)| {
            let before = Data::of(phone);
            change(phone);
            let (whose, changes) = changes_from_json(&changes_to_json(&diff(&before, &Data::of(phone)), "ab12")).unwrap();
            assert_eq!(whose, "ab12");
            let applied = apply(&changes, &mut pc, &path_of);
            assert!(applied.changed && applied.moods);
            let same = Snapshot::of("PC", 2, 52100, &tracks, &Data::of(&pc), &[]).with_moods(&tracks, &Data::of(&pc), &shown).for_host("192.168.1.5").data;
            assert_eq!((&same.song_moods, &same.own_moods), (&phone.song_moods, &phone.own_moods));
            (changes, applied)
        };
        let (changes, applied) = step(&mut phone, &|p| {
            p.save_own_mood(Some("Drive"), "Night Drive", false).unwrap();
        });
        assert_eq!(changes, [Change::OwnMood { old: Some("Drive".into()), name: "Night Drive".into(), auto: false }], "the songs are not sent again");
        assert_eq!(applied.renamed_moods, [("Drive".to_string(), "Night Drive".to_string())]);
        step(&mut phone, &|p| {
            p.set_song_mood(&[url(1), url(2)], "Night Drive");
            p.set_song_mood(&[url(1)], "not:Happy");
        });
        let (changes, _) = step(&mut phone, &|p| {
            p.set_song_mood(&[url(1)], "");
        });
        assert_eq!(changes, [Change::SongMoods { code: song_hash("/m/b.flac"), choices: vec![] }]);
        step(&mut phone, &|p| {
            p.save_own_mood(None, "Focus", true).unwrap();
            p.set_song_mood(&[url(0)], "Focus");
        });
        let (changes, applied) = step(&mut phone, &|p| p.delete_own_mood("Night Drive"));
        assert_eq!((changes.len(), applied.deleted_moods), (1, vec!["Night Drive".to_string()]));
        // a computer of an older version tells no moods, and skips what it does not know
        assert_eq!(Snapshot::from_json(&Snapshot::of("PC", 1, 1, &tracks, &data, &[]).to_json()).unwrap().for_host("h").moods, None);
        assert_eq!(changes_from_json(r#"{"changes":[{"kind":"of a newer version"}]}"#), Some((String::new(), vec![])));
        // what is refused changes nothing
        let refused = [Change::OwnMood { old: None, name: "Focus".into(), auto: false }, Change::DeleteOwnMood { name: "?".into() }, Change::SongMoods { code: "?".into(), choices: vec![] }];
        assert_eq!(apply(&refused, &mut pc, &path_of), Applied::default());
    }

    /// 2.59.1: the songs marked instrumental, by code there and by address here.
    #[test]
    fn instrumental_marks_are_told() {
        let track = |p: &str| Track { path: p.into(), title: p.into(), ..Default::default() };
        let tracks = [track("/m/a.flac"), track("/m/b.flac"), track("http://h/c.flac")];
        let told = |snap: Snapshot| Snapshot::from_json(&snap.to_json()).unwrap().for_host("h").instrumental;
        let snap = || Snapshot::of("PC", 1, 80, &tracks, &Data::default(), &[]);
        assert_eq!(told(snap()), Marks::Untold, "an older version");
        assert_eq!(told(snap().with_instrumental(&tracks, None)), Marks::Reading);
        assert_eq!(told(snap().with_instrumental(&tracks, Some(&HashSet::new()))), Marks::Songs(vec![]));
        let marked = ["/m/b.flac", "/m/gone.flac", "http://h/c.flac"].map(String::from).into();
        assert_eq!(told(snap().with_instrumental(&tracks, Some(&marked))), Marks::Songs(vec![media_url("h", 80, &song_hash("/m/b.flac"), "flac")]));
    }

    /// 2.59: the user's choices for the audiobooks, there and back.
    #[test]
    fn audiobooks_come_and_go_back() {
        let track = |p: &str| Track { path: p.into(), title: p.into(), ..Default::default() };
        let tracks = [track("/m/a.flac"), track("/m/b.flac"), track("/m/c.flac")];
        let path_of = |code: &str| tracks.iter().find(|t| song_hash(&t.path) == code).map(|t| t.path.clone());
        let mut pc = PlayerState::default();
        pc.audiobooks = [("/m/a.flac".to_string(), true), ("/m/gone.flac".to_string(), true)].into();
        let snap = Snapshot::of("PC", 1, 7, &tracks, &Data::of(&pc), &[]);
        let there = Snapshot::from_json(&snap.to_json()).unwrap().for_host("h");
        let url = |i: usize| there.tracks[i].path.clone();
        assert!(there.tells_audiobooks);
        assert_eq!(there.data.audiobooks, [(url(0), true)].into());

        let mut phone = PlayerState::default();
        there.data.put_into(&mut phone);
        let before = Data::of(&phone);
        phone.set_audiobook(&url(0), false, false); // (as its genre says)
        phone.set_audiobook(&url(1), true, false);
        phone.set_audiobook(&url(2), false, true);
        let (_, changes) = changes_from_json(&changes_to_json(&diff(&before, &Data::of(&phone)), "")).unwrap();
        assert_eq!(changes.len(), 3);
        for (path, choice) in [("/m/a.flac", None), ("/m/b.flac", Some(true)), ("/m/c.flac", Some(false))] {
            assert!(changes.contains(&Change::Audiobook { code: song_hash(path), choice }), "{changes:?}");
        }
        let applied = apply(&changes, &mut pc, &path_of);
        assert!(applied.changed && applied.audiobooks && !applied.moods);
        assert_eq!(pc.audiobooks, [("/m/b.flac".to_string(), true), ("/m/c.flac".to_string(), false), ("/m/gone.flac".to_string(), true)].into());
        assert_eq!(apply(&changes, &mut pc, &path_of), Applied::default(), "the second time nothing changes");

        // an older version tells none
        let old = "{\"format\": \"".to_string() + FORMAT + "\", \"songs\": []}";
        assert!(!Snapshot::from_json(&old).unwrap().for_host("h").tells_audiobooks);
    }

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
