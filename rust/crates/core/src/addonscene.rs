//! Scenes of add-ons (the user's ask of 2026-12-22: a record that comes out of its jacket and
//! plays on a turntable when an album is clicked; Rust desktop app).
//!
//! An add-on whose description says `"scene": true` is told when the user clicks an album (the
//! message `album`) and may answer with a **scene**: groups of simple shapes (the album's cover
//! among them) with key frames, which the player draws where the album's page stands
//! (`gui/addonscene.rs`). The add-on draws nothing itself, so a scene looks the same on every
//! system and can never hold up the window. `docs/components.md` ("Scenes") describes the format
//! for authors.
//!
//! This module reads and checks the scene (`Scene::parse()`: every number finite and within its
//! limits, at most `MAX_GROUPS` groups and `MAX_ITEMS` shapes) and works out where a group is at a
//! moment (`Group::at()`); it knows nothing of the window.

use crate::json::Value;

pub const MAX_GROUPS: usize = 32;
pub const MAX_ITEMS: usize = 256;
pub const MAX_KEYS: usize = 32;
pub const MAX_POINTS: usize = 64;
/// The longest animation, in seconds.
pub const MAX_SECONDS: f32 = 20.0;
/// The largest measure of a scene and of anything in it.
pub const MAX_SIZE: f32 = 4000.0;
/// The most rings one `rings` shape may have.
pub const MAX_RINGS: usize = 80;

/// A colour of a scene: one of the theme's, or its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Text,
    Secondary,
    Accent,
    Background,
    Rgba([u8; 4]),
}

/// One shape, its measures in the scene's own units; (0, 0) is its group's origin.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// `color` at the top, `color2` at the bottom
    Rect { w: f32, h: f32, corner: f32, color: Paint, color2: Paint },
    /// `color` in the middle, `color2` at the edge
    Circle { r: f32, color: Paint, color2: Paint },
    Ring { r: f32, width: f32, color: Paint },
    /// `count` thin rings from `inner` to `r` (a record's grooves)
    Rings { r: f32, inner: f32, count: usize, width: f32, color: Paint },
    /// light on a record: two opposite fans, `width` degrees wide, that fade out to their sides
    Sheen { r: f32, inner: f32, angle: f32, width: f32, color: Paint },
    Line { points: Vec<[f32; 2]>, width: f32, color: Paint },
    /// the album's cover: a square, or a disc when `round`
    Cover { size: f32, corner: f32, round: bool },
    /// one line of text, centred, cut off with … at `width`
    Text { text: String, size: f32, width: f32, bold: bool, color: Paint },
    /// a soft shadow of a rectangle, or of a disc when `round`
    Shadow { w: f32, h: f32, round: bool, blur: f32, alpha: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub x: f32,
    pub y: f32,
    /// it does not turn with its group's spin (the light on a turning record)
    pub still: bool,
    pub shape: Shape,
}

/// Where a group is at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// degrees, clockwise
    pub rotate: f32,
    pub alpha: f32,
}

/// A group turns while the album plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spin {
    pub rpm: f32,
    /// it turns from this second on, before the music starts too
    pub from: f32,
}

/// A group that follows the album as a tonearm does: from second `at` on it turns to `from`
/// degrees and moves on to `to` by the album's end, and it goes back when the album stops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Needle {
    pub at: f32,
    pub from: f32,
    pub to: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// (second, pose), in order; never empty
    pub keys: Vec<(f32, Pose)>,
    pub spin: Option<Spin>,
    pub needle: Option<Needle>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    /// the second at which the player starts the album (None: it does not)
    pub play_at: Option<f32>,
    pub groups: Vec<Group>,
}

/// Slow at both ends (`t` from 0 to 1).
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Group {
    /// Where the group is at second `t`.
    pub fn at(&self, t: f32) -> Pose {
        let first = self.keys[0];
        if t <= first.0 {
            return first.1;
        }
        for pair in self.keys.windows(2) {
            let ((t0, a), (t1, b)) = (pair[0], pair[1]);
            if t < t1 {
                let k = ease((t - t0) / (t1 - t0));
                let mix = |a: f32, b: f32| a + (b - a) * k;
                return Pose {
                    x: mix(a.x, b.x),
                    y: mix(a.y, b.y),
                    scale: mix(a.scale, b.scale),
                    rotate: mix(a.rotate, b.rotate),
                    alpha: mix(a.alpha, b.alpha),
                };
            }
        }
        self.keys[self.keys.len() - 1].1
    }
}

/// A number of `v`, within the limits (None: missing or not a number).
fn num(v: &Value, key: &str, lo: f32, hi: f32) -> Option<f32> {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).map(|n| (n as f32).clamp(lo, hi))
}

fn size(v: &Value, key: &str) -> Option<f32> {
    num(v, key, 0.0, MAX_SIZE)
}

fn paint(v: &Value, key: &str) -> Option<Paint> {
    let s = v.get(key).and_then(Value::as_str)?;
    match s {
        "text" => return Some(Paint::Text),
        "secondary" => return Some(Paint::Secondary),
        "accent" => return Some(Paint::Accent),
        "background" => return Some(Paint::Background),
        _ => {}
    }
    let hex = s.strip_prefix('#').filter(|h| h.is_ascii() && matches!(h.len(), 6 | 8))?;
    let byte = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    Some(Paint::Rgba([byte(0)?, byte(2)?, byte(4)?, if hex.len() == 8 { byte(6)? } else { 255 }]))
}

impl Item {
    fn parse(v: &Value) -> Option<Item> {
        let flag = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
        let color = paint(v, "color");
        let shape = match v.get("shape").and_then(Value::as_str)? {
            "rect" => Shape::Rect {
                w: size(v, "w")?,
                h: size(v, "h")?,
                corner: size(v, "corner").unwrap_or(0.0),
                color: color?,
                color2: paint(v, "color2").or(color)?,
            },
            "circle" => Shape::Circle { r: size(v, "r")?, color: color?, color2: paint(v, "color2").or(color)? },
            "ring" => Shape::Ring { r: size(v, "r")?, width: size(v, "width").unwrap_or(1.0), color: color? },
            "rings" => Shape::Rings {
                r: size(v, "r")?,
                inner: size(v, "inner").unwrap_or(0.0),
                count: num(v, "count", 1.0, MAX_RINGS as f32)? as usize,
                width: size(v, "width").unwrap_or(1.0),
                color: color?,
            },
            "sheen" => Shape::Sheen {
                r: size(v, "r")?,
                inner: size(v, "inner").unwrap_or(0.0),
                angle: num(v, "angle", -360.0, 360.0).unwrap_or(0.0),
                width: num(v, "width", 1.0, 180.0).unwrap_or(40.0),
                color: color?,
            },
            "line" => {
                let points = v.get("points").and_then(Value::as_array)?;
                if !(2..=MAX_POINTS).contains(&points.len()) {
                    return None;
                }
                let one = |p: &Value| {
                    let p = p.as_array().filter(|p| p.len() == 2)?;
                    let n = |i: usize| p[i].as_f64().filter(|n| n.is_finite()).map(|n| (n as f32).clamp(-MAX_SIZE, MAX_SIZE));
                    Some([n(0)?, n(1)?])
                };
                Shape::Line { points: points.iter().map(one).collect::<Option<_>>()?, width: size(v, "width").unwrap_or(1.0), color: color? }
            }
            "cover" => Shape::Cover { size: size(v, "size")?, corner: size(v, "corner").unwrap_or(0.0), round: flag("round") },
            "text" => Shape::Text {
                text: v.get("text").and_then(Value::as_str)?.chars().filter(|c| !c.is_control()).take(200).collect(),
                size: num(v, "size", 1.0, 200.0).unwrap_or(16.0),
                width: size(v, "width").unwrap_or(MAX_SIZE),
                bold: flag("bold"),
                color: color.unwrap_or(Paint::Text),
            },
            "shadow" => {
                let (r, w, h) = (size(v, "r"), size(v, "w"), size(v, "h"));
                Shape::Shadow {
                    w: r.map(|r| 2.0 * r).or(w)?,
                    h: r.map(|r| 2.0 * r).or(h)?,
                    round: r.is_some(),
                    blur: size(v, "blur").unwrap_or(20.0),
                    alpha: num(v, "alpha", 0.0, 1.0).unwrap_or(0.4),
                }
            }
            _ => return None,
        };
        let at = |key: &str| num(v, key, -MAX_SIZE, MAX_SIZE).unwrap_or(0.0);
        Some(Item { x: at("x"), y: at("y"), still: flag("still"), shape })
    }
}

impl Group {
    fn parse(v: &Value) -> Result<Group, String> {
        // a key keeps what it does not name from the key before it (the first: the defaults)
        let mut pose = Pose { x: 0.0, y: 0.0, scale: 1.0, rotate: 0.0, alpha: 1.0 };
        let step = |k: &Value, p: Pose| Pose {
            x: num(k, "x", -MAX_SIZE, MAX_SIZE).unwrap_or(p.x),
            y: num(k, "y", -MAX_SIZE, MAX_SIZE).unwrap_or(p.y),
            scale: num(k, "scale", 0.0, 10.0).unwrap_or(p.scale),
            rotate: num(k, "rotate", -3600.0, 3600.0).unwrap_or(p.rotate),
            alpha: num(k, "alpha", 0.0, 1.0).unwrap_or(p.alpha),
        };
        pose = step(v, pose);
        let mut keys: Vec<(f32, Pose)> = vec![];
        match v.get("keys") {
            None | Some(Value::Null) => keys.push((0.0, pose)),
            Some(Value::Array(list)) if (1..=MAX_KEYS).contains(&list.len()) => {
                for k in list {
                    let t = num(k, "t", 0.0, MAX_SECONDS).ok_or("a key has no time")?;
                    if keys.last().is_some_and(|(last, _)| t <= *last) {
                        return Err("its keys are not in the order of their times".into());
                    }
                    pose = step(k, pose);
                    keys.push((t, pose));
                }
            }
            _ => return Err(format!("the keys of a group must be a list of 1 to {MAX_KEYS}")),
        }
        let spin = v.get("spin").filter(|s| s.as_object().is_some()).map(|s| Spin {
            rpm: num(s, "rpm", -300.0, 300.0).unwrap_or(100.0 / 3.0),
            from: num(s, "from", 0.0, MAX_SECONDS).unwrap_or(0.0),
        });
        let needle = v.get("needle").filter(|s| s.as_object().is_some()).map(|s| {
            let from = num(s, "from", -360.0, 360.0).unwrap_or(0.0);
            Needle { at: num(s, "at", 0.0, MAX_SECONDS).unwrap_or(0.0), from, to: num(s, "to", -360.0, 360.0).unwrap_or(from) }
        });
        let items = v.get("items").and_then(Value::as_array).ok_or("a group has no items")?;
        if items.len() > MAX_ITEMS {
            return Err(format!("it has more than {MAX_ITEMS} shapes"));
        }
        let items = items
            .iter()
            .enumerate()
            .map(|(i, item)| Item::parse(item).ok_or_else(|| format!("shape {} of a group is not valid", i + 1)))
            .collect::<Result<_, String>>()?;
        Ok(Group { keys, spin, needle, items })
    }
}

impl Scene {
    /// The scene of an add-on's answer (Err: why it cannot be shown, for the log).
    pub fn parse(v: &Value) -> Result<Scene, String> {
        let side = |key: &str| num(v, key, 1.0, MAX_SIZE).ok_or_else(|| format!("it has no {key}"));
        let (width, height) = (side("width")?, side("height")?);
        let list = v.get("groups").and_then(Value::as_array).ok_or("it has no groups")?;
        if list.is_empty() || list.len() > MAX_GROUPS {
            return Err(format!("its groups must be a list of 1 to {MAX_GROUPS}"));
        }
        let groups = list.iter().map(Group::parse).collect::<Result<Vec<_>, _>>()?;
        if groups.iter().map(|g| g.items.len()).sum::<usize>() > MAX_ITEMS {
            return Err(format!("it has more than {MAX_ITEMS} shapes"));
        }
        Ok(Scene { width, height, play_at: num(v, "play_at", 0.0, MAX_SECONDS), groups })
    }

    /// The second at which everything has arrived.
    pub fn end(&self) -> f32 {
        let groups = self.groups.iter().flat_map(|g| {
            [g.keys[g.keys.len() - 1].0, g.spin.map_or(0.0, |s| s.from), g.needle.map_or(0.0, |n| n.at)]
        });
        groups.chain(self.play_at).fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    fn scene(text: &str) -> Result<Scene, String> {
        Scene::parse(&json::parse(text).unwrap())
    }

    #[test]
    fn a_group_moves_from_key_to_key() {
        let s = scene(
            r##"{"width": 100, "height": 50, "play_at": 3,
                "groups": [{"x": 5, "keys": [{"t": 1, "alpha": 0}, {"t": 2, "x": 15, "alpha": 1}],
                            "spin": {"from": 2.5}, "needle": {"at": 2, "from": 20, "to": 40},
                            "items": [{"shape": "circle", "r": 4, "color": "#10203040"}, {"shape": "cover", "size": 9, "round": true}]}]}"##,
        )
        .unwrap();
        let g = &s.groups[0];
        assert_eq!((g.at(0.0).x, g.at(0.0).alpha), (5.0, 0.0), "before its first key");
        assert_eq!((g.at(1.5).x, g.at(1.5).alpha), (10.0, 0.5), "half way");
        assert_eq!((g.at(9.0).x, g.at(9.0).alpha), (15.0, 1.0), "after its last key");
        assert_eq!(g.items[0].shape, Shape::Circle { r: 4.0, color: Paint::Rgba([16, 32, 48, 64]), color2: Paint::Rgba([16, 32, 48, 64]) });
        assert_eq!(g.needle, Some(Needle { at: 2.0, from: 20.0, to: 40.0 }));
        assert_eq!(s.end(), 3.0);
    }

    #[test]
    fn a_wrong_scene_is_refused_and_its_numbers_kept_in_their_limits() {
        for wrong in [
            r#"{}"#,
            r#"{"width": 10, "height": 10, "groups": []}"#,
            r#"{"width": 10, "height": 10, "groups": [{}]}"#,
            r#"{"width": 10, "height": 10, "groups": [{"items": [{"shape": "circle", "r": 1}]}]}"#,
            r#"{"width": 10, "height": 10, "groups": [{"items": [{"shape": "circle", "r": 1, "color": "red"}]}]}"#,
            r#"{"width": 10, "height": 10, "groups": [{"items": [{"shape": "dragon"}]}]}"#,
            r#"{"width": 10, "height": 10, "groups": [{"items": [], "keys": [{"t": 2}, {"t": 1}]}]}"#,
            r##"{"width": 10, "height": 10, "groups": [{"items": [{"shape": "line", "points": [[1, 2], [3]], "color": "#000000"}]}]}"##,
        ] {
            assert!(scene(wrong).is_err(), "{wrong}");
        }
        let s = scene(r#"{"width": 1e30, "height": 10, "play_at": 1e9, "groups": [{"items": [{"shape": "rings", "r": -4, "count": 1e9, "color": "text"}]}]}"#).unwrap();
        assert_eq!((s.width, s.play_at), (MAX_SIZE, Some(MAX_SECONDS)));
        assert_eq!(s.groups[0].items[0].shape, Shape::Rings { r: 0.0, inner: 0.0, count: MAX_RINGS, width: 1.0, color: Paint::Text });
    }
}
