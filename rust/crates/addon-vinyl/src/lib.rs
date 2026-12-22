//! **Vinyl player**, an add-on for Universal Music Player (the user's ask of 2026-12-22): when
//! an album is clicked, a record slides out of a jacket with the album's cover on it, moves onto
//! a turntable, the tonearm comes down and the album plays while the record turns.
//!
//! It only describes what is shown (a "scene", `docs/components.md`); the player draws it and
//! starts the album.  Build it with `cargo build --release -p ump-addon-vinyl` and install the
//! library it makes (`target/release/libump_vinyl_player.so`, `libump_vinyl_player.dylib` or
//! `ump_vinyl_player.dll`) with Settings → Add-ons → Install from file….

use ump_addon::json::{self, obj, Value};
use ump_addon::{export_addon, Addon, Host};

pub const INFO: &str = r#"{
    "id": "ump.vinyl-player",
    "name": "Vinyl player",
    "version": "1.0.0",
    "author": "Universal Music Player",
    "description": "Click an album: its record slides out of the jacket, moves onto a turntable and plays.",
    "homepage": "https://github.com/SU2H1/Universal-Music-Player",
    "scene": true
}"#;

// The scene's measures (its own units; the player fits it into the window).
const WIDTH: f64 = 1000.0;
const HEIGHT: f64 = 540.0;
const JACKET: f64 = 300.0;
const RECORD: f64 = 148.0;
const LABEL: f64 = 52.0;
/// the height of the jacket's, the record's and the platter's middle
const MIDDLE: f64 = 262.0;
const PLATTER_X: f64 = 655.0;
/// the tonearm's pivot, and its length to the needle: hanging straight down it stands beside the
/// platter, turned by `ARM_IN` degrees the needle is on the first groove, by `ARM_OUT` on the last
const PIVOT: (f64, f64) = (898.0, 118.0);
const ARM: f64 = 268.0;
const ARM_IN: f64 = 30.0;
const ARM_OUT: f64 = 46.3;

// When things happen (seconds).
const OUT: f64 = 0.4;
const LIFT: f64 = 1.2;
const LAND: f64 = 2.2;
const NEEDLE: f64 = 2.4;
const MUSIC: f64 = 3.1;

fn key(t: f64, values: &[(&str, f64)]) -> Value {
    let mut all = vec![("t", Value::Num(t))];
    all.extend(values.iter().map(|(k, v)| (*k, Value::Num(*v))));
    obj(all)
}

/// A shape: its name, its numbers and its colours or texts.
fn shape(name: &str, numbers: &[(&str, f64)], texts: &[(&str, &str)]) -> Value {
    let mut all = vec![("shape", Value::from(name))];
    all.extend(numbers.iter().map(|(k, v)| (*k, Value::Num(*v))));
    all.extend(texts.iter().map(|(k, v)| (*k, Value::from(*v))));
    obj(all)
}

/// The shape with a flag set ("round", "still", "bold").
fn with(shape: Value, flag: &str) -> Value {
    let Value::Obj(mut fields) = shape else { return shape };
    fields.push((flag.to_string(), Value::Bool(true)));
    Value::Obj(fields)
}

fn line(points: &[(f64, f64)], width: f64, color: &str) -> Value {
    let points = points.iter().map(|(x, y)| Value::Arr(vec![Value::Num(*x), Value::Num(*y)])).collect();
    obj(vec![("shape", "line".into()), ("points", Value::Arr(points)), ("width", Value::Num(width)), ("color", color.into())])
}

fn group(keys: Vec<Value>, items: Vec<Value>, more: Vec<(&str, Value)>) -> Value {
    let mut all = vec![("keys", Value::Arr(keys)), ("items", Value::Arr(items))];
    all.extend(more);
    obj(all)
}

/// The scene of an album.
pub fn scene(title: &str, artist: &str) -> Value {
    // the turntable comes up from below while the record is in the air
    let rise = |x: f64, y: f64| vec![key(LIFT, &[("x", x), ("y", y + 60.0), ("alpha", 0.0)]), key(LIFT + 0.7, &[("y", y), ("alpha", 1.0)])];
    let (deck_x, deck_y) = (705.0, 262.0);
    let deck = group(
        rise(deck_x, deck_y),
        vec![
            shape("shadow", &[("w", 550.0), ("h", 440.0), ("y", 12.0), ("blur", 44.0), ("alpha", 0.45)], &[]),
            shape("rect", &[("w", 550.0), ("h", 440.0), ("corner", 16.0)], &[("color", "#8a5a36"), ("color2", "#5b3820")]),
            shape("rect", &[("w", 534.0), ("h", 424.0), ("corner", 11.0)], &[("color", "#3a3a3e"), ("color2", "#242427")]),
            // the start button and the speed's lamp
            shape("circle", &[("x", -232.0), ("y", 180.0), ("r", 17.0)], &[("color", "#d9dade"), ("color2", "#94969c")]),
            shape("ring", &[("x", -232.0), ("y", 180.0), ("r", 17.0), ("width", 1.5)], &[("color", "#00000066")]),
            shape("circle", &[("x", -200.0), ("y", 190.0), ("r", 3.5)], &[("color", "#ff6a4d")]),
            // where the arm rests, and its base
            shape("circle", &[("x", PIVOT.0 - deck_x), ("y", PIVOT.1 - deck_y), ("r", 42.0)], &[("color", "#4a4a4f"), ("color2", "#1b1b1d")]),
            shape("ring", &[("x", PIVOT.0 - deck_x), ("y", PIVOT.1 - deck_y), ("r", 42.0), ("width", 1.5)], &[("color", "#ffffff2e")]),
        ],
        vec![],
    );
    let platter = group(
        rise(PLATTER_X, MIDDLE),
        vec![
            shape("shadow", &[("r", 172.0), ("y", 6.0), ("blur", 26.0), ("alpha", 0.5)], &[]),
            shape("circle", &[("r", 172.0)], &[("color", "#f1f2f4"), ("color2", "#a4a6ac")]),
            shape("ring", &[("r", 168.0), ("width", 1.2)], &[("color", "#00000040")]),
            shape("circle", &[("r", 160.0)], &[("color", "#1d1d1f"), ("color2", "#29292c")]),
            shape("circle", &[("r", 4.0)], &[("color", "#ffffff"), ("color2", "#9a9ca2")]),
        ],
        vec![],
    );
    let record = group(
        vec![
            key(0.0, &[("x", WIDTH / 2.0), ("y", MIDDLE), ("alpha", 0.0)]),
            // (hidden until the jacket, which fades in, covers it)
            key(0.36, &[]),
            key(OUT, &[("alpha", 1.0)]),
            key(LIFT, &[("x", WIDTH / 2.0 + 185.0), ("scale", 1.0)]),
            key((LIFT + LAND) / 2.0, &[("x", PLATTER_X + 8.0), ("y", MIDDLE - 14.0), ("scale", 1.07)]),
            key(LAND, &[("x", PLATTER_X), ("y", MIDDLE), ("scale", 1.0)]),
        ],
        vec![
            with(shape("shadow", &[("r", RECORD), ("y", 5.0), ("blur", 18.0), ("alpha", 0.45)], &[]), "still"),
            shape("circle", &[("r", RECORD)], &[("color", "#1b1b1d"), ("color2", "#0c0c0d")]),
            shape("rings", &[("r", RECORD - 5.0), ("inner", LABEL + 12.0), ("count", 34.0), ("width", 0.8)], &[("color", "#ffffff12")]),
            // the gaps between the songs, and the rim
            shape("ring", &[("r", 121.0), ("width", 1.8)], &[("color", "#00000099")]),
            shape("ring", &[("r", 98.0), ("width", 1.8)], &[("color", "#00000099")]),
            shape("ring", &[("r", 79.0), ("width", 1.8)], &[("color", "#00000099")]),
            shape("ring", &[("r", RECORD - 1.0), ("width", 1.2)], &[("color", "#ffffff30")]),
            with(shape("sheen", &[("r", RECORD - 3.0), ("inner", LABEL), ("angle", -52.0), ("width", 62.0)], &[("color", "#ffffff3c")]), "still"),
            with(shape("sheen", &[("r", RECORD - 3.0), ("inner", LABEL), ("angle", 28.0), ("width", 26.0)], &[("color", "#ffffff1c")]), "still"),
            with(shape("cover", &[("size", 2.0 * LABEL)], &[]), "round"),
            shape("ring", &[("r", LABEL), ("width", 1.4)], &[("color", "#00000080")]),
            shape("circle", &[("r", 4.5)], &[("color", "#ffffff"), ("color2", "#9a9ca2")]),
            shape("ring", &[("r", 5.0), ("width", 1.0)], &[("color", "#00000080")]),
        ],
        vec![("spin", obj(vec![("rpm", Value::Num(100.0 / 3.0)), ("from", Value::Num(LAND))]))],
    );
    let half = JACKET / 2.0;
    let jacket = group(
        vec![
            key(0.0, &[("x", WIDTH / 2.0), ("y", MIDDLE), ("scale", 0.92), ("alpha", 0.0)]),
            key(0.35, &[("scale", 1.0), ("alpha", 1.0)]),
            key(LIFT, &[]),
            key(LAND - 0.2, &[("x", 205.0)]),
        ],
        vec![
            shape("shadow", &[("w", JACKET), ("h", JACKET), ("y", 8.0), ("blur", 30.0), ("alpha", 0.45)], &[]),
            shape("cover", &[("size", JACKET), ("corner", 3.0)], &[]),
            // the spine's fold at the left, the opening at the right
            line(&[(5.0 - half, 1.0 - half), (5.0 - half, half - 1.0)], 1.6, "#ffffff38"),
            line(&[(8.0 - half, 1.0 - half), (8.0 - half, half - 1.0)], 1.6, "#00000038"),
            line(&[(half - 1.2, 2.0 - half), (half - 1.2, half - 2.0)], 2.4, "#00000080"),
        ],
        vec![],
    );
    let names = group(
        vec![key(LIFT + 0.6, &[("x", 205.0), ("y", 442.0), ("alpha", 0.0)]), key(LAND + 0.1, &[("alpha", 1.0)])],
        vec![
            with(shape("text", &[("size", 22.0), ("width", 340.0)], &[("text", title), ("color", "text")]), "bold"),
            shape("text", &[("y", 28.0), ("size", 16.0), ("width", 340.0)], &[("text", artist), ("color", "secondary")]),
        ],
        vec![],
    );
    let arm = group(
        rise(PIVOT.0, PIVOT.1),
        vec![
            // its shadow, the weight behind the pivot, the tube, the head and its finger lift
            line(&[(5.0, 8.0), (5.0, ARM - 30.0)], 7.0, "#00000040"),
            shape("rect", &[("y", -46.0), ("w", 25.0), ("h", 38.0), ("corner", 5.0)], &[("color", "#c9cbd0"), ("color2", "#85878d")]),
            line(&[(0.0, -30.0), (0.0, ARM - 34.0)], 7.0, "#8f9197"),
            line(&[(-1.2, -30.0), (-1.2, ARM - 34.0)], 2.4, "#f4f5f7"),
            line(&[(8.0, ARM - 20.0), (19.0, ARM - 24.0)], 2.4, "#c9cbd0"),
            shape("rect", &[("y", ARM - 18.0), ("w", 17.0), ("h", 36.0), ("corner", 3.0)], &[("color", "#ececef"), ("color2", "#a9abb1")]),
            shape("circle", &[("r", 21.0)], &[("color", "#f4f5f7"), ("color2", "#8f9197")]),
            shape("ring", &[("r", 21.0), ("width", 1.2)], &[("color", "#00000055")]),
            shape("circle", &[("r", 8.0)], &[("color", "#55565b"), ("color2", "#2c2c2f")]),
        ],
        vec![("needle", obj(vec![("at", Value::Num(NEEDLE)), ("from", Value::Num(ARM_IN)), ("to", Value::Num(ARM_OUT))]))],
    );
    obj(vec![
        ("width", Value::Num(WIDTH)),
        ("height", Value::Num(HEIGHT)),
        ("play_at", Value::Num(MUSIC)),
        ("groups", Value::Arr(vec![deck, platter, record, jacket, names, arm])),
    ])
}

struct Vinyl;

impl Addon for Vinyl {
    fn info(&self) -> String {
        INFO.to_string()
    }

    fn handle(&mut self, message: &str) -> Option<String> {
        let m = json::parse(message)?;
        (m.str_of("type") == "album").then(|| obj(vec![("scene", scene(m.str_of("title"), m.str_of("artist")))]).to_string())
    }
}

export_addon!(|_host: Host| Vinyl);

#[cfg(test)]
mod tests {
    use super::*;

    /// How far the needle is from the platter's middle when the arm is turned by `degrees`.
    fn groove(degrees: f64) -> f64 {
        let a = degrees.to_radians();
        let needle = (PIVOT.0 - ARM * a.sin(), PIVOT.1 + ARM * a.cos());
        (needle.0 - PLATTER_X).hypot(needle.1 - MIDDLE)
    }

    #[test]
    fn the_needle_stands_on_the_record_from_its_first_groove_to_its_last() {
        assert!(groove(0.0) > 172.0, "at rest it is beside the platter: {}", groove(0.0));
        let (first, last) = (groove(ARM_IN), groove(ARM_OUT));
        assert!(first < RECORD - 3.0 && first > RECORD - 14.0, "{first}");
        assert!(last > LABEL + 6.0 && last < LABEL + 20.0, "{last}");
    }

    #[test]
    fn an_album_gets_a_scene_and_other_messages_nothing() {
        let mut v = Vinyl;
        assert!(v.handle(r#"{"type": "playback", "state": "playing"}"#).is_none());
        let answer = json::parse(&v.handle(r#"{"type": "album", "title": "Blue \"Tide\"", "artist": "Ann", "songs": []}"#).unwrap()).unwrap();
        assert!(answer.to_string().contains(r#"Blue \"Tide\""#));
        assert_eq!(answer.get("scene").and_then(|s| s.get("groups")).map(|g| g.as_array().len()), Some(6));
    }
}
