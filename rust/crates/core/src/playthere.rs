//! 2.53: Play On a paired computer, as the user asked on 2026-12-25 ("I want to play songs on my
//! pc via apk"): the songs of this copy (the phone) play on another one (the PC) that lets paired
//! computers control it.
//!
//! * The queue stays where the user is: the phone sends the PC the song to play and the ones that
//!   follow it ([`Order::Load`]), then what follows whenever that changes ([`Order::Next`]), so
//!   the songs follow each other on the PC as its own do, and it plays on while the phone sleeps.
//!   Pause, Resume, Seek, Volume and Stop are orders too.  All are `POST /play-on` of the paired
//!   remote's server ([`crate::remote::Server`]), and need its `remote_control`.
//! * The PC plays each song from its own library when it has it: the song of a code (a song of the
//!   PC's library in use on the phone, `connlib`), or the same song by its name and size or its
//!   tags and length ([`crate::transfer::compare`]); else it is fetched from the phone, which
//!   serves the songs it sent and no other (`netshare::Server::media_only`).  [`resolve`] works
//!   that out in the server's thread, before the app hears of it.
//! * `GET /play-on` answers with a [`Report`] of what the PC does with them.  Every order carries
//!   the `session` of the Play On it belongs to and a growing number (`seq`); the report names
//!   both, so an answer from before the last order is not taken for its result, and a phone whose
//!   songs gave way to something else hears that the session is over.

use std::collections::HashMap;

use crate::json::{self, Obj, Value};
use crate::musiclib::Track;
use crate::remote::is_code;
use crate::transfer::{self, Have};
use crate::upnp;

/// At most this many songs in one order (the song that plays and what follows it).
pub const MAX_ITEMS: usize = 60;
/// How many songs that follow are sent.
pub const FOLLOWING: usize = 50;

/// The sentences of this module that the app shows (each has its Japanese).
pub const TOO_OLD: &str = "The app on that computer is an older version, which cannot play songs sent to it. Update it there: this needs version 2.53 or later.";
pub const SENTENCES: [&str; 1] = [TOO_OLD];

/// A song sent to the other computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// its number in this session
    pub id: u64,
    /// its code when it is a song of the library of the computer it is sent to ("": it is not)
    pub code: String,
    /// its file's name ("": not known), never its path
    pub file: String,
    /// where it can be fetched from
    pub url: String,
    /// where its cover can be fetched from ("": it has none)
    pub art: String,
    /// its tags and format (`path` is not sent)
    pub track: Track,
}

impl Item {
    fn to_json(&self) -> Value {
        Obj::new()
            .put("id", self.id as i64)
            .put("code", self.code.as_str())
            .put("file", self.file.as_str())
            .put("url", self.url.as_str())
            .put("art", self.art.as_str())
            .put("song", Track { path: ".".into(), ..self.track.clone() }.to_json())
            .build()
    }

    fn from_json(v: &Value) -> Option<Item> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let id = v.get("id").and_then(Value::as_i64).filter(|i| *i > 0)? as u64;
        let code = Some(s("code")).filter(|c| is_code(c)).unwrap_or_default();
        let local = |u: String| if upnp::is_local_url(&u) { u } else { String::new() };
        let track = v.get("song").and_then(Track::from_json).unwrap_or_default();
        Some(Item { id, code, file: s("file"), url: local(s("url")), art: local(s("art")), track: Track { path: String::new(), ..track } })
    }
}

/// What the other computer is asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// play the first of `items` from `at` seconds (paused there when `paused`), then the others
    Load { items: Vec<Item>, at: f64, paused: bool },
    /// after song `after`, these follow (ignored when another one plays by now)
    Next { after: u64, items: Vec<Item> },
    Pause,
    Resume,
    Seek(f64),
    /// 0..1
    Volume(f64),
    Stop,
}

/// An order with the session it belongs to and its number in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub session: String,
    pub seq: u64,
    pub order: Order,
}

fn items_of(v: &Value) -> Option<Vec<Item>> {
    let list = v.get("items")?.as_array()?;
    (list.len() <= MAX_ITEMS).then(|| list.iter().filter_map(Item::from_json).collect())
}

impl Request {
    pub fn to_json(&self) -> String {
        let items = |list: &[Item]| Value::Array(list.iter().map(Item::to_json).collect());
        let o = Obj::new().put("session", self.session.as_str()).put("seq", self.seq as i64);
        let o = match &self.order {
            Order::Load { items: list, at, paused } => o.put("do", "load").put("items", items(list)).put("at", *at).put("paused", *paused),
            Order::Next { after, items: list } => o.put("do", "next").put("after", *after as i64).put("items", items(list)),
            Order::Pause => o.put("do", "pause"),
            Order::Resume => o.put("do", "resume"),
            Order::Seek(at) => o.put("do", "seek").put("at", *at),
            Order::Volume(v) => o.put("do", "volume").put("value", *v),
            Order::Stop => o.put("do", "stop"),
        };
        json::dumps(&o.build(), json::Style::COMPACT)
    }

    /// 2.55: the addresses of the songs lead to `port` of this computer: the link the request
    /// came in by carries what is asked there to the device they are on (`link`). Those of other
    /// computers on the network stay.
    pub(crate) fn fetch_from(&mut self, port: u16) {
        let (Order::Load { items, .. } | Order::Next { items, .. }) = &mut self.order else { return };
        for i in items {
            for url in [&mut i.url, &mut i.art] {
                if let Some((_, _, path)) = upnp::split_url(url).filter(|(host, _, _)| host == "127.0.0.1") {
                    *url = format!("http://127.0.0.1:{port}{path}");
                }
            }
        }
    }

    /// An order as the server received it; None for anything it does not know.
    pub fn from_json(text: &str) -> Option<Request> {
        let v = json::parse(text).ok()?;
        let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite());
        let session: String = v.get("session")?.as_str()?.chars().filter(|c| c.is_ascii_alphanumeric()).take(64).collect();
        if session.is_empty() {
            return None;
        }
        let order = match v.get("do")?.as_str()? {
            "load" => {
                let items = items_of(&v)?;
                if items.is_empty() {
                    return None;
                }
                Order::Load { items, at: num("at").unwrap_or(0.0).max(0.0), paused: v.get("paused").and_then(Value::as_bool).unwrap_or(false) }
            }
            "next" => Order::Next { after: v.get("after").and_then(Value::as_i64).filter(|i| *i > 0)? as u64, items: items_of(&v)? },
            "pause" => Order::Pause,
            "resume" => Order::Resume,
            "seek" => Order::Seek(num("at")?.max(0.0)),
            "volume" => Order::Volume(num("value")?.clamp(0.0, 1.0)),
            "stop" => Order::Stop,
            _ => return None,
        };
        Some(Request { session, seq: v.get("seq").and_then(Value::as_i64).unwrap_or(0).max(0) as u64, order })
    }

    fn items(&self) -> &[Item] {
        match &self.order {
            Order::Load { items, .. } | Order::Next { items, .. } => items,
            _ => &[],
        }
    }
}

/// A request on the computer that plays: each song as it plays it there.
#[derive(Clone, Debug, PartialEq)]
pub struct Received {
    /// the paired device it came from: its name
    pub from: String,
    pub request: Request,
    /// for each song of the order that can be played: its number, its path (or address) and,
    /// for a song this computer does not have, its tags and its cover's address
    pub songs: Vec<(u64, String, Option<(Track, String)>)>,
}

/// Which song of `library` (this computer's own) each item is, by its number: the song of its
/// code, or the same song (`transfer::compare`).
pub fn own_songs(items: &[Item], library: &[Track], path_of: &dyn Fn(&str) -> Option<String>) -> HashMap<u64, String> {
    let mut found: HashMap<u64, String> = HashMap::new();
    let mut ask: Vec<Have> = vec![];
    for i in items {
        match Some(&i.code).filter(|c| !c.is_empty()).and_then(|c| path_of(c)) {
            Some(path) => {
                found.insert(i.id, path);
            }
            None => ask.push(Have {
                // (the item's number, in the hexadecimal digits of a code)
                code: format!("{:x}", i.id),
                title: i.track.title.clone(),
                artist: transfer::artist_of(&i.track).to_string(),
                album: i.track.album.clone(),
                disc: i.track.disc,
                track: i.track.track,
                duration: i.track.duration,
                size: i.track.size,
                file: i.file.clone(),
                ..Default::default()
            }),
        }
    }
    if ask.is_empty() {
        return found;
    }
    // (`compare` names one item for a song, so a song that comes twice is looked up by its twin)
    let same = |a: &Have, b: &Have| Have { code: String::new(), ..a.clone() } == Have { code: String::new(), ..b.clone() };
    let mut twins: Vec<(Have, Vec<u64>)> = vec![];
    for h in ask {
        let id = u64::from_str_radix(&h.code, 16).unwrap_or(0);
        match twins.iter_mut().find(|(t, _)| same(t, &h)) {
            Some((_, ids)) => ids.push(id),
            None => twins.push((h, vec![id])),
        }
    }
    let asked: Vec<Have> = twins.iter().map(|(h, _)| h.clone()).collect();
    let there = transfer::compare(library, &asked);
    // (in the library's order, so the same copy is chosen every time; a lossless one first)
    for lossy in [false, true] {
        for t in library.iter().filter(|t| t.is_lossy == lossy) {
            if let Some((_, ids)) = there.get(&t.path).and_then(|code| twins.iter().find(|(h, _)| h.code == *code)) {
                for id in ids {
                    found.entry(*id).or_insert_with(|| t.path.clone());
                }
            }
        }
    }
    found
}

/// A request as this computer plays it (see the module): its own songs where it has them, else
/// where they are fetched from.
pub fn resolve(from: &str, request: Request, library: &[Track], path_of: &dyn Fn(&str) -> Option<String>) -> Received {
    let own = own_songs(request.items(), library, path_of);
    let songs = request
        .items()
        .iter()
        .filter_map(|i| match own.get(&i.id) {
            Some(path) => Some((i.id, path.clone(), None)),
            None if i.url.is_empty() => None,
            None => Some((i.id, i.url.clone(), Some((Track { path: i.url.clone(), ..i.track.clone() }, i.art.clone())))),
        })
        .collect();
    Received { from: from.to_string(), request, songs }
}

/// Why the other computer did not do what it was asked, or did not say what it does.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// it said why
    Refused(String),
    /// it cannot be reached now (true: it answered that nothing listens there, so the app was
    /// closed on it); the network may be back in a moment
    Away(String, bool),
}

impl Trouble {
    pub fn sentence(&self) -> &str {
        match self {
            Trouble::Refused(s) | Trouble::Away(s, _) => s,
        }
    }
}

/// What the computer does with the songs sent to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    /// it plays the song `Report::id`
    Playing,
    Paused,
    /// the last of the songs sent has ended (or could not be played)
    Ended,
    /// nothing was sent, or something else plays there now
    #[default]
    Nothing,
}

const DOING: [(Doing, &str); 4] = [(Doing::Playing, "playing"), (Doing::Paused, "paused"), (Doing::Ended, "ended"), (Doing::Nothing, "nothing")];

/// `GET /play-on`: how the songs sent are doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// the session whose songs play ("": none)
    pub session: String,
    /// the last order carried out
    pub seq: u64,
    pub doing: Doing,
    /// the song's number
    pub id: u64,
    /// seconds into it
    pub position: f64,
    /// why a song could not be played ("": all could)
    pub trouble: String,
    /// 0..1
    pub volume: f64,
    /// the volume is set on the amplifier or DAC there (bit-perfect playback)
    pub volume_fixed: bool,
}

impl Report {
    pub fn to_json(&self) -> String {
        let doing = DOING.iter().find(|(d, _)| *d == self.doing).map(|(_, n)| *n).unwrap_or("nothing");
        let v = Obj::new()
            .put("session", self.session.as_str())
            .put("seq", self.seq as i64)
            .put("doing", doing)
            .put("id", self.id as i64)
            .put("position", self.position)
            .put("trouble", self.trouble.as_str())
            .put("volume", self.volume)
            .put("volume_fixed", self.volume_fixed)
            .build();
        json::dumps(&v, json::Style::COMPACT)
    }

    pub fn from_json(text: &str) -> Option<Report> {
        let v = json::parse(text).ok()?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let n = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0).max(0) as u64;
        let f = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(0.0);
        let word = v.get("doing")?.as_str()?;
        Some(Report {
            session: s("session"),
            seq: n("seq"),
            doing: DOING.iter().find(|(_, w)| *w == word).map(|(d, _)| *d).unwrap_or_default(),
            id: n("id"),
            position: f("position").max(0.0),
            trouble: s("trouble"),
            volume: f("volume").clamp(0.0, 1.0),
            volume_fixed: v.get("volume_fixed").and_then(Value::as_bool).unwrap_or(false),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str, title: &str, size: i64, length: f64) -> Track {
        Track { path: path.into(), title: title.into(), artist: "Desk Band".into(), album: "Desk Album".into(), size, duration: length, ..Default::default() }
    }

    fn item(id: u64, title: &str) -> Item {
        Item {
            id,
            file: format!("{title}.flac"),
            url: format!("http://192.168.1.9:4000/media/{id:x}.flac"),
            art: format!("http://192.168.1.9:4000/cover/{id:x}.png"),
            track: Track { path: String::new(), ..track("", title, 100, 3.0) },
            ..Default::default()
        }
    }

    #[test]
    fn orders_and_reports_go_through_json() {
        let orders = [
            Order::Load { items: vec![Item { code: "ab12".into(), ..item(1, "One") }, item(2, "Two")], at: 12.5, paused: true },
            Order::Next { after: 2, items: vec![] },
            Order::Next { after: 2, items: vec![item(3, "Three")] },
            Order::Pause,
            Order::Resume,
            Order::Seek(4.25),
            Order::Volume(0.5),
            Order::Stop,
        ];
        for (i, order) in orders.into_iter().enumerate() {
            let r = Request { session: "abc123".into(), seq: i as u64 + 1, order };
            assert_eq!(Request::from_json(&r.to_json()), Some(r.clone()), "{r:?}");
        }
        // what the server refuses: no songs, no session, an order it does not know
        for bad in [r#"{"session":"a","seq":1,"do":"load","items":[]}"#, r#"{"seq":1,"do":"pause"}"#, r#"{"session":"a","do":"format"}"#, "nonsense"] {
            assert_eq!(Request::from_json(bad), None, "{bad}");
        }
        let r = Report { session: "abc".into(), seq: 7, doing: Doing::Paused, id: 2, position: 1.5, trouble: "x".into(), volume: 0.25, volume_fixed: true };
        assert_eq!(Report::from_json(&r.to_json()), Some(r));
        assert_eq!(Report::from_json("{}"), None);
    }

    #[test]
    fn never_a_path_and_only_addresses_of_the_local_network() {
        let mut i = item(1, "One");
        i.track.path = "/storage/emulated/0/Music/secret/One.flac".into();
        let text = Request { session: "s".into(), seq: 1, order: Order::Load { items: vec![i.clone()], at: 0.0, paused: false } }.to_json();
        assert!(!text.contains("storage") && !text.contains("secret"), "{text}");
        i.url = "http://example.com/media/1.flac".into();
        i.art = "https://example.com/1.png".into();
        let text = Request { session: "s".into(), seq: 1, order: Order::Load { items: vec![i], at: 0.0, paused: false } }.to_json();
        let Some(Request { order: Order::Load { items, .. }, .. }) = Request::from_json(&text) else { panic!("{text}") };
        assert_eq!((items[0].url.as_str(), items[0].art.as_str()), ("", ""));
        // such a song cannot be played, unless this computer has it
        let r = Request { session: "s".into(), seq: 1, order: Order::Load { items: items.clone(), at: 0.0, paused: false } };
        assert!(resolve("Phone", r.clone(), &[], &|_| None).songs.is_empty());
        assert_eq!(resolve("Phone", r, &[track("/m/One.flac", "One", 7, 3.4)], &|_| None).songs, [(1, "/m/One.flac".to_string(), None)]);
    }

    #[test]
    fn songs_play_from_this_computer_when_it_has_them() {
        let library = [
            track("/m/lossy/One.mp3", "One", 50, 3.1),
            track("/m/One.flac", "One", 90, 3.2),
            track("/m/Two (live).flac", "Two", 90, 200.0),
            track("/m/Three.flac", "Three", 90, 3.0),
        ]
        .map(|t| Track { is_lossy: t.path.ends_with("mp3"), ..t });
        let three = crate::netshare::song_hash("/m/Three.flac");
        let path_of = |c: &str| (c == three).then(|| "/m/Three.flac".to_string());
        let items = vec![item(1, "One"), item(2, "Two"), Item { code: three.clone(), ..item(3, "Renamed there") }, item(4, "Mine Only"), item(5, "One")];
        let r = resolve("Phone", Request { session: "s".into(), seq: 1, order: Order::Load { items, at: 0.0, paused: false } }, &library, &path_of);
        let paths: Vec<(u64, &str, bool)> = r.songs.iter().map(|(id, p, t)| (*id, p.as_str(), t.is_some())).collect();
        assert_eq!(
            paths,
            [
                (1, "/m/One.flac", false), // the lossless copy
                (2, "http://192.168.1.9:4000/media/2.flac", true), // the same name, but another recording (its length)
                (3, "/m/Three.flac", false), // by its code, whatever its tags were
                (4, "http://192.168.1.9:4000/media/4.flac", true),
                (5, "/m/One.flac", false), // a song that comes twice
            ]
        );
        let (track, art) = r.songs[3].2.clone().unwrap();
        assert_eq!((track.path.as_str(), track.title.as_str(), art.as_str()), ("http://192.168.1.9:4000/media/4.flac", "Mine Only", "http://192.168.1.9:4000/cover/4.png"));
        assert_eq!(r.from, "Phone");
    }
}
