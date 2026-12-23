//! 2.42: an add-on's window.  An add-on's answer may hold `"window"`: a title and a list of
//! controls (`Control`), which the player draws (`gui/src/addonpanel.rs`); what the user does in
//! it goes back to the add-on as an `input` message (`input_json()`), whose answer may hold the
//! window as it is then, and so on.  `"window": false` closes it.  `docs/components.md`
//! ("A window of its own") describes it for authors.

use crate::addons::{MAX_DESCRIPTION, MAX_TEXT};
use crate::json::{Obj, Value};

pub const MAX_CONTROLS: usize = 40;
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

/// One part of an add-on's window, from the top down.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Text { text: String, style: Style },
    /// a song with its cover; `choose`: the text of the button that opens the player's list of songs ("": none)
    Song { key: String, song: Option<String>, empty: String, choose: String },
    /// a song's waveform with a marker the user moves (`value`: its second); `length` seconds from
    /// the marker on are tinted, falling (`out`) or rising
    Waveform { key: String, song: String, label: String, value: f64, length: f64, out: bool },
    Number { key: String, label: String, value: f64, min: f64, max: f64, unit: String },
    /// one of several texts, chosen from a list
    Choice { key: String, label: String, value: String, choices: Vec<String> },
    /// a file on the computer ("": none); `choose`: the button that opens the system's dialog
    /// for files that end with one of `types`, `none`: the text shown and offered for no file
    File { key: String, label: String, value: String, choose: String, none: String, types: Vec<String> },
    Buttons(Vec<Button>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub title: String,
    pub controls: Vec<Control>,
}

/// What an answer says about the add-on's window.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Show(Window),
    Close,
}

fn text(v: &Value, key: &str, limit: usize) -> String {
    let t: String = v.get(key).and_then(Value::as_str).unwrap_or("").chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect();
    t.trim().chars().take(limit).collect()
}

fn number(v: &Value, key: &str, fallback: f64) -> f64 {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(fallback)
}

impl Control {
    /// One control as the add-on gives it (None: a kind this player does not know, or not whole).
    pub(crate) fn from_json(v: &Value) -> Option<Control> {
        // (the path as it is: it may hold any character)
        let song = || {
            let s = v.get("song")?;
            s.as_str().or_else(|| s.get("path").and_then(Value::as_str)).filter(|p| !p.is_empty()).map(str::to_string)
        };
        let key = text(v, "key", 64);
        let label = text(v, "label", 80);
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
                Some(Control::Number { key, label, value: number(v, "value", min).clamp(min, max), min, max, unit: text(v, "unit", 20) })
            }
            "choice" if !key.is_empty() => {
                let of = |v: &Value| v.as_str().map(|s| s.chars().take(MAX_TEXT).collect::<String>()).filter(|s| !s.is_empty());
                let choices: Vec<String> = v.get("choices").and_then(Value::as_array)?.iter().filter_map(of).take(MAX_CHOICES).collect();
                let value = v.get("value").and_then(of).unwrap_or_default();
                Some(Control::Choice { key, label, value, choices })
            }
            "file" if !key.is_empty() => {
                let of = |v: &Value| v.as_str().map(|s| s.trim_start_matches('.').to_lowercase()).filter(|s| !s.is_empty() && s.chars().all(char::is_alphanumeric));
                Some(Control::File {
                    key,
                    label,
                    value: v.get("value").and_then(Value::as_str).unwrap_or("").to_string(),
                    choose: text(v, "choose", 80),
                    none: text(v, "none", 80),
                    types: v.get("types").and_then(Value::as_array).map(|t| t.iter().filter_map(of).take(MAX_CHOICES).collect()).unwrap_or_default(),
                })
            }
            "buttons" => {
                let of = |b: &Value| {
                    let (key, title) = (text(b, "key", 64), text(b, "title", 80));
                    let on = b.get("on").and_then(Value::as_bool).unwrap_or(true);
                    (!key.is_empty() && !title.is_empty()).then_some(Button { key, title, on })
                };
                Some(Control::Buttons(v.get("buttons").and_then(Value::as_array)?.iter().filter_map(of).take(MAX_BUTTONS).collect()))
            }
            _ => None,
        }
    }
}

/// The window an answer holds (None: it says nothing about it).  Controls of a kind this player
/// does not know are left out, so an add-on may use newer ones.
pub fn wish(answer: &Value) -> Option<Wish> {
    let v = answer.get("window")?;
    if v.as_object().is_none() {
        return Some(Wish::Close);
    }
    let controls = v.get("controls").and_then(Value::as_array).map(|c| c.iter().filter_map(Control::from_json).take(MAX_CONTROLS).collect());
    Some(Wish::Show(Window { title: text(v, "title", 80), controls: controls.unwrap_or_default() }))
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
                Control::Number { key: "fade".into(), label: "Blend".into(), value: 30.0, min: 0.0, max: 30.0, unit: "s".into() },
                Control::Buttons(vec![b("go", "Go", true), b("no", "No", false)]),
            ]
        );
        assert_eq!(input_json("go", Value::Bool(true)).get("key"), Some(&Value::Str("go".into())));
    }
}
