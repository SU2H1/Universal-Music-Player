//! 2.42: an add-on's window.  An add-on's answer may hold `"window"`: a title and a list of
//! controls (`Control`), which the player draws (`gui/src/addonpanel.rs`); what the user does in
//! it goes back to the add-on as an `input` message (`input_json()`), whose answer may hold the
//! window as it is then, and so on.  `"window": false` closes it.  `docs/components.md`
//! ("A window of its own") describes it for authors.
//!
//! 2.56: an add-on's page (`"page"`) and its panel beside the pages (`"side"`) are made of the
//! same controls (`Place`), of which there are more: switches, text to type, lists and cards,
//! pictures of `addonstage`'s shapes, colours, folders and controls side by side.

use crate::addons::{MAX_DESCRIPTION, MAX_TEXT};
use crate::addonstage::{Shape, MAX_EVERY, MAX_SHAPES};
use crate::json::{Obj, Value};

pub const MAX_CONTROLS: usize = 200;
/// 2.56: the most rows of a list, the most letters a field holds and the most keys followed.
pub const MAX_ROWS: usize = 10_000;
pub const MAX_TYPED: usize = 100_000;
pub const MAX_KEYS: usize = 64;
pub const MAX_BUTTONS: usize = 8;
pub const MAX_CHOICES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Normal,
    Heading,
    Weak,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub key: String,
    pub title: String,
    /// it can be pressed
    pub on: bool,
}

/// 2.56: a row of a list, or one of its cards.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub key: String,
    pub title: String,
    pub line: String,
    /// what stands at its right end
    pub end: String,
    /// the song whose cover it shows, or a picture file
    pub song: String,
    pub image: String,
    pub selected: bool,
}

/// One part of an add-on's window, from the top down.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Text { text: String, style: Style },
    /// a song with its cover; `choose`: the text of the button that opens the player's list of songs ("": none)
    Song { key: String, song: Option<String>, empty: String, choose: String },
    /// a song's waveform with a marker the user moves (`value`: its second); `length` seconds from
    /// the marker on are tinted, falling (`out`) or rising
    Waveform { key: String, song: String, label: String, value: f64, length: f64, out: bool },
    /// (`step`, 2.56: what it moves by; 0: as the player finds fit)
    Number { key: String, label: String, value: f64, min: f64, max: f64, step: f64, unit: String },
    /// one of several texts, chosen from a list
    Choice { key: String, label: String, value: String, choices: Vec<String> },
    /// a file on the computer ("": none); `choose`: the button that opens the system's dialog
    /// for files that end with one of `types`, `none`: the text shown and offered for no file
    File { key: String, label: String, value: String, choose: String, none: String, types: Vec<String> },
    Buttons(Vec<Button>),
    // 2.56
    Toggle { key: String, label: String, value: bool },
    /// text to type, `lines` lines high; `secret`: its letters are not shown
    Field { key: String, label: String, value: String, hint: String, lines: usize, secret: bool, focus: bool },
    /// how far something is, 0 to 1 (None: not known)
    Progress { label: String, value: Option<f32> },
    /// `#rrggbb`
    Colour { key: String, label: String, value: String },
    /// a folder, or a file to be written (`save`: the name offered for it), chosen as `File` is
    Folder { key: String, label: String, value: String, choose: String, save: Option<String>, types: Vec<String> },
    /// rows, or cards `card` points wide; `height`: it scrolls by itself (0: as high as it is
    /// long); `menu`: a row's right-click menu
    List { key: String, rows: Vec<Row>, card: f32, height: f32, menu: Vec<Button> },
    /// a picture as wide as there is room, made of the shapes a stage is made of
    Picture { key: String, height: f32, shapes: Vec<Shape> },
    Line,
    Space(f32),
    /// controls side by side, each with its share of the width
    Row { controls: Vec<Control>, shares: Vec<f32> },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub title: String,
    pub controls: Vec<Control>,
    /// 2.56: the width it would like (a window; 0: the usual one), the seconds after which it
    /// wants to be told (0: never) and the keys it wants to be told
    pub width: f32,
    pub every: f32,
    pub keys: Vec<String>,
}

/// 2.56: where an add-on's controls are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place {
    #[default]
    Window,
    /// a page of its own, between the sidebar and the playback bar
    Page,
    /// a panel at the right of the pages
    Side,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::Window, Place::Page, Place::Side];

    /// Its name in the messages and answers.
    pub fn name(self) -> &'static str {
        match self {
            Place::Window => "window",
            Place::Page => "page",
            Place::Side => "side",
        }
    }
}

/// What an answer says about the add-on's window.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Show(Window),
    Close,
    /// 2.56: `true`: it should open (the add-on is then asked for it)
    Open,
}

fn text(v: &Value, key: &str, limit: usize) -> String {
    let t: String = v.get(key).and_then(Value::as_str).unwrap_or("").chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect();
    t.trim().chars().take(limit).collect()
}

fn number(v: &Value, key: &str, fallback: f64) -> f64 {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(fallback)
}

/// The keys an add-on names (`keys`), as egui names them ("Space", "ArrowLeft", "A").  Esc stays
/// the player's: it closes what the add-on has open.
pub(crate) fn keys(v: &Value) -> Vec<String> {
    let of = |k: &Value| k.as_str().filter(|k| !k.is_empty() && k.len() <= 20 && !["Escape", "Esc"].contains(k)).map(str::to_string);
    v.get("keys").and_then(Value::as_array).map(|k| k.iter().filter_map(of).take(MAX_KEYS).collect()).unwrap_or_default()
}

/// A text as it is, up to `limit` letters.
fn whole(v: &Value, key: &str, limit: usize) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").chars().take(limit).collect()
}

/// The buttons under `name`.
fn buttons(v: &Value, name: &str) -> Option<Vec<Button>> {
    let of = |b: &Value| {
        let (key, title) = (text(b, "key", 64), text(b, "title", 80));
        let on = b.get("on").and_then(Value::as_bool).unwrap_or(true);
        (!key.is_empty() && !title.is_empty()).then_some(Button { key, title, on })
    };
    Some(v.get(name).and_then(Value::as_array)?.iter().filter_map(of).take(MAX_BUTTONS).collect())
}

/// The file endings under `types`, without their dots.
fn endings(v: &Value) -> Vec<String> {
    let of = |v: &Value| v.as_str().map(|s| s.trim_start_matches('.').to_lowercase()).filter(|s| !s.is_empty() && s.chars().all(char::is_alphanumeric));
    v.get("types").and_then(Value::as_array).map(|t| t.iter().filter_map(of).take(MAX_CHOICES).collect()).unwrap_or_default()
}

impl Row {
    fn from_json(v: &Value) -> Option<Row> {
        let song = v.get("song").and_then(|s| s.as_str().or_else(|| s.get("path").and_then(Value::as_str))).unwrap_or("");
        let row = Row {
            key: whole(v, "key", MAX_DESCRIPTION),
            title: text(v, "title", MAX_TEXT),
            line: text(v, "line", MAX_TEXT),
            end: text(v, "end", 40),
            song: song.to_string(),
            image: whole(v, "image", MAX_DESCRIPTION),
            selected: v.get("selected").and_then(Value::as_bool).unwrap_or(false),
        };
        (!row.key.is_empty()).then_some(row)
    }
}

impl Control {
    /// One control as the add-on gives it (None: a kind this player does not know, or not whole).
    pub(crate) fn from_json(v: &Value) -> Option<Control> {
        Control::read(v, true)
    }

    /// `rows`: controls side by side may be here (not inside others).
    fn read(v: &Value, rows: bool) -> Option<Control> {
        // (the path as it is: it may hold any character)
        let song = || {
            let s = v.get("song")?;
            s.as_str().or_else(|| s.get("path").and_then(Value::as_str)).filter(|p| !p.is_empty()).map(str::to_string)
        };
        let key = text(v, "key", 64);
        let label = text(v, "label", 80);
        let yes = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
        match v.get("kind").and_then(Value::as_str)? {
            "text" => {
                let style = match v.get("style").and_then(Value::as_str) {
                    Some("heading") => Style::Heading,
                    Some("weak") => Style::Weak,
                    Some("error") => Style::Error,
                    _ => Style::Normal,
                };
                Some(Control::Text { text: text(v, "text", MAX_DESCRIPTION), style })
            }
            "song" if !key.is_empty() => {
                Some(Control::Song { key, song: song(), empty: text(v, "empty", MAX_TEXT), choose: text(v, "choose", 80) })
            }
            "waveform" if !key.is_empty() => Some(Control::Waveform {
                key,
                song: song()?,
                label,
                value: number(v, "value", 0.0).max(0.0),
                length: number(v, "length", 0.0).max(0.0),
                out: v.get("fade").and_then(Value::as_str) != Some("in"),
            }),
            "number" if !key.is_empty() => {
                let min = number(v, "min", 0.0);
                let max = number(v, "max", 100.0).max(min);
                Some(Control::Number { key, label, value: number(v, "value", min).clamp(min, max), min, max, step: number(v, "step", 0.0).max(0.0), unit: text(v, "unit", 20) })
            }
            "choice" if !key.is_empty() => {
                let of = |v: &Value| v.as_str().map(|s| s.chars().take(MAX_TEXT).collect::<String>()).filter(|s| !s.is_empty());
                let choices: Vec<String> = v.get("choices").and_then(Value::as_array)?.iter().filter_map(of).take(MAX_CHOICES).collect();
                let value = v.get("value").and_then(of).unwrap_or_default();
                Some(Control::Choice { key, label, value, choices })
            }
            "file" if !key.is_empty() => Some(Control::File {
                key,
                label,
                value: v.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
                choose: text(v, "choose", 80),
                none: text(v, "none", 80),
                types: endings(v),
            }),
            "buttons" => Some(Control::Buttons(buttons(v, "buttons")?)),
            "toggle" if !key.is_empty() => Some(Control::Toggle { key, label, value: yes("value") }),
            "field" if !key.is_empty() => Some(Control::Field {
                key,
                label,
                value: whole(v, "value", MAX_TYPED),
                hint: text(v, "hint", 80),
                lines: number(v, "lines", 1.0).clamp(1.0, 40.0) as usize,
                secret: yes("secret"),
                focus: yes("focus"),
            }),
            "progress" => {
                let value = v.get("value").and_then(Value::as_f64).filter(|n| (0.0..=1.0).contains(n)).map(|n| n as f32);
                Some(Control::Progress { label, value })
            }
            "colour" if !key.is_empty() => {
                let value = v.get("value").and_then(Value::as_str).filter(|c| crate::addons::is_colour(c)).unwrap_or("#808080").to_lowercase();
                Some(Control::Colour { key, label, value })
            }
            kind @ ("folder" | "save") if !key.is_empty() => Some(Control::Folder {
                key,
                label,
                value: v.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
                choose: text(v, "choose", 80),
                save: (kind == "save").then(|| text(v, "name", MAX_TEXT)),
                types: endings(v),
            }),
            kind @ ("list" | "cards") if !key.is_empty() => Some(Control::List {
                key,
                rows: v.get("rows").and_then(Value::as_array)?.iter().filter_map(Row::from_json).take(MAX_ROWS).collect(),
                card: if kind == "cards" { number(v, "width", 160.0).clamp(60.0, 400.0) as f32 } else { 0.0 },
                height: number(v, "height", 0.0).clamp(0.0, 4_000.0) as f32,
                menu: buttons(v, "menu").unwrap_or_default(),
            }),
            "picture" if !key.is_empty() => Some(Control::Picture {
                key,
                height: number(v, "height", 100.0).clamp(1.0, 100_000.0) as f32,
                shapes: v.get("shapes").and_then(Value::as_array)?.iter().filter_map(Shape::from_json).take(MAX_SHAPES).collect(),
            }),
            "line" => Some(Control::Line),
            "space" => Some(Control::Space(number(v, "height", 8.0).clamp(0.0, 400.0) as f32)),
            "row" if rows => {
                let controls: Vec<Control> = v.get("controls").and_then(Value::as_array)?.iter().filter_map(|c| Control::read(c, false)).take(MAX_BUTTONS).collect();
                let share = |k: usize| v.get("shares").and_then(Value::as_array).and_then(|s| s.get(k)).and_then(Value::as_f64).filter(|n| *n > 0.0 && n.is_finite());
                let shares = (0..controls.len()).map(|k| share(k).unwrap_or(1.0) as f32).collect();
                (!controls.is_empty()).then_some(Control::Row { controls, shares })
            }
            _ => None,
        }
    }
}

/// The window an answer holds (None: it says nothing about it).  Controls of a kind this player
/// does not know are left out, so an add-on may use newer ones.
pub fn wish(answer: &Value) -> Option<Wish> {
    wish_for(answer, Place::Window)
}

/// 2.56: ... or its page or panel.
pub fn wish_for(answer: &Value, place: Place) -> Option<Wish> {
    let v = answer.get(place.name())?;
    if v.as_object().is_none() {
        return Some(if v.as_bool() == Some(true) { Wish::Open } else { Wish::Close });
    }
    let controls = v.get("controls").and_then(Value::as_array).map(|c| c.iter().filter_map(Control::from_json).take(MAX_CONTROLS).collect());
    Some(Wish::Show(Window {
        title: text(v, "title", 80),
        controls: controls.unwrap_or_default(),
        width: number(v, "width", 0.0).clamp(0.0, 4_000.0) as f32,
        every: number(v, "every", 0.0).clamp(0.0, MAX_EVERY as f64) as f32,
        keys: keys(v),
    }))
}

/// The message for what the user did in the window: the control's key and its new value (the
/// second of a waveform, a number, a choice's text, a file's path, a song as `addons::song_json()`, true for a button).
pub fn input_json(key: &str, value: Value) -> Value {
    Obj::new().put("type", "input").put("key", key).put("value", value).build()
}

/// The message that the window should open (Open… in Settings → Add-ons) or that the user closed it.
pub fn window_json(event: &str) -> Value {
    Obj::new().put("type", "window").put("event", event).build()
}

/// 2.56: ... that a page or a panel opens, has another size, wants to be told (`every`) or was
/// closed: `width` and `height` are the room it has.
pub fn place_json(place: Place, event: &str, width: f32, height: f32) -> Value {
    Obj::new().put("type", place.name()).put("event", event).put("width", width as f64).put("height", height as f64).build()
}

/// 2.56: says where the user did it, when that was not in the add-on's window (whose messages
/// are as they were).
pub fn input_in(place: Place, message: Value) -> Value {
    match message {
        Value::Object(mut m) if place != Place::Window => {
            m.push(("in".into(), place.name().into()));
            Value::Object(m)
        }
        m => m,
    }
}

/// 2.56: what the user did with a row: `click`, `open` (a double click) or a key of its menu.
pub fn row_json(row: &str, what: &str) -> Value {
    Obj::new().put("row", row).put("do", what).build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn choices_and_files_are_read() {
        let of = |t: &str| Control::from_json(&json::parse(t).unwrap());
        assert_eq!(
            of(r#"{"kind": "choice", "key": "mic", "label": "Microphone", "value": "USB", "choices": ["USB", 3, ""]}"#),
            Some(Control::Choice { key: "mic".into(), label: "Microphone".into(), value: "USB".into(), choices: vec!["USB".into()] })
        );
        assert_eq!(
            of(r#"{"kind": "file", "key": "b", "value": "/v/a b.MP4", "choose": "Video…", "none": "Cover", "types": [".MP4", "a/b", "png"]}"#),
            Some(Control::File {
                key: "b".into(),
                label: String::new(),
                value: "/v/a b.MP4".into(),
                choose: "Video…".into(),
                none: "Cover".into(),
                types: vec!["mp4".into(), "png".into()]
            })
        );
        assert_eq!(of(r#"{"kind": "choice", "label": "?", "choices": []}"#), None);
    }

    #[test]
    fn a_page_holds_lists_fields_and_pictures_256() {
        let v = json::parse(
            r##"{"page": {"title": "Radio", "every": 5, "keys": ["Space", "Escape", "Esc", 3], "controls": [
                {"kind": "field", "key": "find", "value": " jazz", "hint": "Search", "focus": true},
                {"kind": "row", "shares": [2], "controls": [{"kind": "toggle", "key": "on", "label": "On", "value": true}, {"kind": "line"}, {"kind": "row", "controls": []}]},
                {"kind": "list", "key": "stations", "rows": [{"key": "1", "title": "One", "song": {"path": "/m/a.flac"}, "selected": true}, {"title": "no key"}], "menu": [{"key": "drop", "title": "Remove"}]},
                {"kind": "cards", "key": "c", "rows": [], "width": 9},
                {"kind": "colour", "key": "tint", "value": "red"},
                {"kind": "save", "key": "out", "name": "list.txt", "types": ["txt"]},
                {"kind": "progress", "value": 7},
                {"kind": "picture", "key": "scope", "height": 90, "shapes": [{"kind": "circle", "r": 4, "fill": "#ff0000"}, {"kind": "?"}]}
            ]}}"##,
        )
        .unwrap();
        assert_eq!((wish(&v), wish_for(&v, Place::Side)), (None, None));
        let Some(Wish::Show(w)) = wish_for(&v, Place::Page) else { panic!() };
        assert_eq!((w.every, w.keys, w.controls.len()), (5.0, vec!["Space".to_string()], 8));
        assert!(matches!(&w.controls[0], Control::Field { value, lines: 1, secret: false, focus: true, .. } if value == " jazz"));
        assert!(matches!(&w.controls[1], Control::Row { controls, shares } if controls.len() == 2 && *shares == [2.0, 1.0]));
        let Control::List { rows, menu, card, .. } = &w.controls[2] else { panic!() };
        assert_eq!((rows.len(), rows[0].song.as_str(), rows[0].selected, menu.len(), *card), (1, "/m/a.flac", true, 1, 0.0));
        assert!(matches!(&w.controls[3], Control::List { card: 60.0, .. }));
        assert!(matches!(&w.controls[4], Control::Colour { value, .. } if value == "#808080"));
        assert!(matches!(&w.controls[5], Control::Folder { save: Some(n), .. } if n == "list.txt"));
        assert!(matches!(&w.controls[6], Control::Progress { value: None, .. }));
        assert!(matches!(&w.controls[7], Control::Picture { shapes, .. } if shapes.len() == 1));
        assert_eq!(wish_for(&json::parse(r#"{"side": true}"#).unwrap(), Place::Side), Some(Wish::Open));
        let m = input_in(Place::Page, input_json("stations", row_json("1", "drop")));
        assert_eq!((m.get("in").and_then(Value::as_str), m.get("value").and_then(|v| v.get("do")).and_then(Value::as_str)), (Some("page"), Some("drop")));
        assert!(input_in(Place::Window, input_json("k", Value::Null)).get("in").is_none(), "as it was");
    }

    #[test]
    fn a_window_is_read_and_what_is_wrong_left_out() {
        assert_eq!(wish(&json::parse(r#"{"notice": "Hello"}"#).unwrap()), None);
        assert_eq!(wish(&json::parse(r#"{"window": false}"#).unwrap()), Some(Wish::Close));
        let v = json::parse(
            r#"{"window": {"title": " Decks ", "controls": [
                {"kind": "text", "text": "Now", "style": "heading"},
                {"kind": "hologram", "key": "x"},
                {"kind": "song", "key": "next", "song": null, "empty": "None yet", "choose": "Choose…"},
                {"kind": "waveform", "key": "out", "song": {"path": "/m/a b.flac"}, "value": 61.5, "length": 8},
                {"kind": "waveform", "key": "in", "song": null},
                {"kind": "waveform", "key": "in", "song": "/m/b.flac", "value": -3, "fade": "in"},
                {"kind": "number", "key": "fade", "label": "Blend", "value": 99, "min": 0, "max": 30, "unit": "s"},
                {"kind": "buttons", "buttons": [{"key": "go", "title": "Go"}, {"key": "", "title": "?"}, {"key": "no", "title": "No", "on": false}]}
            ]}}"#,
        )
        .unwrap();
        let Some(Wish::Show(w)) = wish(&v) else { panic!() };
        assert_eq!(w.title, "Decks");
        let b = |key: &str, title: &str, on| Button { key: key.into(), title: title.into(), on };
        assert_eq!(
            w.controls,
            [
                Control::Text { text: "Now".into(), style: Style::Heading },
                Control::Song { key: "next".into(), song: None, empty: "None yet".into(), choose: "Choose…".into() },
                Control::Waveform { key: "out".into(), song: "/m/a b.flac".into(), label: String::new(), value: 61.5, length: 8.0, out: true },
                Control::Waveform { key: "in".into(), song: "/m/b.flac".into(), label: String::new(), value: 0.0, length: 0.0, out: false },
                Control::Number { key: "fade".into(), label: "Blend".into(), value: 30.0, min: 0.0, max: 30.0, step: 0.0, unit: "s".into() },
                Control::Buttons(vec![b("go", "Go", true), b("no", "No", false)]),
            ]
        );
        assert_eq!(input_json("go", Value::Bool(true)).get("key"), Some(&Value::Str("go".into())));
    }
}
