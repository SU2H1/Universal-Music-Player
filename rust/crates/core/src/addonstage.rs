//! An add-on's stage: a picture over the whole window that the add-on composes while a song
//! plays (the Karaoke add-on's screen).  An add-on whose description says `"stage": true` is
//! asked for each picture (`frame_json()`: the size, the song and its second) and answers with
//! `"stage"`: a background, shapes (`Shape`) and controls for the bar below (`addonwindow`'s
//! kinds).  The player draws them (`gui/src/addonstage.rs`).  `"stage": true` in the answer to
//! a command opens it, `false` closes it; `docs/components.md` ("A stage") describes it for
//! authors.
//!
//! 2.47: an add-on may be the whole screen (`"bar": false`): then the player draws no bar, and
//! the picture holds what the user works with, buttons, sliders, a text field and parts that
//! scroll, all in the add-on's own look.
//!
//! 2.52: a stage may also come by itself while a song plays and nobody uses the player: the
//! add-on asks for it with `idle_after`, is told (`idle_json()`) and opens it with its answer.
//! Such a stage says how often it needs a new picture (`every`), that the display must stay on
//! (`awake`) and that the pointer is not shown (`"pointer": false`).
//!
//! 2.57: a video behind the shapes may be where the song is (`Background::follow`), as the music
//! video of the song's own whose file each picture's message names (`Moment::video_file`).

use crate::addons::MAX_TEXT;
use crate::addonwindow::{Control, MAX_CONTROLS};
use crate::json::{Obj, Value};

pub const MAX_SHAPES: usize = 2_000;
pub const MAX_POINTS: usize = 4_000;
pub const MAX_RUNS: usize = 200;
/// 2.56: the most letters of a text over several lines.
pub const MAX_WORDS: usize = 10_000;
/// 2.47: the most songs a picture is given (`Find::count`).
pub const MAX_FOUND: usize = 200;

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
    /// a line through points; with `fill` a closed shape without dents (2.47)
    Path { points: Vec<(f32, f32)>, fill: Option<Colour>, line: Option<Colour>, thick: f32 },
    /// a line of text whose middle is at the height `y`, made smaller when it is wider than `w`
    /// (`cut`, 2.47: ended with … instead); `x` is where it begins, its middle or its end, as
    /// `align` says
    Text { x: f32, y: f32, w: f32, size: f32, align: Align, fill: Colour, cut: bool, text: String },
    /// a line of lyrics with outlined letters, placed as `Text` (the readings are above it)
    Lyric { x: f32, y: f32, w: f32, size: f32, align: Align, from: Colour, to: Colour, edge: Colour, runs: Vec<Run> },
    /// 2.47: the cover of a song of the library
    Cover { x: f32, y: f32, w: f32, h: f32, round: f32, song: String },
    /// 2.47: a part of the picture the user can click, drawn as `Rect` (what is on it are shapes
    /// after it); `over` lies on it while the pointer is there, `tip` says what it does, and
    /// `files` makes it open the system's dialog for files with these endings
    Button { x: f32, y: f32, w: f32, h: f32, round: f32, fill: Option<Colour>, over: Colour, key: String, tip: String, files: Option<Vec<String>> },
    /// 2.47: a slider from 0 to 1: `fill` up to its `value`, `back` after it
    Slider { x: f32, y: f32, w: f32, h: f32, fill: Colour, back: Colour, key: String, tip: String, value: f32 },
    /// 2.47: a line of text the user types; `focus`: ready to type in when it appears
    Field { x: f32, y: f32, w: f32, h: f32, size: f32, fill: Colour, key: String, value: String, hint: String, focus: bool },
    /// 2.47: a part that scrolls: `shapes` lie in a picture of the same width that is `long`
    /// points high, of which the user moves the part shown
    Scroll { x: f32, y: f32, w: f32, h: f32, key: String, long: f32, shapes: Vec<Shape> },
    /// 2.56: a rectangle that goes from one colour at its top (`across`: its left) to another
    Fade { x: f32, y: f32, w: f32, h: f32, round: f32, from: Colour, to: Colour, across: bool },
    /// 2.56: a picture file, or pixels the add-on handed over (`addonreach::Pictures`), turned by
    /// `turn` degrees around its middle
    Image { x: f32, y: f32, w: f32, h: f32, round: f32, fit: Fit, alpha: f32, turn: f32, file: String, pixels: String },
    /// 2.56: text over at most `lines` lines as wide as `w`, `y` its top
    Words { x: f32, y: f32, w: f32, size: f32, align: Align, fill: Colour, bold: bool, lines: usize, turn: f32, text: String },
    /// 2.56: one of the player's own icons (`icons::named()` in the app) around `x`, `y`
    Icon { x: f32, y: f32, size: f32, fill: Colour, name: String },
    /// 2.56: a part where the add-on follows the pointer itself (`wheel`: the wheel too, which
    /// then scrolls nothing else there)
    Area { x: f32, y: f32, w: f32, h: f32, key: String, hand: bool, wheel: bool },
    /// 2.57: the place of the song's own music video (`Moment::video`), which lies over every
    /// other shape; 200 points high or more
    Video { x: f32, y: f32, w: f32, h: f32 },
}

/// How a picture fills its rectangle: whole with room beside it, cut to fill it, or stretched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    Contain,
    Cover,
    Stretch,
}

/// What lies behind the shapes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Background {
    /// a picture or a video (None: the playing song's cover, out of focus)
    pub file: Option<String>,
    /// 2.57: the video is where the song is, and stands while the song does; else it plays over
    /// and over at its own speed
    pub follow: bool,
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

/// 2.47: songs of the library the add-on wants to show itself: those that match the words, by
/// title, `count` of them from the one at `from` on. They come with the message for the next picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Find {
    pub query: String,
    pub from: usize,
    pub count: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stage {
    pub background: Background,
    pub shapes: Vec<Shape>,
    pub controls: Vec<Control>,
    pub songs: Option<Songs>,
    pub find: Option<Find>,
    /// 2.47: the player draws no bar (and no `controls`): the add-on is the whole screen
    pub bare: bool,
    /// at the end of a song the music stops and the stage stays, instead of the next song
    pub hold: bool,
    /// 2.52: the seconds until the next picture is asked for, when nothing happens until then
    /// (0: as soon as this one was drawn)
    pub every: f32,
    /// 2.52: the display is kept from switching itself off while a song plays
    pub awake: bool,
    /// 2.52: the pointer is not shown over the picture
    pub no_pointer: bool,
    /// 2.56: the keys the add-on is told of while the stage is open
    pub keys: Vec<String>,
    /// Android 1.17: the key of the `input` that a phone's back gesture sends ("": it closes the
    /// stage)
    pub back: String,
}

/// 2.52: the longest a picture stays before the add-on is asked for the next one.
pub const MAX_EVERY: f32 = 60.0;

/// What an answer says about the stage.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Open,
    Close,
    Show(Box<Stage>),
}

pub(crate) fn number(v: &Value, key: &str) -> f32 {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0).clamp(-10_000_000.0, 10_000_000.0) as f32
}

pub(crate) fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect()
}

/// `#rrggbb` or `#rrggbbaa`.
pub(crate) fn colour(v: &Value, key: &str) -> Option<Colour> {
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
    pub(crate) fn from_json(v: &Value) -> Option<Shape> {
        Shape::read(v, true)
    }

    /// `parts`: a part that scrolls may be here (not inside another one).
    fn read(v: &Value, parts: bool) -> Option<Shape> {
        let (x, y, w) = (number(v, "x"), number(v, "y"), number(v, "w").max(0.0));
        let size = number(v, "size").clamp(4.0, 400.0);
        let align = match v.get("align").and_then(Value::as_str) {
            Some("center") => Align::Centre,
            Some("right") => Align::Right,
            _ => Align::Left,
        };
        let (fill, line, thick) = (colour(v, "fill"), colour(v, "line"), number(v, "thick").clamp(0.0, 200.0));
        let (h, round) = (number(v, "h").max(0.0), number(v, "round").max(0.0));
        let yes = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
        let key = || Some(text(v, "key")).filter(|k| !k.is_empty());
        match v.get("kind").and_then(Value::as_str)? {
            "rect" => Some(Shape::Rect { x, y, w, h, round, fill, line, thick }),
            "circle" => Some(Shape::Circle { x, y, r: number(v, "r").max(0.0), fill, line, thick }),
            "path" => {
                let n: Vec<f32> = v.get("points").and_then(Value::as_array)?.iter().take(MAX_POINTS * 2).filter_map(Value::as_f64).map(|n| n as f32).collect();
                let points: Vec<(f32, f32)> = n.chunks_exact(2).map(|p| (p[0], p[1])).filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
                (points.len() > 1).then(|| Shape::Path { points, fill, line: line.or(fill.is_none().then_some(WHITE)), thick: thick.max(0.5) })
            }
            "text" => Some(Shape::Text { x, y, w, size, align, fill: fill.unwrap_or(WHITE), cut: yes("cut"), text: text(v, "text") }),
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
            "cover" => Some(Shape::Cover { x, y, w, h, round, song: path(v, "song") }),
            "button" => {
                let ending = |e: &Value| e.as_str().map(|e| e.chars().filter(|c| c.is_ascii_alphanumeric()).take(10).collect::<String>()).filter(|e| !e.is_empty());
                let files = v.get("files").and_then(Value::as_array).map(|f| f.iter().take(40).filter_map(ending).collect());
                Some(Shape::Button { x, y, w, h, round, fill, over: colour(v, "over").unwrap_or([255, 255, 255, 28]), key: key()?, tip: text(v, "tip"), files })
            }
            "slider" => {
                let back = colour(v, "back").unwrap_or([255, 255, 255, 64]);
                Some(Shape::Slider { x, y, w, h, fill: fill.unwrap_or(WHITE), back, key: key()?, tip: text(v, "tip"), value: number(v, "value").clamp(0.0, 1.0) })
            }
            "field" => Some(Shape::Field { x, y, w, h, size, fill: fill.unwrap_or(WHITE), key: key()?, value: text(v, "value"), hint: text(v, "hint"), focus: yes("focus") }),
            "fade" => {
                let clear = [0; 4];
                Some(Shape::Fade { x, y, w, h, round, from: colour(v, "from").unwrap_or(clear), to: colour(v, "to").unwrap_or(clear), across: yes("across") })
            }
            "image" => {
                let fit = match v.get("fit").and_then(Value::as_str) {
                    Some("cover") => Fit::Cover,
                    Some("stretch") => Fit::Stretch,
                    _ => Fit::Contain,
                };
                let alpha = v.get("alpha").map_or(1.0, |_| number(v, "alpha").clamp(0.0, 1.0));
                Some(Shape::Image { x, y, w, h, round, fit, alpha, turn: number(v, "turn"), file: path(v, "file"), pixels: text(v, "pixels") })
            }
            "words" => {
                let long = v.get("text").and_then(Value::as_str).unwrap_or("").chars().filter(|c| !c.is_control() || *c == '\n').take(MAX_WORDS).collect();
                let lines = v.get("lines").map_or(100, |_| number(v, "lines").clamp(1.0, 1_000.0) as usize);
                Some(Shape::Words { x, y, w, size, align, fill: fill.unwrap_or(WHITE), bold: yes("bold"), lines, turn: number(v, "turn"), text: long })
            }
            "video" => Some(Shape::Video { x, y, w, h }),
            "icon" => Some(Shape::Icon { x, y, size, fill: fill.unwrap_or(WHITE), name: text(v, "name") }),
            "area" => Some(Shape::Area { x, y, w, h, key: key()?, hand: yes("hand"), wheel: yes("wheel") }),
            "scroll" if parts => {
                let long = v.get("long").and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0).clamp(0.0, 10_000_000.0) as f32;
                let shapes = v.get("shapes").and_then(Value::as_array)?.iter().take(MAX_SHAPES).filter_map(|s| Shape::read(s, false)).collect();
                Some(Shape::Scroll { x, y, w, h, key: key()?, long, shapes })
            }
            _ => None,
        }
    }
}

/// A file's path, whole.
fn path(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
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
            follow: back.and_then(|b| b.get("follow")).and_then(Value::as_bool).unwrap_or(false),
            dim: back.map_or(0.0, |b| number(b, "dim")).clamp(0.0, 1.0),
        },
        shapes: list("shapes").iter().take(MAX_SHAPES).filter_map(Shape::from_json).collect(),
        controls: list("controls").iter().take(MAX_CONTROLS).filter_map(Control::from_json).collect(),
        songs: songs.filter(|s| !s.key.is_empty()),
        find: find(v),
        bare: v.get("bar").and_then(Value::as_bool) == Some(false),
        hold: v.get("hold").and_then(Value::as_bool).unwrap_or(false),
        every: number(v, "every").clamp(0.0, MAX_EVERY),
        awake: v.get("awake").and_then(Value::as_bool).unwrap_or(false),
        no_pointer: v.get("pointer").and_then(Value::as_bool) == Some(false),
        keys: crate::addonwindow::keys(v),
        back: text(v, "back"),
    })))
}

/// The songs of the library a picture wants (`"find"`).
pub(crate) fn find(picture: &Value) -> Option<Find> {
    let f = picture.get("find").filter(|f| f.as_object().is_some())?;
    let whole = |key: &str| f.get(key).and_then(Value::as_f64).filter(|n| *n > 0.0).map_or(0, |n| n as usize);
    Some(Find { query: text(f, "query"), from: whole("from"), count: whole("count").min(MAX_FOUND) })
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
    /// 2.47: the window is full screen
    pub full_screen: bool,
    /// 2.47: how far each part that scrolls was moved, by its key
    pub scroll: Vec<(String, f32)>,
    /// 2.47: the songs the last picture asked for (`found_json()`), or Null
    pub songs: Value,
    /// 2.52: the stage came by itself because nobody used the player (`idle_json()`)
    pub by_idle: bool,
    /// 2.52: the seconds since the user last moved the pointer, clicked, scrolled or typed
    pub untouched: f64,
    /// 2.52: the player's window is the one the user works in
    pub in_front: bool,
    /// 2.57: the song's own music video from the internet (`Shape::Video`): none, ready (it has
    /// one), loading, shown or failed
    pub video: &'static str,
    /// 2.57: the song's music video, where it is a file on this computer
    pub video_file: Option<String>,
}

/// 2.47: the songs asked for: how many match in all, and those from `find.from` on.
pub fn found_json(find: &Find, total: usize, songs: Vec<Value>) -> Value {
    Obj::new().put("query", find.query.as_str()).put("from", find.from as f64).put("total", total as f64).put("list", Value::Array(songs)).build()
}

/// 2.47: the message for a slider or a text field: `moving` while the user still drags it.
pub fn moved_json(key: &str, value: f64, moving: bool) -> Value {
    Obj::new().put("type", "input").put("key", key).put("value", value).put("moving", moving).build()
}

/// 2.56: the message for the pointer in an `area`: `what` is down, move, up, wheel (`by` points)
/// or leave, at `x` and `y` in points from the area's top left corner.
pub fn pointer_json(key: &str, what: &str, x: f32, y: f32, by: f32) -> Value {
    let value = Obj::new().put("do", what).put("x", x as f64).put("y", y as f64).put_if("by", by != 0.0, || (by as f64).into()).build();
    Obj::new().put("type", "input").put("key", key).put("value", value).build()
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
        .put("full_screen", m.full_screen)
        .put("by_idle", m.by_idle)
        .put("untouched", m.untouched)
        .put("in_front", m.in_front)
        .put("video", m.video)
        .put_if("scroll", !m.scroll.is_empty(), || m.scroll.iter().fold(Obj::new(), |o, (key, at)| o.put(key.as_str(), *at as f64)).build())
        .put_if("songs", !m.songs.is_null(), || m.songs.clone())
        .put_if("video_file", m.video_file.is_some(), || m.video_file.as_deref().unwrap_or("").into())
        .build()
}

/// 2.52: a song plays and nobody has used the player for the seconds the add-on asked for
/// (`idle_after`); it may open its stage with its answer.
pub fn idle_json(seconds: f64) -> Value {
    Obj::new().put("type", "idle").put("seconds", seconds).build()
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
            r##"{"stage": {"hold": true, "back": "leave", "background": {"file": "/v/sea.mp4", "dim": 0.4}, "shapes": [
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
        assert!(s.hold && s.back == "leave");
        assert_eq!(s.background, Background { file: Some("/v/sea.mp4".into()), follow: false, dim: 0.4 });
        assert_eq!(s.controls.len(), 1);
        assert_eq!(s.songs, Some(Songs { key: "sing".into(), title: "Which one?".into() }));
        let Some(Wish::Show(none)) = says(r#"{"stage": {"songs": {"title": "Which one?"}}}"#) else { panic!() };
        assert_eq!((none.songs, none.back), (None, String::new()));
        let run = |t: &str, r: &str, fill| Run { text: t.into(), ruby: r.into(), fill };
        assert_eq!(
            s.shapes,
            [
                Shape::Rect { x: 1.0, y: 2.0, w: 3.0, h: 4.0, round: 1.0, fill: Some([1, 2, 3, 127]), line: None, thick: 0.0 },
                Shape::Path { points: vec![(0.0, 0.0), (5.0, 6.0)], fill: None, line: Some(WHITE), thick: 2.0 },
                Shape::Text { x: 5.0, y: 6.0, w: 100.0, size: 20.0, align: Align::Right, fill: [255, 0, 0, 255], cut: false, text: "Hi".into() },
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
    fn a_stage_that_is_the_whole_screen_247() {
        let says = |t: &str| match wish(&json::parse(t).unwrap()) {
            Some(Wish::Show(s)) => *s,
            other => panic!("{other:?}"),
        };
        let s = says(
            r##"{"stage": {"bar": false, "find": {"query": "sea", "from": 30, "count": 9000}, "shapes": [
                {"kind": "button", "key": "sing", "x": 1, "y": 2, "w": 30, "h": 40, "round": 8, "fill": "#010203", "tip": "Sing"},
                {"kind": "button", "x": 1, "y": 2, "w": 30, "h": 40},
                {"kind": "button", "key": "file", "w": 30, "h": 40, "over": "#ffffff", "files": ["mp4", "../x", 3, ""]},
                {"kind": "slider", "key": "seek", "w": 100, "h": 6, "value": 7},
                {"kind": "field", "key": "query", "w": 100, "h": 20, "size": 16, "hint": "Search", "focus": true},
                {"kind": "path", "points": [0, 0, 5, 6, 0, 9], "fill": "#ffffff"},
                {"kind": "scroll", "key": "songs", "w": 100, "h": 200, "long": 120000, "shapes": [
                    {"kind": "cover", "y": 110000, "w": 40, "h": 40, "round": 4, "song": "/m/a.flac"},
                    {"kind": "scroll", "key": "inner", "w": 1, "h": 1, "long": 5, "shapes": []}]}
            ]}}"##,
        );
        assert!(s.bare && !says(r#"{"stage": {}}"#).bare && says(r#"{"stage": {}}"#).find.is_none());
        assert_eq!(s.find, Some(Find { query: "sea".into(), from: 30, count: MAX_FOUND }));
        let (x, y) = (0.0, 0.0);
        let cover = Shape::Cover { x, y: 110_000.0, w: 40.0, h: 40.0, round: 4.0, song: "/m/a.flac".into() };
        let light = [255, 255, 255, 28];
        assert_eq!(
            s.shapes,
            [
                Shape::Button { x: 1.0, y: 2.0, w: 30.0, h: 40.0, round: 8.0, fill: Some([1, 2, 3, 255]), over: light, key: "sing".into(), tip: "Sing".into(), files: None },
                Shape::Button { x, y, w: 30.0, h: 40.0, round: 0.0, fill: None, over: WHITE, key: "file".into(), tip: String::new(), files: Some(vec!["mp4".into(), "x".into()]) },
                Shape::Slider { x, y, w: 100.0, h: 6.0, fill: WHITE, back: [255, 255, 255, 64], key: "seek".into(), tip: String::new(), value: 1.0 },
                Shape::Field { x, y, w: 100.0, h: 20.0, size: 16.0, fill: WHITE, key: "query".into(), value: String::new(), hint: "Search".into(), focus: true },
                Shape::Path { points: vec![(0.0, 0.0), (5.0, 6.0), (0.0, 9.0)], fill: Some(WHITE), line: None, thick: 0.5 },
                Shape::Scroll { x, y, w: 100.0, h: 200.0, key: "songs".into(), long: 120_000.0, shapes: vec![cover] },
            ]
        );
        let songs = found_json(s.find.as_ref().unwrap(), 31, vec![Value::Null]);
        let mut m = Moment {
            width: 1024.0,
            height: 768.0,
            song: Value::Null,
            state: "stopped",
            position: 0.0,
            duration: 0.0,
            ended: false,
            full_screen: true,
            scroll: vec![("songs".into(), 320.0)],
            songs,
            by_idle: false,
            untouched: 2.5,
            in_front: true,
            video: "ready",
            video_file: None,
        };
        let v = frame_json(&m);
        assert_eq!(v.get("video").and_then(Value::as_str), Some("ready"));
        assert_eq!(v.get("scroll").and_then(|s| s.get("songs")).and_then(Value::as_f64), Some(320.0));
        assert_eq!(v.get("songs").and_then(|s| s.get("total")).and_then(Value::as_f64), Some(31.0));
        assert_eq!(v.get("full_screen").and_then(Value::as_bool), Some(true));
        (m.scroll, m.songs) = (vec![], Value::Null);
        assert!(frame_json(&m).get("songs").is_none() && frame_json(&m).get("scroll").is_none());
        // 2.57: the song's music video, and a background that is where the song is
        assert!(frame_json(&m).get("video_file").is_none());
        m.video_file = Some("/v/dawn.mp4".into());
        assert_eq!(frame_json(&m).get("video_file").and_then(Value::as_str), Some("/v/dawn.mp4"));
        let v = json::parse(r#"{"stage": {"background": {"file": "/v/dawn.mp4", "follow": true, "dim": 0.2}}}"#).unwrap();
        let Some(Wish::Show(s)) = wish(&v) else { panic!() };
        assert_eq!(s.background, Background { file: Some("/v/dawn.mp4".into()), follow: true, dim: 0.2 });
    }

    #[test]
    fn a_picture_has_images_words_and_follows_the_pointer_256() {
        let v = json::parse(
            r##"{"stage": {"keys": ["Space"], "shapes": [
                {"kind": "fade", "w": 9, "h": 9, "from": "#000000", "across": true},
                {"kind": "image", "w": 9, "h": 9, "pixels": "scope", "turn": 45},
                {"kind": "image", "w": 9, "h": 9, "file": "/p/a.jpg", "fit": "cover", "alpha": 0},
                {"kind": "words", "w": 90, "size": 14, "text": "One\nTwo", "lines": 2},
                {"kind": "area", "key": "pad", "w": 9, "h": 9, "hand": true}, {"kind": "area", "w": 9, "h": 9},
                {"kind": "icon", "size": 20, "name": "play"},
                {"kind": "video", "x": 5, "w": 640, "h": 360}]}}"##,
        )
        .unwrap();
        let Some(Wish::Show(s)) = wish(&v) else { panic!() };
        assert_eq!((s.shapes.len(), s.keys), (7, vec!["Space".to_string()]));
        assert_eq!(s.shapes[6], Shape::Video { x: 5.0, y: 0.0, w: 640.0, h: 360.0 });
        assert!(matches!(s.shapes[0], Shape::Fade { from: [0, 0, 0, 255], to: [0, 0, 0, 0], across: true, .. }));
        assert!(matches!(&s.shapes[1], Shape::Image { fit: Fit::Contain, alpha: 1.0, turn: 45.0, pixels, .. } if pixels == "scope"));
        assert!(matches!(&s.shapes[2], Shape::Image { fit: Fit::Cover, alpha: 0.0, file, .. } if file == "/p/a.jpg"));
        assert!(matches!(&s.shapes[3], Shape::Words { lines: 2, bold: false, text, .. } if text == "One\nTwo"));
        assert!(matches!(&s.shapes[4], Shape::Area { hand: true, wheel: false, .. }));
        assert!(matches!(&s.shapes[5], Shape::Icon { size: 20.0, name, .. } if name == "play"));
    }

    #[test]
    fn a_stage_for_when_nobody_uses_the_player_252() {
        let says = |t: &str| match wish(&json::parse(t).unwrap()) {
            Some(Wish::Show(s)) => (s.every, s.awake, s.no_pointer),
            other => panic!("{other:?}"),
        };
        assert_eq!(says(r#"{"stage": {"every": 0.5, "awake": true, "pointer": false}}"#), (0.5, true, true));
        assert_eq!(says(r#"{"stage": {"pointer": true}}"#), (0.0, false, false), "as before without them");
        assert_eq!(says(r#"{"stage": {"every": -3}}"#).0, 0.0);
        assert_eq!(says(r#"{"stage": {"every": 1e9}}"#).0, MAX_EVERY);
        let told = idle_json(120.0);
        assert_eq!(told.get("type").and_then(Value::as_str), Some("idle"));
        assert_eq!(told.get("seconds").and_then(Value::as_f64), Some(120.0));
    }

    #[test]
    fn the_songs_to_play_are_one_or_several() {
        let songs = |t: &str| songs_to_play(&json::parse(t).unwrap());
        assert_eq!(songs(r#"{"play": "/m/a.flac"}"#), ["/m/a.flac"]);
        assert_eq!(songs(r#"{"play": ["/m/a.flac", 3, "/m/b.flac"]}"#), ["/m/a.flac", "/m/b.flac"]);
        assert!(songs(r#"{"stage": true}"#).is_empty());
    }
}
