//! 2.56: what add-ons ask the player for (`realhires::addonreach`): the calls of `ASKS` are
//! carried out here (`Player::addon_asks()`), while the add-on waits.  Each goes the way the
//! user's own clicks go, so the player's rules hold for it: only songs of the library are
//! changed, and only once the user has said yes to the player's own question (`Question`); they are
//! deleted as Delete Song… deletes them; lyrics come through the player's one queue; and of the
//! playlists an add-on changes only those it made.
//!
//! Also here: what an add-on's answer may hold besides its windows (`addon_says()`), the rows it
//! shows among what runs in the background (`AddonJob`), and the messages for the add-ons that
//! follow something (`addon_changes()`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use realhires::addonreach::{self as reach, Known, Query};
use realhires::addons::{self as a, Status, Want};
use realhires::addonwindow as w;
use realhires::json::{Obj, Value};
use realhires::musiclib::Track;
use realhires::tagedit::{self, Changes};
use realhires::{i18n::tr_name, tr, trash, upnp};

use crate::jobs::{Job, JobKind};
use crate::look::{self, Palette};
use crate::player::{ConfirmAction, Page, Player, SleepTimer, GROUPINGS};

/// The questions of one add-on that may wait for the user.
const MAX_QUESTIONS: usize = 3;
/// How often it is looked whether something followed has changed.
const LOOK: Duration = Duration::from_millis(250);
/// The song is somewhere else than it should be by this much: the user moved it.
const JUMP: f64 = 1.5;
/// The lists of songs worked out last that are kept.
const LISTS: usize = 6;
const ELSEWHERE: &str = "The songs of another computer's library are in use: they are changed on that computer.";

/// A question of an add-on, in the player's own window.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub addon: String,
    pub title: String,
    pub text: String,
    pub yes: String,
    pub no: String,
    pub then: Then,
}

/// What follows a yes.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// the add-on is told, under this key (and of a no)
    Say(String),
    Tags(Vec<(String, Changes)>),
    /// the song, and its lyrics
    Lyrics(String, String),
}

/// A row of an add-on among what runs in the background.
#[derive(Clone, Debug, PartialEq)]
pub struct AddonJob {
    addon: String,
    text: String,
    value: Option<f32>,
    /// the key the add-on is told when the user stops it ("": it cannot be stopped)
    stop: String,
}

/// What is asked for besides the part of it, and what it was worked out from.
type ListKey = (Query, u64, u64, u64);

#[derive(Default)]
pub struct Reach {
    questions: VecDeque<(String, ConfirmAction)>,
    pub(crate) jobs: Vec<AddonJob>,
    lists: VecDeque<(ListKey, Arc<Vec<String>>)>,
    plays: Option<(u64, Arc<HashMap<String, i64>>)>,
    /// what the followers were told last of each topic, and when it was looked at
    seen: HashMap<&'static str, u64>,
    looked: Option<Instant>,
    /// where the song was, when, and whether it was playing
    was: Option<(String, f64, Instant, bool)>,
    /// the add-on whose tags are being written
    tagging: Option<String>,
    /// (tests) every answer of the add-ons
    #[cfg(test)]
    pub answers: Vec<(String, Value)>,
}

fn text<'v>(v: &'v Value, key: &str) -> &'v str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn number(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn index(v: &Value, key: &str) -> Option<usize> {
    number(v, key).filter(|n| *n >= 0.0).map(|n| n as usize)
}

/// A text of an add-on for a question or a row, at most `limit` letters.
fn shown(v: &Value, key: &str, limit: usize) -> String {
    text(v, key).trim().chars().filter(|c| !c.is_control() || *c == '\n').take(limit).collect()
}

fn hash(of: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

/// The theme's colours, for pictures and pages that go with it.
pub(crate) fn colours_json(pal: &Palette) -> Value {
    let hex = |c: egui::Color32| {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    Obj::new()
        .put("background", hex(pal.bg))
        .put("sidebar", hex(pal.sidebar))
        .put("text", hex(pal.text))
        .put("secondary", hex(pal.secondary))
        .put("separator", hex(pal.separator))
        .put("accent", hex(pal.accent))
        .put("on_accent", hex(pal.on_accent))
        .put("hover", hex(pal.hover))
        .put("row", hex(pal.zebra))
        .put("dark", pal.dark)
        .build()
}

impl Player {
    /// Every frame: carries out what the add-ons ask for.
    pub(crate) fn addon_asks(&mut self) {
        for ask in self.addons.list.bridge.desk.take() {
            // (an add-on that has given up waiting must not see it done later)
            if !ask.take() {
                continue;
            }
            let answer = self.addon_call(&ask.addon, &ask.call, &ask.data).unwrap_or_else(reach::error);
            ask.answer(answer);
        }
    }

    fn addon_call(&mut self, addon: &str, call: &str, data: &Value) -> Result<Value, String> {
        let name = self.addons.list.entry(addon).map(|e| e.manifest.name.clone()).unwrap_or_default();
        match call {
            "library" => self.library_part(data),
            "songs" => {
                let paths: Vec<String> = reach::paths(data, "songs").into_iter().take(reach::MAX_ANSWER).collect();
                Ok(Obj::new().put("items", Value::Array(self.details_of(&paths))).build())
            }
            "history" => Ok(self.history_part(data)),
            "queue" => Ok(self.queue_part(data)),
            "player" => Ok(self.player_json()),
            "play_songs" => self.play_asked(&name, data),
            "queue_songs" => {
                let songs = self.playable(data)?;
                self.queue_songs(&songs, data.get("next").and_then(Value::as_bool).unwrap_or(false));
                Ok(reach::done())
            }
            "change_queue" => self.queue_asked(data),
            "set_player" => self.set_asked(data),
            "rate" => self.rate_asked(data),
            "playlist" => self.playlist_asked(addon, data),
            "go_to" => self.go_asked(data),
            "play_address" => {
                let (track, cover) = reach::address_track(data)?;
                let path = track.path.clone();
                self.know_address(track, &cover);
                if data.get("queue").and_then(Value::as_bool) == Some(true) {
                    self.queue_songs(&[path], false);
                } else {
                    self.play_list(vec![path], None, &name);
                }
                Ok(reach::done())
            }
            "address_info" => self.address_asked(data),
            "show" => {
                self.addon_says(addon, &name, data, false);
                Ok(reach::done())
            }
            "ask" => {
                let (key, question) = (text(data, "key"), shown(data, "text", a::MAX_DESCRIPTION));
                if key.is_empty() || question.is_empty() {
                    return Err("ask needs a key and a text.".into());
                }
                let or = |key: &str, other: &str| Some(shown(data, key, 40)).filter(|t| !t.is_empty()).unwrap_or(other.to_string());
                let q = Question {
                    addon: addon.to_string(),
                    title: name,
                    text: question,
                    yes: or("yes", tr!("OK")),
                    no: or("no", tr!("Cancel")),
                    then: Then::Say(key.to_string()),
                };
                self.put_question(addon, ConfirmAction::Addon(Box::new(q)))
            }
            "change_tags" => self.tags_asked(addon, &name, data),
            "save_lyrics" => self.lyrics_asked(addon, &name, data),
            "get_lyrics" => {
                let songs = self.own_songs(data)?;
                self.scanner.download_lyrics_now(songs);
                Ok(reach::done())
            }
            "delete_songs" => {
                let songs = self.deletable(&self.own_songs(data)?);
                if songs.is_empty() {
                    return Err("None of the songs' files is there.".into());
                }
                let who = |text: String| format!("{}\n\n{text}", tr!("{name} asks for this.", name = name));
                let (title, text) = crate::delete::question(&songs, None, trash::How::Trash);
                let (_, permanent_text) = crate::delete::question(&songs, None, trash::How::Permanent);
                let paths = songs.into_iter().map(|t| t.path).collect();
                let q = ConfirmAction::DeleteSongs { title, text: who(text), permanent_text: who(permanent_text), paths, permanent: false };
                self.put_question(addon, q)
            }
            _ => Err(format!("This player does not know {call:?}.")),
        }
    }

    // ------------------------------------------------------------------ to read ---
    /// The songs named that can be played.
    fn playable(&self, data: &Value) -> Result<Vec<String>, String> {
        let mut songs = reach::paths(data, "songs");
        songs.retain(|p| self.lib.has(p));
        if songs.is_empty() {
            return Err("None of the songs is in the library.".into());
        }
        Ok(songs)
    }

    /// The songs named that are the library's own files, which may be changed.
    fn own_songs(&self, data: &Value) -> Result<Vec<String>, String> {
        if self.connlib.is_connected() {
            return Err(ELSEWHERE.into());
        }
        let mut songs = reach::paths(data, "songs");
        songs.retain(|p| self.lib.by_path.contains_key(p) && !upnp::is_network_path(p));
        if songs.is_empty() {
            return Err("None of the songs is in the library.".into());
        }
        Ok(songs)
    }

    fn play_counts(&mut self) -> Arc<HashMap<String, i64>> {
        match &self.addons.reach.plays {
            Some((gen, plays)) if *gen == self.history_gen => plays.clone(),
            _ => {
                let plays = Arc::new(self.history.as_ref().map(|h| h.play_counts()).unwrap_or_default());
                self.addons.reach.plays = Some((self.history_gen, plays.clone()));
                plays
            }
        }
    }

    /// The songs with all the library knows of them (those it does not have are left out).
    fn details_of(&mut self, paths: &[String]) -> Vec<Value> {
        let plays = self.play_counts();
        let set = |l: &[String]| l.iter().cloned().collect::<HashSet<String>>();
        let (liked, disliked) = (set(&self.state.liked), set(&self.state.disliked));
        let of = |t: &Track| {
            let known = Known {
                liked: liked.contains(&t.path),
                disliked: disliked.contains(&t.path),
                plays: plays.get(&t.path).copied().unwrap_or(0),
                moods: self.moods.map.get(&t.path).map(|m| m.moods().map(str::to_string).collect()).unwrap_or_default(),
                album: t.song().album_key(),
            };
            reach::details_json(t, &known)
        };
        paths.iter().filter_map(|p| self.lib.track(p)).map(of).collect()
    }

    /// The songs of an album, a genre, a playlist and so on.
    fn songs_in(&self, kind: &str, id: &str) -> Result<Vec<&Track>, String> {
        let none = || format!("There is none of the {kind} with the id {id:?}.");
        let of = |paths: &[String]| paths.iter().filter_map(|p| self.lib.track(p)).collect::<Vec<_>>();
        Ok(match kind {
            "albums" => self.lib.album_index.get(id).map(|i| self.lib.albums[*i].tracks.iter().collect()).ok_or_else(none)?,
            "playlists" => of(&self.state.playlist(id).ok_or_else(none)?.songs),
            "moods" => of(&self.mood_page_songs("mood", id)),
            "liked" => of(&self.state.liked),
            "disliked" => of(&self.state.disliked),
            _ => self.lib.find_group(kind, id).map(|i| self.lib.groups(kind)[i].tracks.iter().collect()).ok_or_else(none)?,
        })
    }

    /// The songs asked for, in their order.
    fn songs_asked(&mut self, q: &Query) -> Result<Arc<Vec<String>>, String> {
        let key = (Query { from: 0, count: 0, ..q.clone() }, self.lib.gen, self.likes_gen, self.history_gen);
        // (a playlist and the moods change without a number to tell)
        let kept = !q.within.as_ref().is_some_and(|(k, _)| matches!(k.as_str(), "playlists" | "moods"));
        if let Some((_, songs)) = self.addons.reach.lists.iter().find(|l| kept && l.0 == key) {
            return Ok(songs.clone());
        }
        let plays = if q.sort == "plays" { self.play_counts() } else { Default::default() };
        let songs = match &q.within {
            Some((kind, id)) => reach::chosen(self.songs_in(kind, id)?, q, &plays),
            None => reach::chosen(&self.lib.tracks, q, &plays),
        };
        let songs = Arc::new(songs.into_iter().map(|t| t.path.clone()).collect::<Vec<_>>());
        if kept {
            self.addons.reach.lists.push_front((key, songs.clone()));
            self.addons.reach.lists.truncate(LISTS);
        }
        Ok(songs)
    }

    fn library_part(&mut self, data: &Value) -> Result<Value, String> {
        let q = Query::read(data)?;
        let gen = self.lib.gen;
        let words = realhires::textmatch::Query::new(&q.words);
        let first = |tracks: &[Track]| tracks.first().map(|t| t.path.clone()).unwrap_or_default();
        let long = |tracks: &[Track]| tracks.iter().map(|t| t.duration).sum::<f64>();
        let items: Vec<Value> = match q.of.as_str() {
            "songs" => {
                let songs = self.songs_asked(&q)?;
                let items = self.details_of(q.part(&songs));
                return Ok(reach::part_json(&q, songs.len(), items, gen));
            }
            "albums" => {
                let all: Vec<usize> = match &q.within {
                    None => (0..self.lib.albums.len()).collect(),
                    Some((kind, id)) => match (self.lib.group_albums.get(kind.as_str()), self.lib.find_group(kind, id)) {
                        (Some(of), Some(i)) if GROUPINGS.iter().any(|g| g.0 == kind) => of[i].clone(),
                        _ => return Err(format!("There are no albums in {kind} {id:?}.")),
                    },
                };
                let fits = |a: &realhires::musiclib::Album| words.is_empty() || words.matches(&[&a.title, &a.artist, &a.genre]);
                let one = |a: &realhires::musiclib::Album| {
                    Obj::new()
                        .put("id", a.key.as_str())
                        .put("title", a.title.as_str())
                        .put("artist", a.artist.as_str())
                        .put("year", a.year.as_str())
                        .put("genre", a.genre.as_str())
                        .put("songs", a.tracks.len() as i64)
                        .put("duration", long(&a.tracks))
                        .put("cover", first(&a.tracks))
                        .build()
                };
                let all: Vec<_> = all.into_iter().map(|i| &self.lib.albums[i]).filter(|a| fits(a)).collect();
                return Ok(reach::part_json(&q, all.len(), q.part(&all).iter().map(|a| one(a)).collect(), gen));
            }
            "playlists" => self
                .state
                .playlists
                .iter()
                .filter(|p| words.is_empty() || words.matches(&[&p.name]))
                .map(|p| {
                    Obj::new()
                        .put("id", p.id.as_str())
                        .put("name", p.name.as_str())
                        .put("songs", p.songs.len() as i64)
                        .put("created", p.created)
                        .put("cover", p.songs.iter().find(|s| self.lib.has(s)).map_or("", |s| s.as_str()))
                        .build()
                })
                .collect(),
            "moods" => {
                let mut of: HashMap<&str, i64> = self.state.own_moods.iter().map(|m| (m.name.as_str(), 0)).collect();
                for m in self.lib.tracks.iter().filter_map(|t| self.moods.map.get(&t.path)).flat_map(|m| m.moods()).filter(|m| !m.is_empty()) {
                    *of.entry(m).or_default() += 1;
                }
                let mut of: Vec<_> = of.into_iter().filter(|(m, _)| words.is_empty() || words.matches(&[m])).collect();
                of.sort();
                of.into_iter().map(|(m, n)| Obj::new().put("id", m).put("name", tr_name(m).to_string()).put("songs", n).build()).collect()
            }
            kind => {
                let all: Vec<_> = self.lib.groups(kind).iter().filter(|g| words.is_empty() || words.matches(&[&g.name])).collect();
                let one = |g: &realhires::musiclib::Group| {
                    Obj::new()
                        .put("id", g.name.as_str())
                        .put("name", tr_name(&g.name).to_string())
                        .put("songs", g.tracks.len() as i64)
                        .put("duration", long(&g.tracks))
                        .put("cover", first(&g.tracks))
                        .build()
                };
                return Ok(reach::part_json(&q, all.len(), q.part(&all).iter().map(|g| one(g)).collect(), gen));
            }
        };
        Ok(reach::part_json(&q, items.len(), q.part(&items).to_vec(), gen))
    }

    /// The plays of a stretch of time, the newest first.
    fn history_part(&self, data: &Value) -> Value {
        let (since, until) = (number(data, "since").unwrap_or(0.0), number(data, "until"));
        let plays = self.history.as_ref().map(|h| h.plays(since, until)).unwrap_or_default();
        let (from, count) = (index(data, "from").unwrap_or(0), index(data, "count").unwrap_or(100).min(reach::MAX_ANSWER));
        let items = plays.iter().rev().skip(from).take(count).map(reach::play_json).collect();
        Obj::new().put("total", plays.len() as i64).put("from", from as i64).put("items", Value::Array(items)).build()
    }

    fn song_json(&self, path: &str) -> Value {
        self.lib.track(path).map(a::song_json).unwrap_or_else(|| a::path_json(path))
    }

    fn queue_part(&self, data: &Value) -> Value {
        let (from, count) = (index(data, "from").unwrap_or(0), index(data, "count").unwrap_or(50).min(reach::MAX_ANSWER));
        let next = self.queue.as_ref().map(|q| q.up_next(from.saturating_add(count))).unwrap_or_default();
        Obj::new()
            .put("name", crate::player::shown_queue_name(&self.queue_name))
            .put("song", self.now.as_ref().map_or(Value::Null, |n| self.song_json(&n.path)))
            .put("total", self.queue.as_ref().map_or(0, |q| q.upcoming_count()) as i64)
            .put("from", from as i64)
            .put("up_next", Value::Array(next.iter().skip(from).map(|p| self.song_json(p)).collect()))
            .build()
    }

    /// How the player is set.
    fn player_json(&self) -> Value {
        let list = |l: Vec<String>| Value::Array(l.into_iter().map(Value::Str).collect());
        let sleep = match self.sleep {
            None => Value::Null,
            Some(SleepTimer::EndOfSong) => "song".into(),
            Some(SleepTimer::At(t)) => (t.saturating_duration_since(Instant::now()).as_secs_f64() / 60.0).into(),
        };
        let eq = &self.state.eq;
        let own = self.state.matching_eq_preset();
        let presets = realhires::eq::PRESETS.iter().map(|p| p.0.to_string()).chain(self.state.eq_presets.iter().map(|p| p.name.clone())).collect();
        let cfg = &self.scanner.cfg;
        let screen = self.ctx.content_rect();
        Obj::new()
            .put("volume", self.state.volume)
            .put("muted", self.state.muted)
            .put("shuffle", self.state.shuffle.as_str())
            .put("repeat", self.state.repeat.as_str())
            .put("sleep", sleep)
            .put("equalizer", Obj::new().put("on", eq.enabled).put("preset", if own.is_empty() { eq.preset.clone() } else { own }).put("presets", list(presets)).build())
            .put("output", cfg.output_device.as_str())
            .put("bit_perfect", cfg.bit_perfect)
            .put("page", crate::layoutwin::page_entry(&self.page).unwrap_or_default())
            .put("theme", Obj::new().put("name", cfg.theme.as_str()).put("names", list(realhires::themes::names(&self.all_themes()))).put("colours", colours_json(&look::current(&self.ctx))).build())
            .put("width", screen.width() as f64)
            .put("height", screen.height() as f64)
            .put("songs", self.lib.tracks.len() as i64)
            .put("folders", list(cfg.library_folders.clone()))
            .build()
    }

    // ------------------------------------------------------------------ to play ---
    fn play_asked(&mut self, name: &str, data: &Value) -> Result<Value, String> {
        let songs = self.playable(data)?;
        let from = Some(shown(data, "name", 80)).filter(|n| !n.is_empty()).unwrap_or(name.to_string());
        let start = Some(text(data, "start")).filter(|s| songs.iter().any(|p| p == s)).map(str::to_string);
        match data.get("shuffle").and_then(Value::as_bool) {
            Some(true) if start.is_none() => self.shuffle_list(songs, &from),
            shuffle => {
                if let Some(on) = shuffle {
                    self.set_shuffle(if on { "songs" } else { "off" });
                }
                let start = start.or_else(|| (shuffle == Some(false)).then(|| songs[0].clone()));
                self.play_list(songs, start.as_deref(), &from);
            }
        }
        Ok(reach::done())
    }

    fn queue_asked(&mut self, data: &Value) -> Result<Value, String> {
        let count = self.queue.as_ref().map_or(0, |q| q.upcoming_count());
        let at = |key: &str| index(data, key).filter(|i| *i < count).ok_or_else(|| format!("{key:?} must be one of the {count} songs that follow, from 0 on."));
        match text(data, "do") {
            "jump" => self.jump_up_next(at("at")?),
            "move" => self.move_in_up_next(at("at")?, at("to")?),
            "remove" => self.remove_from_up_next(at("at")?),
            "clear" => self.clear_up_next(),
            other => return Err(format!("change_queue cannot {other:?}: do is jump, move, remove or clear.")),
        }
        Ok(reach::done())
    }

    /// The settings an add-on may change: those of the playback bar, and the theme.  The answer
    /// is how the player is set then (bit-perfect playback keeps its volume, for one).
    fn set_asked(&mut self, data: &Value) -> Result<Value, String> {
        use realhires::playqueue::{REPEAT_MODES, SHUFFLE_MODES};
        // (nothing is changed when something is wrong)
        let one_of = |key: &str, all: &[&str]| match data.get(key) {
            None => Ok(None),
            Some(v) => v.as_str().filter(|m| all.contains(m)).map(Some).ok_or_else(|| format!("{key} is one of {}.", all.join(", "))),
        };
        let (shuffle, repeat) = (one_of("shuffle", &SHUFFLE_MODES)?, one_of("repeat", &REPEAT_MODES)?);
        let names = realhires::themes::names(&self.all_themes());
        let theme = one_of("theme", &names.iter().map(String::as_str).collect::<Vec<_>>())?;
        let sleep = match data.get("sleep") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(v) if v.as_str() == Some("song") => Some(Some(SleepTimer::EndOfSong)),
            Some(v) => match v.as_f64().filter(|m| (0.0..=1440.0).contains(m)) {
                Some(m) if m > 0.0 => Some(Some(SleepTimer::At(Instant::now() + Duration::from_secs_f64(m * 60.0)))),
                Some(_) => Some(None),
                None => return Err("sleep is a number of minutes up to 1440, \"song\" or null.".into()),
            },
        };
        let mut eq = self.state.eq.clone();
        if let Some(e) = data.get("equalizer") {
            let preset = text(e, "preset");
            if let Some(p) = self.state.eq_preset(preset) {
                eq = p.eq.clone();
            } else if realhires::eq::PRESETS.iter().any(|p| p.0 == preset) {
                eq.apply_preset(preset);
                eq.graphic_enabled = true;
            } else if !preset.is_empty() {
                return Err(format!("There is no preset {preset:?}."));
            }
            eq.enabled = e.get("on").and_then(Value::as_bool).unwrap_or(self.state.eq.enabled || !preset.is_empty());
        }
        if let Some(v) = number(data, "volume") {
            self.set_volume(v);
        }
        if data.get("muted").and_then(Value::as_bool).is_some_and(|m| m != self.state.muted) {
            self.toggle_mute();
        }
        if let Some(m) = shuffle {
            self.set_shuffle(m);
        }
        if let Some(m) = repeat {
            self.set_repeat(m);
        }
        if let Some(s) = sleep {
            self.set_sleep(s);
        }
        if eq != self.state.eq {
            self.state.eq = eq;
            self.set_eq();
        }
        if let Some(t) = theme.map(str::to_string) {
            self.set_theme(&t);
        }
        Ok(self.player_json())
    }

    fn know_address(&mut self, track: Track, cover: &str) {
        let (path, key) = (track.path.clone(), track.song().album_key());
        if self.lib.by_path.contains_key(&path) {
            return; // (a song of the library is known better than the add-on knows it)
        }
        if upnp::is_network_path(&path) && upnp::art_of(&path).unwrap_or_default() != cover {
            upnp::remember_picture(&path, cover);
            self.covers.forget(&key);
        }
        self.lib.remote.insert(path, track);
    }

    /// What is played from an address now (a radio's next song).
    fn address_asked(&mut self, data: &Value) -> Result<Value, String> {
        let address = text(data, "address");
        let Some(old) = self.lib.remote.get(address).cloned() else { return Err("play_address comes first.".into()) };
        let or = |key: &str, old: &str| data.get(key).and_then(Value::as_str).unwrap_or(old).to_string();
        let track = Track {
            title: or("title", &old.title),
            artist: or("artist", &old.artist),
            album: or("album", &old.album),
            duration: number(data, "duration").filter(|d| *d > 0.0).unwrap_or(old.duration),
            ..old
        };
        let cover = or("cover", &upnp::art_of(address).unwrap_or_default());
        self.know_address(track.clone(), &cover);
        if self.now.as_ref().is_some_and(|n| n.path == address) {
            self.engine.tell_track(Some(track));
        }
        Ok(reach::done())
    }

    fn go_asked(&mut self, data: &Value) -> Result<Value, String> {
        let no = || "There is no such page.".to_string();
        let page = match (text(data, "of"), text(data, "id")) {
            ("", _) => match text(data, "page") {
                "now_playing" => Page::NowPlaying,
                "back" => {
                    self.go_back();
                    return Ok(reach::done());
                }
                "" => {
                    let Some(words) = data.get("search").and_then(Value::as_str) else { return Err(no()) };
                    self.search = words.to_string();
                    self.search_due = Some(Instant::now());
                    return Ok(reach::done());
                }
                key => crate::layoutwin::entry_page(key).filter(|p| match p {
                    Page::Playlist(id) => self.state.playlist(id).is_some(),
                    Page::Tab(name) => self.tabs.iter().any(|t| t.name == *name),
                    _ => true,
                }).ok_or_else(no)?,
            },
            ("songs", path) => Page::Album(self.lib.album_of(path).map(|a| a.key.clone()).ok_or_else(no)?),
            ("albums", key) => Page::Album(self.lib.album_index.contains_key(key).then(|| key.to_string()).ok_or_else(no)?),
            ("playlists", id) => Page::Playlist(self.state.playlist(id).map(|p| p.id.clone()).ok_or_else(no)?),
            ("moods", name) => Page::Mood("mood", name.to_string()),
            (kind, name) => {
                let kind = GROUPINGS.iter().map(|g| g.0).find(|k| *k == kind).ok_or_else(no)?;
                let i = self.lib.find_group(kind, name).ok_or_else(no)?;
                Page::Group(kind, self.lib.groups(kind)[i].name.clone())
            }
        };
        self.go(page);
        Ok(reach::done())
    }

    // ---------------------------------------------------------------- to change ---
    fn rate_asked(&mut self, data: &Value) -> Result<Value, String> {
        let songs: HashSet<String> = self.playable(data)?.into_iter().filter(|p| !self.foreign(p)).collect();
        let to = text(data, "as");
        if !matches!(to, "like" | "dislike" | "none") {
            return Err("as is like, dislike or none.".into());
        }
        let st = &mut self.state;
        st.liked.retain(|p| !songs.contains(p));
        st.disliked.retain(|p| !songs.contains(p));
        if let Some(list) = match to {
            "like" => Some(&mut st.liked),
            "dislike" => Some(&mut st.disliked),
            _ => None,
        } {
            list.extend(songs);
            list.sort();
        }
        self.likes_gen += 1;
        self.save_state();
        if let Some(q) = self.queue.as_mut() {
            q.disliked = self.state.disliked.iter().cloned().collect();
        }
        self.shuffle_adapts(None);
        self.update_next();
        Ok(reach::done())
    }

    fn playlist_asked(&mut self, addon: &str, data: &Value) -> Result<Value, String> {
        let (what, id) = (text(data, "do"), text(data, "id").to_string());
        let mut songs = reach::paths(data, "songs");
        songs.retain(|p| self.lib.by_path.contains_key(p));
        let name = realhires::playerstate::clean_name(text(data, "name"));
        if what == "create" {
            if name.is_empty() {
                return Err("A new playlist needs a name.".into());
            }
            let id = self.new_playlist(&name, &songs);
            self.addons.list.made_playlist(addon, &id);
            return Ok(Obj::new().put("ok", true).put("id", id).build());
        }
        if self.state.playlist(&id).is_none() {
            return Err(format!("There is no playlist {id:?}."));
        }
        if what != "add" && !self.addons.list.made(addon, &id) {
            return Err("An add-on may only add songs to a playlist that it did not make itself.".into());
        }
        match what {
            "add" => self.add_to_playlist(&id, &songs),
            "remove" => self.state.remove_from_playlist(&id, &songs),
            "set" => {
                let all = self.playlist_songs(&id);
                self.state.remove_from_playlist(&id, &all);
                self.state.add_to_playlist(&id, &songs);
            }
            "rename" => {
                self.state.rename_playlist(&id, &name).map_err(|e| e.0)?;
            }
            "delete" => self.confirmed(ConfirmAction::DeletePlaylist(id)),
            other => return Err(format!("playlist cannot {other:?}: do is create, add, remove, set, rename or delete.")),
        }
        self.save_state();
        Ok(reach::done())
    }

    fn put_question(&mut self, addon: &str, q: ConfirmAction) -> Result<Value, String> {
        let r = &mut self.addons.reach;
        if r.questions.iter().filter(|(a, _)| a == addon).count() >= MAX_QUESTIONS {
            return Err("Too many questions are waiting for the user.".into());
        }
        r.questions.push_back((addon.to_string(), q));
        Ok(reach::done())
    }

    /// The next question of an add-on that still runs, once no other one is shown.
    pub(crate) fn next_addon_question(&mut self) -> Option<ConfirmAction> {
        while let Some((addon, q)) = self.addons.reach.questions.pop_front() {
            if self.addons.list.status(&addon) == Status::Running {
                return Some(q);
            }
        }
        None
    }

    fn tags_asked(&mut self, addon: &str, name: &str, data: &Value) -> Result<Value, String> {
        if self.connlib.is_connected() {
            return Err(ELSEWHERE.into());
        }
        let mut items: Vec<(String, Changes)> = vec![];
        for item in data.get("changes").and_then(Value::as_array).into_iter().flatten().take(reach::MAX_SONGS) {
            let (path, tags) = (text(item, "path"), item.get("tags").and_then(Value::as_object));
            if !self.lib.by_path.contains_key(path) || upnp::is_network_path(path) {
                return Err(format!("{path:?} is not a song of the library."));
            }
            let tags: Changes = tags.into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
            if let Some((k, _)) = tags.iter().find(|(k, _)| !tagedit::WRITABLE.contains(&k.as_str())) {
                return Err(format!("{k:?} cannot be written: the tags are {}.", tagedit::WRITABLE.join(", ")));
            }
            let tags = tagedit::check_changes(&tags).map_err(|e| e.0)?;
            if !tags.is_empty() {
                items.push((path.to_string(), tags));
            }
        }
        if items.is_empty() {
            return Err("change_tags needs changes: [{path, tags}].".into());
        }
        let first = tr!("{name} wants to change the tags of {songs}:", name = name, songs = crate::player::plural(items.len(), "song"));
        let mut lines: Vec<String> = vec![];
        for (path, tags) in items.iter().take(8) {
            let to: Vec<String> = tags.iter().map(|(k, v)| format!("{}: {}", realhires::i18n::tr(tagedit::label(k)), short(v, 60))).collect();
            let song = self.lib.track(path).map(crate::delete::song_line).unwrap_or_default();
            lines.push(format!("{song}\n    {}", to.join(", ")));
        }
        if items.len() > lines.len() {
            lines.push(tr!("and {n} more", n = realhires::stats::thousands((items.len() - lines.len()) as i64)));
        }
        let q = Question {
            addon: addon.to_string(),
            title: tr!("Change tags").to_string(),
            text: format!("{first}\n\n{}", lines.join("\n")),
            yes: tr!("Change").to_string(),
            no: String::new(),
            then: Then::Tags(items),
        };
        self.put_question(addon, ConfirmAction::Addon(Box::new(q)))
    }

    fn lyrics_asked(&mut self, addon: &str, name: &str, data: &Value) -> Result<Value, String> {
        let path = text(data, "path");
        if self.connlib.is_connected() {
            return Err(ELSEWHERE.into());
        }
        let Some(track) = self.lib.by_path.get(path).map(|i| &self.lib.tracks[*i]).filter(|_| !upnp::is_network_path(path)) else {
            return Err(format!("{path:?} is not a song of the library."));
        };
        let words: String = text(data, "text").chars().take(w::MAX_TYPED).collect();
        if words.trim().is_empty() {
            return Err("save_lyrics needs a text.".into());
        }
        let first = tr!("{name} wants to save these lyrics for {song}. They replace the lyrics the song has.", name = name, song = crate::delete::song_line(track));
        let lines: Vec<String> = words.lines().filter(|l| !l.trim().is_empty()).take(6).map(|l| short(l.trim(), 80)).collect();
        let q = Question {
            addon: addon.to_string(),
            title: tr!("Save lyrics").to_string(),
            text: format!("{first}\n\n{}\n…", lines.join("\n")),
            yes: tr!("Save").to_string(),
            no: String::new(),
            then: Then::Lyrics(path.to_string(), words),
        };
        self.put_question(addon, ConfirmAction::Addon(Box::new(q)))
    }

    /// The user said yes to an add-on's question.
    pub(crate) fn addon_allowed(&mut self, q: Question) {
        match q.then {
            Then::Say(key) => {
                self.addons.list.send(&q.addon, &w::input_json(&key, true.into()), Want::Everything);
            }
            Then::Tags(items) => {
                if self.tag_job.as_ref().is_some_and(|j| !j.done()) {
                    self.addon_done(&q.addon, "change_tags", 0, items.len());
                    return;
                }
                self.addons.reach.tagging = Some(q.addon);
                let cfg = self.scanner.cfg.clone();
                self.tag_job = Some(crate::editinfo::RenameJob::with_items(&self.ctx, q.title, "tags", items, String::new(), cfg));
            }
            Then::Lyrics(path, words) => {
                let said = crate::pastelyrics::save_text(&path, None, &words, &self.scanner.cfg);
                if said.is_ok() {
                    self.scanner.lyrics_saved(&path);
                }
                let saved = said.is_ok() as usize;
                self.addon_done(&q.addon, "save_lyrics", saved, 1 - saved);
                if let Err(e) = said {
                    self.addons.notice(q.title, e);
                }
            }
        }
    }

    /// The user said no.
    pub(crate) fn addon_refused(&mut self, q: &Question) {
        match &q.then {
            Then::Say(key) => {
                self.addons.list.send(&q.addon, &w::input_json(key, false.into()), Want::Everything);
            }
            Then::Tags(_) => self.addon_done(&q.addon, "change_tags", 0, 0),
            Then::Lyrics(..) => self.addon_done(&q.addon, "save_lyrics", 0, 0),
        }
    }

    /// The tags of the songs were written.
    pub(crate) fn addon_tags_saved(&mut self, job: &crate::editinfo::RenameJob) {
        let Some(addon) = self.addons.reach.tagging.take() else { return };
        let saved = job.outcomes.iter().flatten().filter(|o| o.ok).count();
        self.addon_done(&addon, "change_tags", saved, job.paths.len() - saved.min(job.paths.len()));
    }

    fn addon_done(&self, addon: &str, call: &str, saved: usize, failed: usize) {
        self.addons.list.send(addon, &reach::done_json(call, saved, failed), Want::Everything);
    }

    // ----------------------------------------------------------------- to show ---
    /// What an add-on's answer (or its `show`) holds.  `update`: it answers a message the user
    /// did not cause, which only opens nothing.
    pub(crate) fn addon_says(&mut self, id: &str, name: &str, answer: &Value, update: bool) {
        #[cfg(test)]
        self.addons.reach.answers.push((id.to_string(), answer.clone()));
        self.addon_window_says(id, answer, update); // 2.42
        self.addon_places_say(id, answer, update);
        self.addon_stage_says(id, name, answer); // 2.44
        if let Some(text) = answer.get("clipboard").and_then(Value::as_str) {
            self.ctx.copy_text(text.to_string());
            self.addons.copied = Some(text.to_string());
        }
        for key in ["error", "notice"] {
            if let Some(text) = answer.get(key).and_then(Value::as_str).filter(|t| !t.trim().is_empty()) {
                self.addons.notice(name.to_string(), text.chars().take(a::MAX_DESCRIPTION).collect());
            }
        }
        let note = shown(answer, "note", a::MAX_TEXT);
        if !note.is_empty() {
            self.show_note(note, String::new());
        }
        if let Some(p) = answer.get("progress") {
            let jobs = &mut self.addons.reach.jobs;
            jobs.retain(|j| j.addon != id);
            let text = shown(p, "text", a::MAX_TEXT);
            if !text.is_empty() {
                let value = number(p, "value").filter(|n| (0.0..=1.0).contains(n)).map(|n| n as f32);
                jobs.push(AddonJob { addon: id.to_string(), text, value, stop: shown(p, "stop", 64) });
            }
        }
    }

    /// The add-ons' rows among what runs in the background.
    pub(crate) fn addon_jobs(&self) -> Vec<Job> {
        let runs = |j: &AddonJob| self.addons.list.status(&j.addon) == Status::Running;
        let row = |(i, j): (usize, &AddonJob)| Job { kind: JobKind::Addon(i), text: j.text.clone(), fraction: j.value.or(Some(0.0)), stop: !j.stop.is_empty() };
        self.addons.reach.jobs.iter().enumerate().filter(|(_, j)| runs(j)).map(row).collect()
    }

    /// × on such a row: the add-on is told.
    pub(crate) fn stop_addon_job(&mut self, i: usize) {
        if let Some(j) = self.addons.reach.jobs.get(i).filter(|j| !j.stop.is_empty()) {
            self.addons.list.send(&j.addon, &w::input_json(&j.stop, true.into()), Want::Everything);
        }
    }

    // --------------------------------------------------------------- to follow ---
    /// Tells the add-ons what has changed of what they follow.
    pub(crate) fn addon_changes(&mut self) {
        let followed = self.addons.list.followed();
        let topics: Vec<&'static str> = reach::TOPICS.into_iter().filter(|t| followed.contains(t)).collect();
        if topics.is_empty() {
            return;
        }
        if topics.contains(&"seek") {
            self.addon_follows_the_song();
        }
        if self.addons.reach.looked.is_some_and(|t| t.elapsed() < LOOK) {
            return;
        }
        self.addons.reach.looked = Some(Instant::now());
        for topic in topics.into_iter().filter(|t| *t != "seek") {
            let now = self.topic_number(topic);
            if self.addons.reach.seen.insert(topic, now).is_some_and(|was| was != now) {
                self.addons.list.tell(topic, &reach::changed_json(&[topic]));
            }
        }
    }

    /// The user moved the song to another second.
    fn addon_follows_the_song(&mut self) {
        let playing = self.is_playing();
        let now = self.now.as_ref().filter(|n| n.active).and_then(|n| Some((n.path.clone(), self.engine.position()?, Instant::now(), playing)));
        if let (Some(was), Some(is)) = (&self.addons.reach.was, &now) {
            let passed = if was.3 { was.2.elapsed().as_secs_f64() } else { 0.0 };
            // (a pause between the two looks: it is anywhere between)
            let near = is.1 > was.1 - JUMP && is.1 < was.1 + passed + JUMP;
            if was.0 == is.0 && !(near && (was.3 != is.3 || (is.1 - was.1 - passed).abs() < JUMP)) {
                let Value::Object(mut m) = reach::changed_json(&["seek"]) else { return };
                m.push(("position".into(), is.1.into()));
                self.addons.list.tell("seek", &Value::Object(m));
            }
        }
        self.addons.reach.was = now;
    }

    /// A number that is another one once the topic has changed.
    fn topic_number(&self, topic: &str) -> u64 {
        let st = &self.state;
        match topic {
            "library" => self.lib.gen,
            "likes" => self.likes_gen,
            "history" => self.history_gen,
            "queue" => {
                let q = self.queue.as_ref();
                let now = self.now.as_ref().map(|n| &n.path);
                hash((self.queue_gen, now, q.map(|q| (q.pos, q.order.len(), q.upcoming_count())), q.map(|q| q.up_next(50))))
            }
            "playlists" => hash(st.playlists.iter().map(|p| (&p.id, &p.name, &p.songs)).collect::<Vec<_>>()),
            "player" => {
                let sleep = self.sleep.as_ref().map(|s| *s == SleepTimer::EndOfSong);
                let cfg = &self.scanner.cfg;
                hash((st.volume.to_bits(), st.muted, &st.shuffle, &st.repeat, sleep, format!("{:?}", st.eq), &cfg.output_device, cfg.bit_perfect))
            }
            "theme" => hash((&self.scanner.cfg.theme, realhires::json::dumps(&colours_json(&look::current(&self.ctx)), realhires::json::Style::COMPACT))),
            "page" => hash(format!("{:?}", self.page)),
            _ => 0,
        }
    }
}

/// A text for one line of a question.
fn short(text: &str, limit: usize) -> String {
    if text.chars().count() > limit {
        text.chars().take(limit - 1).chain(['…']).collect()
    } else {
        text.to_string()
    }
}
