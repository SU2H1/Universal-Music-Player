//! 2.60: an add-on's remote: a screen of the add-on's on a paired phone or another computer, with
//! which the user works the add-on on this one (Karaoke: the next songs, the key).  An add-on whose
//! description says `"remote": true` draws it with the shapes of a stage (`addonstage.rs`) for the
//! size of the device that asks, and is told what the user does there with its buttons, sliders and
//! fields.  `docs/components.md` ("A remote") describes it for authors.
//!
//! * The device sends `POST /addon/<id>` (`remote.rs`) with an [`Ask`]: its size, what the user did
//!   since it asked last, and the mark of the picture it has.  The server's thread asks the add-on
//!   itself ([`Remotes`]), so the window need not draw for it, and answers with a [`Reply`].
//! * The songs a picture wants (`addonstage::Find`) are put in within the same request
//!   (`remote::Songs::find()`).  A device knows songs by their code (`netshare::song_hash()`), never
//!   by a path, and gets nothing else of this computer's files ([`carried()`]).
//! * What the add-on answers besides (`stage`, `play`, `notice`) is for the player, as after an
//!   input of its stage ([`parts()`]).

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::Duration;

use sha1::{Digest, Sha1};

use crate::addons::{song_json, Bridge};
use crate::addonstage::{self as stage, Colour, Find, Shape, MAX_SHAPES};
use crate::json::{self, Obj, Value};
use crate::netshare::{short_name, song_hash};
use crate::remote::{token_hash, Paired, Songs};

/// A device lists at most so many add-ons of one player.
const MAX_OFFERED: usize = 50;
/// The most things the user did that one request tells.
pub const MAX_INPUTS: usize = 100;
/// How long an add-on may take for its answer (a device waits a little longer: `remote`).
const PATIENCE: Duration = Duration::from_secs(4);
/// The seconds until a device asks again by itself: what `every` may be, and without it.
const EVERY: (f32, f32) = (0.2, stage::MAX_EVERY);
const EVERY_ELSE: f32 = 1.0;
/// How often one request asks an add-on that wants other songs each time.
const ROUNDS: usize = 3;

pub const NOT_THERE: &str = "That add-on is not running on the other player now. On it, turn it on in Settings → Add-ons.";
pub const SILENT: &str = "The add-on on the other player did not answer. Try again in a moment.";

/// Why a device gets no picture: the status and the sentence it is answered with.
pub type Refusal = (u16, &'static str);

/// An add-on with a remote that runs here, as a paired device is told of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offered {
    pub id: String,
    pub name: String,
    /// the name of the icon it wears (`Manifest::icon`)
    pub icon: String,
    /// its stage is over the window now
    pub open: bool,
}

impl Offered {
    pub fn to_json(&self) -> Value {
        Obj::new().put("id", self.id.as_str()).put("name", self.name.as_str()).put_if("icon", !self.icon.is_empty(), || self.icon.as_str().into()).put_if("open", self.open, || true.into()).build()
    }

    pub fn from_json(v: &Value) -> Option<Offered> {
        let s = |k: &str| stage::text(v, k);
        let o = Offered { id: s("id"), name: s("name"), icon: s("icon"), open: v.get("open").and_then(Value::as_bool).unwrap_or(false) };
        (crate::addons::valid_id(&o.id) && !o.name.is_empty()).then_some(o)
    }

    /// A list of them (nothing else than add-ons is kept of it).
    pub fn list(v: Option<&Value>) -> Vec<Offered> {
        v.and_then(Value::as_array).into_iter().flatten().take(MAX_OFFERED).filter_map(Offered::from_json).collect()
    }
}

/// What a device asks of an add-on's remote.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    /// the size of its picture in points
    pub width: f32,
    pub height: f32,
    /// how far each part that scrolls was moved, by its key
    pub scroll: Vec<(String, f32)>,
    /// what the user did since it asked last, as the messages of a stage (`addonstage::moved_json()`)
    pub input: Vec<Value>,
    /// "en" or "ja"
    pub language: String,
    /// the mark of the picture it shows ("": it has none)
    pub have: String,
}

impl Ask {
    pub fn to_json(&self) -> String {
        let v = Obj::new()
            .put("width", self.width as f64)
            .put("height", self.height as f64)
            .put("scroll", scroll_json(&self.scroll))
            .put("input", Value::Array(self.input.clone()))
            .put("language", self.language.as_str())
            .put("have", self.have.as_str())
            .build();
        json::dumps(&v, json::Style::COMPACT)
    }

    pub fn from_json(text: &str) -> Option<Ask> {
        let v = json::parse(text).ok()?;
        v.as_object()?;
        let size = |k: &str| stage::number(&v, k).clamp(0.0, 20_000.0);
        let scroll = v.get("scroll").and_then(Value::as_object).map(|o| o.iter().take(100).filter_map(|(k, at)| Some((k.clone(), at.as_f64().filter(|a| a.is_finite())? as f32))).collect());
        Some(Ask {
            width: size("width"),
            height: size("height"),
            scroll: scroll.unwrap_or_default(),
            input: v.get("input").and_then(Value::as_array).map(|a| a.iter().take(MAX_INPUTS).filter_map(input).collect()).unwrap_or_default(),
            language: stage::text(&v, "language"),
            have: stage::text(&v, "have"),
        })
    }
}

fn scroll_json(scroll: &[(String, f32)]) -> Value {
    scroll.iter().fold(Obj::new(), |o, (key, at)| o.put(key, *at as f64)).build()
}

/// One thing the user did: the key of what it was done with, its value and whether it goes on.
fn input(v: &Value) -> Option<Value> {
    let key = Some(stage::text(v, "key")).filter(|k| !k.is_empty())?;
    let value = match v.get("value")? {
        Value::Str(_) => stage::text(v, "value").into(),
        Value::Array(_) | Value::Object(_) => return None,
        plain => plain.clone(),
    };
    let moving = v.get("moving").and_then(Value::as_bool).unwrap_or(false);
    Some(Obj::new().put("key", key).put("value", value).put_if("moving", moving, || true.into()).build())
}

/// What a device draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    /// the colour behind the shapes (None: the device's own)
    pub background: Option<Colour>,
    pub shapes: Vec<Shape>,
}

/// The answer to a device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub mark: String,
    /// None: the one the device has is still right
    pub picture: Option<Picture>,
    /// the seconds until it asks again by itself
    pub every: f32,
    /// a short text to show for a moment ("": none)
    pub notice: String,
}

impl Reply {
    pub fn from_json(text: &str) -> Option<Reply> {
        let v = json::parse(text).ok()?;
        v.as_object()?;
        let shapes = v.get("shapes").and_then(Value::as_array);
        let picture = shapes.map(|s| Picture { background: stage::colour(&v, "background"), shapes: s.iter().take(MAX_SHAPES).filter_map(Shape::from_json).collect() });
        Some(Reply { mark: stage::text(&v, "mark"), picture, every: every(&v), notice: stage::text(&v, "notice") })
    }
}

fn every(v: &Value) -> f32 {
    let n = stage::number(v, "every");
    if n > 0.0 { n.clamp(EVERY.0, EVERY.1) } else { EVERY_ELSE }
}

// --------------------------------------------------------------------- on the computer ---

/// Hands a message to an add-on, whose answer comes through the sender (false: it has stopped).
pub type Line = Box<dyn Fn(String, Sender<Value>) -> bool + Send>;

struct End {
    id: String,
    name: String,
    icon: String,
    line: Line,
}

/// The add-ons with a remote that run, within reach of the server's threads.
#[derive(Default)]
pub struct Remotes {
    ends: Mutex<Vec<End>>,
    /// the add-on whose stage is over the window ("": none)
    open: Mutex<String>,
    /// the songs each device's last picture wanted, by the add-on and the device
    finds: Mutex<HashMap<(String, String), Find>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Remotes {
    pub fn add(&self, id: &str, name: &str, icon: &str, line: Line) {
        let mut ends = lock(&self.ends);
        ends.retain(|e| e.id != id);
        ends.push(End { id: id.to_string(), name: name.to_string(), icon: icon.to_string(), line });
        ends.sort_by_key(|e| e.name.to_lowercase());
    }

    pub fn remove(&self, id: &str) {
        lock(&self.ends).retain(|e| e.id != id);
        lock(&self.finds).retain(|k, _| k.0 != id);
    }

    /// The add-on whose stage is over the window now ("": none).
    pub fn set_open(&self, id: &str) {
        let mut open = lock(&self.open);
        if *open != id {
            *open = id.to_string();
        }
    }

    /// The remotes a paired device can open.
    pub fn offered(&self) -> Vec<Offered> {
        let open = lock(&self.open).clone();
        lock(&self.ends).iter().map(|e| Offered { id: e.id.clone(), name: e.name.clone(), icon: e.icon.clone(), open: e.id == open }).collect()
    }

    fn ask(&self, id: &str, message: &Value) -> Result<Value, Refusal> {
        let text = json::dumps(message, json::Style { ensure_ascii: false, ..json::Style::COMPACT });
        let (tx, rx) = channel();
        {
            let ends = lock(&self.ends);
            let end = ends.iter().find(|e| e.id == id).ok_or((404, NOT_THERE))?;
            if !(end.line)(text, tx) {
                return Err((404, NOT_THERE));
            }
        }
        rx.recv_timeout(PATIENCE).map_err(|_| (503, SILENT))
    }
}

/// An add-on's answer to a `remote` message: what is for the device, and the rest, which is for the
/// player (None: there is none).
pub fn parts(answer: Value) -> (Value, Option<Value>) {
    let Value::Object(fields) = answer else { return (Value::Null, None) };
    let (its, rest): (Vec<_>, Vec<_>) = fields.into_iter().partition(|(k, _)| k == "remote");
    let its = its.into_iter().next().map_or(Value::Null, |(_, v)| v);
    (its, (!rest.is_empty()).then_some(Value::Object(rest)))
}

/// The answer to the device `device`, which asks for the remote of the add-on `id`.
pub fn answer(bridge: &Bridge, songs: &Songs, id: &str, device: &Paired, mut ask: Ask) -> Result<String, Refusal> {
    let remotes = &bridge.remotes;
    // (the add-on needs to tell devices apart, not to know the device's own id)
    let device_id = token_hash(&device.id)[..16].to_string();
    let who = (id.to_string(), device_id.clone());
    let device = Obj::new().put("id", device_id).put("name", short_name(&device.name)).build();
    let mut find = lock(&remotes.finds).get(&who).cloned();
    let (mut said, mut notice) = (Value::Null, String::new());
    for _ in 0..ROUNDS {
        let found = find.as_ref().map(|f| {
            let (total, songs) = songs.find(&f.query, f.from, f.count);
            stage::found_json(f, total, songs.into_iter().map(song_json).collect())
        });
        let open = lock(&remotes.open).as_str() == id;
        said = remotes.ask(id, &message(bridge, &device, &ask, open, found))?;
        let told = stage::text(&said, "notice");
        if !told.is_empty() {
            notice = told;
        }
        ask.input.clear(); // (it is told of them once)
        let wants = stage::find(&said);
        let there = wants.is_none() || wants == find;
        find = wants;
        if there {
            break;
        }
    }
    {
        let mut finds = lock(&remotes.finds);
        match find {
            Some(f) => finds.insert(who, f),
            None => finds.remove(&who),
        };
    }
    let every = every(&said) as f64;
    let mut picture = Obj::new();
    let shapes = match said {
        Value::Object(mut fields) => {
            if let Some(c) = fields.iter().find(|(k, v)| k == "background" && v.as_str().is_some()) {
                picture.push("background", c.1.clone());
            }
            fields.iter_mut().find(|(k, _)| k == "shapes").map(|(_, v)| std::mem::replace(v, Value::Null))
        }
        _ => None,
    };
    let shapes = match shapes {
        Some(Value::Array(list)) => carried(list, true),
        _ => vec![],
    };
    let picture = picture.put("shapes", Value::Array(shapes)).build();
    let mark: String = Sha1::digest(json::dumps(&picture, json::Style::COMPACT).as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect();
    let same = mark == ask.have;
    let head = Obj::new().put("mark", mark).put("every", every).put_if("notice", !notice.is_empty(), || notice.into()).put_if("same", same, || true.into()).build();
    let reply = match (head, picture) {
        (Value::Object(mut head), Value::Object(picture)) if !same => {
            head.extend(picture);
            Value::Object(head)
        }
        (head, _) => head,
    };
    Ok(json::dumps(&reply, json::Style { ensure_ascii: false, ..json::Style::COMPACT }))
}

/// What the add-on is told: which device asks, for which size, what the user did there, and what the
/// player plays.
fn message(bridge: &Bridge, device: &Value, ask: &Ask, open: bool, found: Option<Value>) -> Value {
    let (state, song, position) = bridge.playing();
    let duration = song.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
    Obj::new()
        .put("type", "remote")
        .put("device", device.clone())
        .put("width", ask.width as f64)
        .put("height", ask.height as f64)
        .put("language", ask.language.as_str())
        .put("open", open)
        .put("song", song)
        .put("state", state)
        .put("position", if duration > 0.0 { position.min(duration) } else { position })
        .put("duration", duration)
        .put_if("input", !ask.input.is_empty(), || Value::Array(ask.input.clone()))
        .put_if("scroll", !ask.scroll.is_empty(), || scroll_json(&ask.scroll))
        .put_if("songs", found.is_some(), || found.unwrap_or(Value::Null))
        .build()
}

/// The shapes as a device gets them: a cover by its song's code, and without what only this computer
/// can do or show (its files, the system's file dialog, the player's own video, every movement of
/// the pointer).
fn carried(shapes: Vec<Value>, parts: bool) -> Vec<Value> {
    let mut out = Vec::with_capacity(shapes.len().min(MAX_SHAPES));
    for shape in shapes.into_iter().take(MAX_SHAPES) {
        let kind = shape.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
        let Value::Object(mut fields) = shape else { continue };
        match kind.as_str() {
            "image" | "video" | "area" => continue,
            "button" if fields.iter().any(|(k, _)| k == "files") => continue,
            "cover" => {
                for (_, v) in fields.iter_mut().filter(|(k, _)| k == "song") {
                    *v = v.as_str().filter(|p| !p.is_empty()).map(song_hash).unwrap_or_default().into();
                }
            }
            "scroll" if parts => {
                for (_, v) in fields.iter_mut().filter(|(k, _)| k == "shapes") {
                    if let Value::Array(list) = v {
                        *v = Value::Array(carried(std::mem::take(list), false));
                    }
                }
            }
            _ => {}
        }
        out.push(Value::Object(fields));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::musiclib::Track;
    use std::sync::{Arc, Mutex};

    fn songs() -> Songs {
        let track = |path: &str, title: &str, artist: &str| Track { path: path.into(), title: title.into(), artist: artist.into(), duration: 200.0, ..Default::default() };
        Songs::new(&[track("/m/b.flac", "Beta", "Ada"), track("/m/a.flac", "alpha", "Bob"), track("/m/c.flac", "Gamma", "Ada")])
    }

    fn device() -> Paired {
        Paired { name: "Phone (Universal Music Player)".into(), id: "device-1".into(), token_hash: "0".repeat(64), ..Default::default() }
    }

    /// An add-on that notes what it is told and answers with `says`, which may look at the message.
    fn bridge(says: impl Fn(&Value) -> String + Send + 'static) -> (Bridge, Arc<Mutex<Vec<Value>>>) {
        let (b, told) = (Bridge::default(), Arc::new(Mutex::new(vec![])));
        let heard = told.clone();
        b.remotes.add(
            "test.one",
            "One",
            "microphone",
            Box::new(move |text, tx| {
                let m = json::parse(&text).unwrap();
                let answer = parts(json::parse(&says(&m)).unwrap()).0;
                heard.lock().unwrap().push(m);
                tx.send(answer).is_ok()
            }),
        );
        (b, told)
    }

    fn reply(b: &Bridge, ask: Ask) -> (Reply, String) {
        let text = answer(b, &songs(), "test.one", &device(), ask).unwrap();
        (Reply::from_json(&text).unwrap(), text)
    }

    #[test]
    fn what_a_device_asks_goes_there_and_back() {
        let ask = Ask {
            width: 412.0,
            height: 700.5,
            scroll: vec![("list".into(), 120.0)],
            input: vec![stage::moved_json("seek", 0.4, true), json::parse(r#"{"key": "words", "value": "sea"}"#).unwrap()],
            language: "ja".into(),
            have: "ab12".into(),
        };
        let back = Ask::from_json(&ask.to_json()).unwrap();
        assert_eq!((back.width, back.height, &back.scroll, back.language.as_str(), back.have.as_str()), (412.0, 700.5, &ask.scroll, "ja", "ab12"));
        let told: Vec<String> = back.input.iter().map(|v| json::dumps(v, json::Style::COMPACT)).collect();
        assert_eq!(told, [r#"{"key":"seek","value":0.4,"moving":true}"#, r#"{"key":"words","value":"sea"}"#]);
        // what is no input, or not a plain value, is left out
        let odd = r#"{"input": [{"value": 1}, {"key": "a"}, {"key": "b", "value": {"c": 1}}, {"key": "d", "value": true}, 5]}"#;
        assert_eq!(Ask::from_json(odd).unwrap().input.len(), 1);
        assert!(Ask::from_json("[]").is_none() && Ask::from_json("x").is_none());
        let o = Offered { id: "ump.karaoke".into(), name: "Karaoke".into(), icon: "microphone".into(), open: true };
        assert_eq!(Offered::from_json(&o.to_json()), Some(o));
    }

    #[test]
    fn a_device_gets_the_shapes_and_nothing_of_the_computers_files() {
        let says = r##"{"notice": "for the player", "remote": {"background": "#101828", "every": 0.5, "notice": "Reserved", "shapes": [
            {"kind": "text", "x": 5, "y": 6, "size": 20, "text": "Hello"},
            {"kind": "image", "x": 0, "y": 0, "w": 9, "h": 9, "file": "/home/me/secret.png"},
            {"kind": "video", "x": 0, "y": 0, "w": 300, "h": 300},
            {"kind": "area", "key": "a", "x": 0, "y": 0, "w": 9, "h": 9},
            {"kind": "button", "key": "file", "x": 0, "y": 0, "w": 9, "h": 9, "files": ["png"]},
            {"kind": "button", "key": "go", "x": 0, "y": 0, "w": 9, "h": 9},
            {"kind": "scroll", "key": "list", "x": 0, "y": 40, "w": 90, "h": 90, "long": 500, "shapes": [
                {"kind": "cover", "x": 0, "y": 0, "w": 9, "h": 9, "song": "/m/a.flac"},
                {"kind": "image", "x": 0, "y": 0, "w": 9, "h": 9, "file": "/home/me/secret.png"}]}]}}"##;
        let (b, _) = bridge(move |_| says.to_string());
        let (r, text) = reply(&b, Ask::default());
        assert!(!text.contains("/m/") && !text.contains("secret"), "{text}");
        let p = r.picture.unwrap();
        assert_eq!((p.background, r.every, r.notice.as_str()), (Some([16, 24, 40, 255]), 0.5, "Reserved"));
        let [Shape::Text { .. }, Shape::Button { key, files: None, .. }, Shape::Scroll { shapes, .. }] = &p.shapes[..] else { panic!("{:?}", p.shapes) };
        assert_eq!(key, "go");
        assert!(matches!(&shapes[..], [Shape::Cover { song, .. }] if *song == song_hash("/m/a.flac")), "{shapes:?}");
        // a picture the device has already is not sent again
        let (again, text) = reply(&b, Ask { have: r.mark.clone(), ..Default::default() });
        assert_eq!((again.picture, again.mark, again.notice.as_str()), (None, r.mark, "Reserved"));
        assert!(text.len() < 120, "{text}");
    }

    #[test]
    fn the_songs_a_picture_wants_come_with_the_same_request() {
        // it shows the songs for the words typed last
        let words = Mutex::new(String::new());
        let (b, told) = bridge(move |m| {
            for i in m.get("input").and_then(Value::as_array).into_iter().flatten() {
                *words.lock().unwrap() = i.get("value").and_then(Value::as_str).unwrap_or("").to_string();
            }
            let titles: Vec<&str> = m.get("songs").and_then(|s| s.get("list")).and_then(Value::as_array).into_iter().flatten().filter_map(|s| s.get("title")?.as_str()).collect();
            format!(r#"{{"remote": {{"find": {{"query": "{}", "count": 2}}, "shapes": [{{"kind": "text", "size": 10, "text": "{}"}}]}}}}"#, words.lock().unwrap(), titles.join(", "))
        });
        let shown = |r: Reply| match &r.picture.unwrap().shapes[..] {
            [Shape::Text { text, .. }] => text.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(shown(reply(&b, Ask::default()).0), "alpha, Beta");
        assert_eq!(told.lock().unwrap().len(), 2, "asked again with the songs it wanted");
        assert_eq!(shown(reply(&b, Ask::default()).0), "alpha, Beta");
        assert_eq!(told.lock().unwrap().len(), 3, "and once while it wants the same");
        let typed = Ask { input: vec![json::parse(r#"{"key": "words", "value": "ada"}"#).unwrap()], ..Default::default() };
        assert_eq!(shown(reply(&b, typed).0), "Beta, Gamma");
        let told = told.lock().unwrap();
        assert_eq!(told.iter().filter(|m| m.get("input").is_some()).count(), 1, "what the user did is told once");
        let last = told.last().unwrap();
        assert_eq!(last.get("songs").and_then(|s| s.get("total")).and_then(Value::as_f64), Some(2.0));
        // another device begins with its own
        drop(told);
        let other = Paired { id: "device-2".into(), ..device() };
        assert!(answer(&b, &songs(), "test.one", &other, Ask::default()).is_ok());
    }

    #[test]
    fn an_add_on_is_told_who_asks_and_what_plays() {
        let (b, told) = bridge(|_| "{}".to_string());
        b.set_now(json::parse(r#"{"state": "playing", "song": {"path": "/m/a.flac", "title": "alpha", "duration": 200}, "position": 12.5}"#).unwrap());
        b.remotes.set_open("test.one");
        let (r, _) = reply(&b, Ask { width: 400.0, height: 800.0, language: "ja".into(), scroll: vec![("list".into(), 7.0)], ..Default::default() });
        assert_eq!((r.picture, r.every), (Some(Picture::default()), 1.0));
        let m = &told.lock().unwrap()[0];
        let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let n = |k: &str| m.get(k).and_then(Value::as_f64).unwrap();
        assert_eq!((s("type"), s("language"), s("state")), ("remote".into(), "ja".into(), "playing".into()));
        assert_eq!((n("width"), n("height"), n("duration")), (400.0, 800.0, 200.0));
        // (the song has gone on since the window told of it)
        assert!((12.5..13.5).contains(&n("position")), "{}", n("position"));
        assert!(m.get("open").and_then(Value::as_bool) == Some(true) && m.get("input").is_none() && m.get("songs").is_none());
        let who = m.get("device").unwrap();
        assert_eq!(who.get("name").and_then(Value::as_str), Some("Phone"));
        assert!(who.get("id").and_then(Value::as_str).is_some_and(|i| i.len() == 16 && !i.contains("device")));
        assert_eq!(b.remotes.offered(), [Offered { id: "test.one".into(), name: "One".into(), icon: "microphone".into(), open: true }]);
        // one that has gone
        b.remotes.remove("test.one");
        assert_eq!(answer(&b, &songs(), "test.one", &device(), Ask::default()), Err((404, NOT_THERE)));
        assert!(b.remotes.offered().is_empty());
        // one that closes while it is asked
        b.remotes.add("test.one", "One", "", Box::new(|_, _| true));
        assert_eq!(answer(&b, &songs(), "test.one", &device(), Ask::default()), Err((503, SILENT)));
    }

    #[test]
    fn an_answer_holds_a_part_for_the_player() {
        let of = |t: &str| parts(json::parse(t).unwrap());
        let text = |v: Option<Value>| v.map(|v| json::dumps(&v, json::Style::COMPACT));
        let (its, rest) = of(r#"{"stage": true, "remote": {"shapes": []}, "play": "/m/a.flac"}"#);
        assert!(its.get("shapes").is_some());
        assert_eq!(text(rest).unwrap(), r#"{"stage":true,"play":"/m/a.flac"}"#);
        assert_eq!(text(of(r#"{"remote": {"shapes": []}}"#).1), None);
        assert_eq!(of("5"), (Value::Null, None));
    }
}
