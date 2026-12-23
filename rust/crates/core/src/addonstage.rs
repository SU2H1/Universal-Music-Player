//! An add-on's stage: a picture over the whole window that the add-on composes while a song
//! plays (the Karaoke add-on's screen).  An add-on whose description says `"stage": true` is
//! asked for each picture (`frame_json()`: the size, the song and its second) and answers with
//! `"stage"`: a background, shapes (`Shape`) and controls for the bar below (`addonwindow`'s
//! kinds).  The player draws them (`gui/src/addonstage.rs`).  `"stage": true` in the answer to
//! a command opens it, `false` closes it; `docs/components.md` ("A stage") describes it for
//! authors.

use crate::addons::MAX_TEXT;
use crate::addonwindow::{Control, MAX_CONTROLS};
use crate::json::{Obj, Value};

pub const MAX_SHAPES: usize = 2_000;
pub const MAX_POINTS: usize = 4_000;
pub const MAX_RUNS: usize = 200;

/// Red, green, blue and opacity.
pub type Colour = [u8; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// A piece of a line of lyrics: its text, the small reading above it and how much of it is
/// filled with the line's other colour (0 to 1, from the left).
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub ruby: String,
    pub fill: f32,
}

/// One shape, in points from the stage's top left corner; later ones lie over earlier ones.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect { x: f32, y: f32, w: f32, h: f32, round: f32, fill: Option<Colour>, line: Option<Colour>, thick: f32 },
    Circle { x: f32, y: f32, r: f32, fill: Option<Colour>, line: Option<Colour>, thick: f32 },
    /// a line through points
    Path { points: Vec<(f32, f32)>, line: Colour, thick: f32 },
    /// a line of text whose middle is at the height `y`, made smaller when it is wider than `w`;
    /// `x` is where it begins, its middle or its end, as `align` says
    Text { x: f32, y: f32, w: f32, size: f32, align: Align, fill: Colour, text: String },
    /// a line of lyrics with outlined letters, placed as `Text` (the readings are above it)
    Lyric { x: f32, y: f32, w: f32, size: f32, align: Align, from: Colour, to: Colour, edge: Colour, runs: Vec<Run> },
}

/// What lies behind the shapes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Background {
    /// a picture or a video (None: the playing song's cover, out of focus)
    pub file: Option<String>,
    /// how much darker it is made (0 to 1)
    pub dim: f32,
}

/// 2.46: the player's list of songs with its search box, drawn over the shapes for the user to
/// choose from; the song chosen is told as an `input` message with this `key`.
#[derive(Clone, Debug, PartialEq)]
pub struct Songs {
    pub key: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    pub background: Background,
    pub shapes: Vec<Shape>,
    pub controls: Vec<Control>,
    pub songs: Option<Songs>,
    /// at the end of a song the music stops and the stage stays, instead of the next song
    pub hold: bool,
}

/// What an answer says about the stage.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Open,
    Close,
    Show(Box<Stage>),
}

fn number(v: &Value, key: &str) -> f32 {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0).clamp(-100_000.0, 100_000.0) as f32
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect()
}

/// `#rrggbb` or `#rrggbbaa`.
fn colour(v: &Value, key: &str) -> Option<Colour> {
    let hex = v.get(key).and_then(Value::as_str)?.strip_prefix('#')?;
    if !hex.is_ascii() || !matches!(hex.len(), 6 | 8) {
        return None;
    }
    let byte = |i: usize| hex.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok());
    Some([byte(0)?, byte(2)?, byte(4)?, if hex.len() == 8 { byte(6)? } else { 255 }])
}

const WHITE: Colour = [255; 4];

impl Shape {
    /// One shape as the add-on gives it (None: a kind this player does not know, or not whole).
    fn from_json(v: &Value) -> Option<Shape> {
        let (x, y, w) = (number(v, "x"), number(v, "y"), number(v, "w").max(0.0));
        let size = number(v, "size").clamp(4.0, 400.0);
        let align = match v.get("align").and_then(Value::as_str) {
            Some("center") => Align::Centre,
            Some("right") => Align::Right,
            _ => Align::Left,
        };
        let (fill, line, thick) = (colour(v, "fill"), colour(v, "line"), number(v, "thick").clamp(0.0, 200.0));
        match v.get("kind").and_then(Value::as_str)? {
            "rect" => Some(Shape::Rect { x, y, w, h: number(v, "h").max(0.0), round: number(v, "round").max(0.0), fill, line, thick }),
            "circle" => Some(Shape::Circle { x, y, r: number(v, "r").max(0.0), fill, line, thick }),
            "path" => {
                let n: Vec<f32> = v.get("points").and_then(Value::as_array)?.iter().take(MAX_POINTS * 2).filter_map(Value::as_f64).map(|n| n as f32).collect();
                let points: Vec<(f32, f32)> = n.chunks_exact(2).map(|p| (p[0], p[1])).filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
                (points.len() > 1).then(|| Shape::Path { points, line: line.unwrap_or(WHITE), thick: thick.max(0.5) })
            }
            "text" => Some(Shape::Text { x, y, w, size, align, fill: fill.unwrap_or(WHITE), text: text(v, "text") }),
            "lyric" => {
                let run = |r: &Value| Run { text: text(r, "text"), ruby: text(r, "ruby"), fill: number(r, "fill").clamp(0.0, 1.0) };
                Some(Shape::Lyric {
                    x,
                    y,
                    w,
                    size,
                    align,
                    from: colour(v, "from").unwrap_or(WHITE),
                    to: colour(v, "to").unwrap_or(WHITE),
                    edge: colour(v, "edge").unwrap_or([0, 0, 0, 255]),
                    runs: v.get("runs").and_then(Value::as_array)?.iter().take(MAX_RUNS).map(run).filter(|r| !r.text.is_empty()).collect(),
                })
            }
            _ => None,
        }
    }
}

/// What an answer says about the stage (None: nothing).  Shapes and controls of a kind this
/// player does not know are left out, so an add-on may use newer ones.
pub fn wish(answer: &Value) -> Option<Wish> {
    let v = answer.get("stage")?;
    if let Some(open) = v.as_bool() {
        return Some(if open { Wish::Open } else { Wish::Close });
    }
    v.as_object()?;
    let list = |key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let back = v.get("background");
    let songs = v.get("songs").map(|s| Songs { key: text(s, "key"), title: text(s, "title") });
    Some(Wish::Show(Box::new(Stage {
        background: Background {
            file: back.and_then(|b| b.get("file")).and_then(Value::as_str).filter(|f| !f.is_empty()).map(str::to_string),
            dim: back.map_or(0.0, |b| number(b, "dim")).clamp(0.0, 1.0),
        },
        shapes: list("shapes").iter().take(MAX_SHAPES).filter_map(Shape::from_json).collect(),
        controls: list("controls").iter().take(MAX_CONTROLS).filter_map(Control::from_json).collect(),
        songs: songs.filter(|s| !s.key.is_empty()),
        hold: v.get("hold").and_then(Value::as_bool).unwrap_or(false),
    })))
}

/// The songs an answer asks to be played (`"play"`: a path or a list of them).
pub fn songs_to_play(answer: &Value) -> Vec<String> {
    let path = |v: &Value| v.as_str().filter(|p| !p.is_empty()).map(str::to_string);
    match answer.get("play") {
        Some(v) if v.as_array().is_some() => v.as_array().into_iter().flatten().filter_map(path).collect(),
        Some(v) => path(v).into_iter().collect(),
        None => vec![],
    }
}

/// What the stage is told for each picture.
#[derive(Clone, Debug)]
pub struct Moment {
    /// the picture's size in points
    pub width: f32,
    pub height: f32,
    /// the song (`addons::song_json()`) or Null
    pub song: Value,
    /// playing, paused or stopped
    pub state: &'static str,
    /// the second of the song that is heard
    pub position: f64,
    pub duration: f64,
    /// the song was played to its end and nothing follows (`Stage::hold`)
    pub ended: bool,
}

pub fn frame_json(m: &Moment) -> Value {
    Obj::new()
        .put("type", "stage")
        .put("event", "frame")
        .put("width", m.width as f64)
        .put("height", m.height as f64)
        .put("song", m.song.clone())
        .put("state", m.state)
        .put("position", m.position)
        .put("duration", m.duration)
        .put("ended", m.ended)
        .build()
}

/// The user closed the stage.
pub fn closed_json() -> Value {
    Obj::new().put("type", "stage").put("event", "closed").build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn a_stage_is_read_and_what_is_wrong_left_out() {
        let says = |t: &str| wish(&json::parse(t).unwrap());
        assert_eq!(says(r#"{"notice": "Hello"}"#), None);
        assert_eq!(says(r#"{"stage": true}"#), Some(Wish::Open));
        assert_eq!(says(r#"{"stage": false}"#), Some(Wish::Close));
        assert_eq!(says(r#"{"stage": 3}"#), None);
        let Some(Wish::Show(s)) = says(
            r##"{"stage": {"hold": true, "background": {"file": "/v/sea.mp4", "dim": 0.4}, "shapes": [
                {"kind": "rect", "x": 1, "y": 2, "w": 3, "h": 4, "round": 1, "fill": "#0102037f"},
                {"kind": "hologram"},
                {"kind": "path", "points": [0, 0], "line": "#ffffff"},
                {"kind": "path", "points": [0, 0, 5, 6], "line": "#zzzzzz", "thick": 2},
                {"kind": "text", "x": 5, "y": 6, "w": 100, "size": 20, "align": "right", "fill": "#ff0000", "text": "Hi\n"},
                {"kind": "lyric", "x": 5, "y": 6, "w": 100, "size": 20, "from": "#ffffff", "to": "#0000ff", "runs": [
                    {"text": "桜", "ruby": "さくら", "fill": 0.5}, {"text": ""}, {"text": "が", "fill": 7}]}
            ], "controls": [{"kind": "choice", "key": "m", "label": "Mic", "value": "B", "choices": ["A", "B"]}], "songs": {"key": "sing", "title": "Which one?"}}}"##,
        ) else {
            panic!()
        };
        assert!(s.hold);
        assert_eq!(s.background, Background { file: Some("/v/sea.mp4".into()), dim: 0.4 });
        assert_eq!(s.controls.len(), 1);
        assert_eq!(s.songs, Some(Songs { key: "sing".into(), title: "Which one?".into() }));
        let Some(Wish::Show(none)) = says(r#"{"stage": {"songs": {"title": "Which one?"}}}"#) else { panic!() };
        assert_eq!(none.songs, None);
        let run = |t: &str, r: &str, fill| Run { text: t.into(), ruby: r.into(), fill };
        assert_eq!(
            s.shapes,
            [
                Shape::Rect { x: 1.0, y: 2.0, w: 3.0, h: 4.0, round: 1.0, fill: Some([1, 2, 3, 127]), line: None, thick: 0.0 },
                Shape::Path { points: vec![(0.0, 0.0), (5.0, 6.0)], line: WHITE, thick: 2.0 },
                Shape::Text { x: 5.0, y: 6.0, w: 100.0, size: 20.0, align: Align::Right, fill: [255, 0, 0, 255], text: "Hi".into() },
                Shape::Lyric {
                    x: 5.0,
                    y: 6.0,
                    w: 100.0,
                    size: 20.0,
                    align: Align::Left,
                    from: WHITE,
                    to: [0, 0, 255, 255],
                    edge: [0, 0, 0, 255],
                    runs: vec![run("桜", "さくら", 0.5), run("が", "", 1.0)],
                },
            ]
        );
    }

    #[test]
    fn the_songs_to_play_are_one_or_several() {
        let songs = |t: &str| songs_to_play(&json::parse(t).unwrap());
        assert_eq!(songs(r#"{"play": "/m/a.flac"}"#), ["/m/a.flac"]);
        assert_eq!(songs(r#"{"play": ["/m/a.flac", 3, "/m/b.flac"]}"#), ["/m/a.flac", "/m/b.flac"]);
        assert!(songs(r#"{"stage": true}"#).is_empty());
    }
}
