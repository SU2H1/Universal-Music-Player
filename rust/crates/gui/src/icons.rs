//! Vector icons of the player (2.0): drawn with the painter, never emoji or
//! rare Unicode symbols, which several Linux fonts cannot show.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Previous,
    Shuffle,
    Repeat,
    RepeatOne,
    RepeatStop,
    Heart,
    HeartFilled,
    Speaker,
    SpeakerMuted,
    Lyrics,
    /// two corners pointing outwards (Now Playing's Lyrics only, 2.3)
    Expand,
    UpNext,
    Equalizer,
    Clock,
    Person,
    Albums,
    Note,
    Genres,
    Gear,
    Check,
    Search,
    Back,
    ThumbDown,
    More,
    Folder,
    Playlist,
    Calendar,
    Composer,
    Chart,
    Library,
    People,
    ChevronUp,
    ChevronDown,
    Close,
    /// the Library page as tiles (2.3)
    Tiles,
    /// the Library page as a list (2.3)
    ListView,
    /// a custom tab: a funnel (2.3)
    Filter,
    /// the Moods page and its happy cards: a smiling face (2.4)
    Mood,
    /// the Sad and Intense cards: a frowning face (2.4)
    MoodSad,
    /// the tempo cards: a metronome (2.4)
    Tempo,
    /// For You: a four-pointed star and a small one (2.5)
    Sparkle,
    /// Watch Music Video: a screen with a play triangle in it (2.6, 1q)
    Video,
    /// Refresh on the Quality Check page: a circular arrow, clockwise (2.6, 1p)
    Refresh,
    /// the Song Map page: a map folded in three (2.9, item 11)
    Map,
    /// 2.10: a pushpin, leaning right (Pin to Top, and the mark of a pinned item)
    Pin,
    /// 2.11: four corners pointing outwards (the full-screen player)
    FullScreen,
    /// 2.41: a window with a small one filled in its corner (the mini player)
    MiniPlayer,
    /// 2.11: four corners pointing inwards (leave full screen)
    ExitFullScreen,
    /// 2.11: a plus (the rail's new playlist)
    Plus,
    /// 2.11: a microphone (the full-screen player's lyrics)
    Microphone,
    /// 2.13 (item 10): the Network page
    Network,
    /// 2.43: a phone (the Network page's Phones)
    Phone,
    /// 2.53: a computer (Play On a paired computer, and its library on the phone)
    Computer,
    /// 2.13 (item 10, batch 2): a speaker with waves going out (Play On a network player)
    PlayOn,
    /// 2.11: an "i" in a ring (Playback info)
    Info,
    /// 2.28: an open book (Audiobooks)
    Book,
    /// 2.28: piano keys (the Instrumental playlist)
    Keys,
    /// 2.28: a person in a ring (the profile button)
    Profile,
    /// 2.28: a house (the Mainstream top bar's Home)
    Home,
    /// 2.28: a window with a panel at its right (the Mainstream layout's Now Playing view)
    SidePanel,
    /// issue #13 item 9: three bars (a phone's ☰, which opens the side drawer)
    Menu,
    /// issue #13 item 9: a padlock, shut (the equalizer is locked) or open
    Lock,
    Unlock,
    /// APK 1.2: two bars a finger holds to move a row (the phone's Up Next)
    DragHandle,
    /// APK 1.2: a bin (a row of the phone's Up Next swiped away)
    Trash,
    /// APK 1.2: an arrow turning back over itself (turn the jacket back to its cover)
    Flip,
    /// APK 1.2: an arrow pointing up and left (put a recent search back into the search box)
    FillIn,
    /// 2.52: a fire (the Idle screen add-on)
    Flame,
}

fn heart_points(c: Pos2, s: f32) -> Vec<Pos2> {
    (0..48)
        .map(|i| {
            let t = i as f32 / 48.0 * std::f32::consts::TAU;
            let x = 16.0 * t.sin().powi(3);
            let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            pos2(c.x + x * s / 34.0, c.y - y * s / 34.0 - s * 0.04)
        })
        .collect()
}

/// The icons add-ons can name (2.52 for their entry in the sidebar and on the Library page, 2.56
/// also in their pictures; `docs/components.md`, "Icons").
const NAMED: [(&str, Icon); 59] = [
    ("play", Icon::Play),
    ("pause", Icon::Pause),
    ("next", Icon::Next),
    ("previous", Icon::Previous),
    ("shuffle", Icon::Shuffle),
    ("repeat", Icon::Repeat),
    ("repeat_one", Icon::RepeatOne),
    ("heart", Icon::Heart),
    ("heart_filled", Icon::HeartFilled),
    ("thumb_down", Icon::ThumbDown),
    ("speaker", Icon::Speaker),
    ("speaker_muted", Icon::SpeakerMuted),
    ("lyrics", Icon::Lyrics),
    ("up_next", Icon::UpNext),
    ("equalizer", Icon::Equalizer),
    ("clock", Icon::Clock),
    ("person", Icon::Person),
    ("people", Icon::People),
    ("albums", Icon::Albums),
    ("note", Icon::Note),
    ("genres", Icon::Genres),
    ("gear", Icon::Gear),
    ("check", Icon::Check),
    ("search", Icon::Search),
    ("back", Icon::Back),
    ("more", Icon::More),
    ("folder", Icon::Folder),
    ("playlist", Icon::Playlist),
    ("calendar", Icon::Calendar),
    ("composer", Icon::Composer),
    ("chart", Icon::Chart),
    ("library", Icon::Library),
    ("chevron_up", Icon::ChevronUp),
    ("chevron_down", Icon::ChevronDown),
    ("close", Icon::Close),
    ("tiles", Icon::Tiles),
    ("list_view", Icon::ListView),
    ("filter", Icon::Filter),
    ("mood", Icon::Mood),
    ("tempo", Icon::Tempo),
    ("sparkle", Icon::Sparkle),
    ("video", Icon::Video),
    ("refresh", Icon::Refresh),
    ("map", Icon::Map),
    ("pin", Icon::Pin),
    ("full_screen", Icon::FullScreen),
    ("exit_full_screen", Icon::ExitFullScreen),
    ("plus", Icon::Plus),
    ("microphone", Icon::Microphone),
    ("network", Icon::Network),
    ("phone", Icon::Phone),
    ("computer", Icon::Computer),
    ("info", Icon::Info),
    ("book", Icon::Book),
    ("home", Icon::Home),
    ("lock", Icon::Lock),
    ("unlock", Icon::Unlock),
    ("trash", Icon::Trash),
    ("flame", Icon::Flame),
];

pub fn named(name: &str) -> Option<Icon> {
    NAMED.iter().find(|n| n.0 == name).map(|n| n.1)
}

/// A polyline with round joins (egui's miter joins spike at sharp corners).
fn poly(p: &Painter, pts: &[Pos2], stroke: Stroke, closed: bool) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        p.line_segment([pts[i], pts[(i + 1) % n]], stroke);
    }
    let from = if closed { 0 } else { 1 };
    let to = if closed { n } else { n - 1 };
    for q in &pts[from..to] {
        p.circle_filled(*q, stroke.width / 2.0, stroke.color);
    }
}

fn arrow_head(p: &Painter, tip: Pos2, dir: Vec2, size: f32, color: Color32) {
    let d = dir.normalized();
    let n = vec2(-d.y, d.x);
    let a = tip - d * size + n * size * 0.6;
    let b = tip - d * size - n * size * 0.6;
    p.add(Shape::convex_polygon(vec![tip, a, b], color, Stroke::NONE));
}

/// Draw `icon` in `rect` (square works best).
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let w = (s * 0.09).max(1.3);
    let stroke = Stroke::new(w, color);
    match icon {
        Icon::Play => {
            let h = s * 0.42;
            p.add(Shape::convex_polygon(
                vec![pos2(c.x - h * 0.42, c.y - h * 0.5), pos2(c.x + h * 0.55, c.y), pos2(c.x - h * 0.42, c.y + h * 0.5)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Pause => {
            let h = s * 0.42;
            for dx in [-0.22f32, 0.22] {
                p.rect_filled(
                    Rect::from_center_size(pos2(c.x + dx * h * 1.2, c.y), vec2(h * 0.22, h)),
                    egui::CornerRadius::same(1),
                    color,
                );
            }
        }
        Icon::Next | Icon::Previous => {
            let h = s * 0.34;
            let dir = if icon == Icon::Next { 1.0 } else { -1.0 };
            for k in [0.0f32, 1.0] {
                let x0 = c.x + dir * (k * h * 0.8 - h * 0.8);
                p.add(Shape::convex_polygon(
                    vec![pos2(x0, c.y - h * 0.5), pos2(x0 + dir * h * 0.8, c.y), pos2(x0, c.y + h * 0.5)],
                    color,
                    Stroke::NONE,
                ));
            }
        }
        Icon::Shuffle => {
            let h = s * 0.32;
            let (l, r) = (c.x - h * 1.15, c.x + h * 0.75);
            let (t, b) = (c.y - h * 0.6, c.y + h * 0.6);
            poly(p, &[pos2(l, b), pos2(c.x - h * 0.55, b), pos2(c.x + h * 0.25, t), pos2(r, t)], stroke, false);
            poly(p, &[pos2(l, t), pos2(c.x - h * 0.55, t), pos2(c.x + h * 0.25, b), pos2(r, b)], stroke, false);
            arrow_head(p, pos2(r + h * 0.45, t), vec2(1.0, 0.0), h * 0.5, color);
            arrow_head(p, pos2(r + h * 0.45, b), vec2(1.0, 0.0), h * 0.5, color);
        }
        Icon::Repeat | Icon::RepeatOne | Icon::RepeatStop => {
            let h = s * 0.3;
            let r = Rect::from_center_size(c, vec2(h * 2.1, h * 1.35));
            poly(
                p,
                &[pos2(r.left(), r.bottom() - h * 0.35), pos2(r.left(), r.top() + h * 0.3), pos2(r.left() + h * 0.3, r.top()), pos2(r.right() - h * 0.55, r.top())],
                stroke,
                false,
            );
            poly(
                p,
                &[pos2(r.right(), r.top() + h * 0.35), pos2(r.right(), r.bottom() - h * 0.3), pos2(r.right() - h * 0.3, r.bottom()), pos2(r.left() + h * 0.55, r.bottom())],
                stroke,
                false,
            );
            arrow_head(p, pos2(r.right() - h * 0.05, r.top()), vec2(1.0, 0.0), h * 0.5, color);
            arrow_head(p, pos2(r.left() + h * 0.05, r.bottom()), vec2(-1.0, 0.0), h * 0.5, color);
            if icon == Icon::RepeatOne {
                let font = egui::FontId::new(s * 0.34, crate::look::bold());
                p.text(c, egui::Align2::CENTER_CENTER, "1", font, color);
            } else if icon == Icon::RepeatStop {
                p.rect_filled(Rect::from_center_size(c, Vec2::splat(h * 0.55)), 1.0, color);
            }
        }
        Icon::Heart | Icon::HeartFilled => {
            let pts = heart_points(c, s * 0.62);
            if icon == Icon::HeartFilled {
                // the heart is not convex: fill it as triangles from its middle
                let mid = pos2(c.x, c.y - s * 0.02);
                let mut mesh = egui::Mesh::default();
                mesh.colored_vertex(mid, color);
                for q in &pts {
                    mesh.colored_vertex(*q, color);
                }
                let n = pts.len() as u32;
                for i in 0..n {
                    mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
                }
                p.add(Shape::mesh(mesh));
            } else {
                poly(p, &pts, stroke, true);
            }
        }
        Icon::Speaker | Icon::SpeakerMuted => {
            let h = s * 0.3;
            let x0 = c.x - h * 0.9;
            p.add(Shape::convex_polygon(
                vec![
                    pos2(x0, c.y - h * 0.3),
                    pos2(x0 + h * 0.4, c.y - h * 0.3),
                    pos2(x0 + h * 0.95, c.y - h * 0.8),
                    pos2(x0 + h * 0.95, c.y + h * 0.8),
                    pos2(x0 + h * 0.4, c.y + h * 0.3),
                    pos2(x0, c.y + h * 0.3),
                ],
                color,
                Stroke::NONE,
            ));
            if icon == Icon::SpeakerMuted {
                let x = c.x + h * 0.55;
                let d = h * 0.38;
                p.line_segment([pos2(x - d, c.y - d), pos2(x + d, c.y + d)], stroke);
                p.line_segment([pos2(x - d, c.y + d), pos2(x + d, c.y - d)], stroke);
            } else {
                for (k, rr) in [(0usize, h * 0.55), (1, h * 0.95)] {
                    let _ = k;
                    let pts: Vec<Pos2> = (0..=12)
                        .map(|i| {
                            let a = -0.9 + 1.8 * i as f32 / 12.0;
                            pos2(c.x + h * 0.15 + rr * a.cos(), c.y + rr * a.sin())
                        })
                        .collect();
                    p.add(Shape::line(pts, stroke));
                }
            }
        }
        Icon::Lyrics => {
            let h = s * 0.32;
            let r = Rect::from_center_size(pos2(c.x, c.y - h * 0.1), vec2(h * 2.0, h * 1.5));
            p.rect_stroke(r, egui::CornerRadius::same((h * 0.4) as u8), stroke, egui::StrokeKind::Middle);
            p.add(Shape::convex_polygon(
                vec![pos2(r.left() + h * 0.4, r.bottom() - 1.0), pos2(r.left() + h * 0.9, r.bottom() - 1.0), pos2(r.left() + h * 0.3, r.bottom() + h * 0.5)],
                color,
                Stroke::NONE,
            ));
            for dx in [-0.3f32, 0.3] {
                p.circle_filled(pos2(r.center().x + dx * h, r.center().y), w * 0.9, color);
            }
        }
        Icon::Expand => {
            let (q, k) = (s * 0.32, s * 0.15);
            for d in [-1.0f32, 1.0] {
                let corner = pos2(c.x + d * q, c.y + d * q);
                poly(p, &[pos2(corner.x - d * k, corner.y), corner, pos2(corner.x, corner.y - d * k)], stroke, false);
                p.line_segment([corner, pos2(c.x + d * s * 0.08, c.y + d * s * 0.08)], stroke);
            }
        }
        Icon::UpNext => {
            let h = s * 0.3;
            for k in -1..=1 {
                let y = c.y + k as f32 * h * 0.6;
                p.circle_filled(pos2(c.x - h * 0.85, y), w * 0.8, color);
                p.line_segment([pos2(c.x - h * 0.45, y), pos2(c.x + h, y)], stroke);
            }
        }
        Icon::Equalizer => {
            let h = s * 0.32;
            for (k, knob) in [(-1.0f32, 0.35f32), (0.0, -0.4), (1.0, 0.1)] {
                let x = c.x + k * h * 0.7;
                p.line_segment([pos2(x, c.y - h), pos2(x, c.y + h)], stroke);
                p.circle_filled(pos2(x, c.y + knob * h), w * 1.6, color);
            }
        }
        Icon::Clock => {
            let h = s * 0.34;
            p.circle_stroke(c, h, stroke);
            p.line_segment([c, pos2(c.x, c.y - h * 0.6)], stroke);
            p.line_segment([c, pos2(c.x + h * 0.45, c.y + h * 0.2)], stroke);
        }
        Icon::Person => {
            let h = s * 0.34;
            p.circle_stroke(pos2(c.x, c.y - h * 0.35), h * 0.42, stroke);
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                    pos2(c.x + h * 0.85 * a.cos(), c.y + h + h * 0.75 * a.sin())
                })
                .collect();
            p.add(Shape::line(pts, stroke));
        }
        Icon::Albums => {
            let h = s * 0.32;
            let r = Rect::from_center_size(pos2(c.x - h * 0.1, c.y + h * 0.1), Vec2::splat(h * 1.6));
            p.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Middle);
            p.line_segment([pos2(r.left() + h * 0.3, r.top() - h * 0.3), pos2(r.right() + h * 0.3, r.top() - h * 0.3)], stroke);
            p.line_segment([pos2(r.right() + h * 0.3, r.top() - h * 0.3), pos2(r.right() + h * 0.3, r.bottom() - h * 0.3)], stroke);
        }
        Icon::Note => {
            let h = s * 0.34;
            let stem = pos2(c.x + h * 0.25, c.y - h);
            p.circle_filled(pos2(c.x - h * 0.15, c.y + h * 0.55), h * 0.38, color);
            p.line_segment([pos2(stem.x, c.y + h * 0.5), stem], stroke);
            p.add(Shape::line(vec![stem, pos2(stem.x + h * 0.55, stem.y + h * 0.25), pos2(stem.x + h * 0.55, stem.y + h * 0.6)], stroke));
        }
        Icon::Genres => {
            let h = s * 0.3;
            for (dx, dy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                p.rect_stroke(
                    Rect::from_center_size(pos2(c.x + dx * h * 0.5, c.y + dy * h * 0.5), Vec2::splat(h * 0.75)),
                    2.0,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
        }
        Icon::Gear => {
            let h = s * 0.3;
            for i in 0..8 {
                let a = i as f32 / 8.0 * std::f32::consts::TAU;
                let (cs, sn) = (a.cos(), a.sin());
                p.line_segment([pos2(c.x + cs * h * 0.7, c.y + sn * h * 0.7), pos2(c.x + cs * h * 1.05, c.y + sn * h * 1.05)], Stroke::new(w * 1.6, color));
            }
            p.circle_stroke(c, h * 0.72, stroke);
            p.circle_stroke(c, h * 0.3, stroke);
        }
        Icon::Check => {
            let h = s * 0.32;
            p.circle_stroke(c, h, stroke);
            p.add(Shape::line(vec![pos2(c.x - h * 0.45, c.y), pos2(c.x - h * 0.1, c.y + h * 0.35), pos2(c.x + h * 0.5, c.y - h * 0.35)], stroke));
        }
        Icon::Search => {
            let h = s * 0.3;
            p.circle_stroke(pos2(c.x - h * 0.2, c.y - h * 0.2), h * 0.6, stroke);
            p.line_segment([pos2(c.x + h * 0.25, c.y + h * 0.25), pos2(c.x + h * 0.8, c.y + h * 0.8)], stroke);
        }
        Icon::ThumbDown => {
            let h = s * 0.32;
            // the cuff at the top, the hand below it with the thumb pointing down
            let cuff = Rect::from_min_max(pos2(c.x - h * 0.95, c.y - h), pos2(c.x - h * 0.45, c.y + h * 0.15));
            p.rect_stroke(cuff, 1.0, stroke, egui::StrokeKind::Middle);
            poly(
                p,
                &[
                    pos2(c.x - h * 0.3, c.y - h),
                    pos2(c.x + h * 0.75, c.y - h),
                    pos2(c.x + h * 0.95, c.y - h * 0.1),
                    pos2(c.x + h * 0.85, c.y + h * 0.15),
                    pos2(c.x + h * 0.15, c.y + h * 0.15),
                    pos2(c.x + h * 0.3, c.y + h * 0.75),
                    pos2(c.x + h * 0.05, c.y + h * 1.0),
                    pos2(c.x - h * 0.3, c.y + h * 0.2),
                    pos2(c.x - h * 0.3, c.y - h),
                ],
                stroke,
                false,
            );
        }
        Icon::More => {
            for dx in [-1.0f32, 0.0, 1.0] {
                p.circle_filled(pos2(c.x + dx * s * 0.22, c.y), (s * 0.07).max(1.5), color);
            }
        }
        Icon::Folder => {
            let h = s * 0.32;
            let r = Rect::from_min_max(pos2(c.x - h, c.y - h * 0.55), pos2(c.x + h, c.y + h * 0.75));
            p.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Middle);
            poly(p, &[pos2(r.left(), r.top()), pos2(r.left(), r.top() - h * 0.3), pos2(c.x - h * 0.2, r.top() - h * 0.3), pos2(c.x, r.top())], stroke, false);
        }
        Icon::Playlist => {
            let h = s * 0.3;
            for k in 0..3 {
                let y = c.y - h * 0.8 + k as f32 * h * 0.55;
                p.line_segment([pos2(c.x - h, y), pos2(c.x + h * (if k == 2 { 0.1 } else { 0.6 }), y)], stroke);
            }
            p.circle_filled(pos2(c.x + h * 0.45, c.y + h * 0.75), h * 0.28, color);
            p.line_segment([pos2(c.x + h * 0.7, c.y + h * 0.75), pos2(c.x + h * 0.7, c.y - h * 0.05)], stroke);
            p.line_segment([pos2(c.x + h * 0.7, c.y - h * 0.05), pos2(c.x + h * 1.05, c.y + h * 0.1)], stroke);
        }
        Icon::Calendar => {
            let h = s * 0.32;
            let r = Rect::from_center_size(pos2(c.x, c.y + h * 0.1), vec2(h * 2.0, h * 1.7));
            p.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Middle);
            p.line_segment([pos2(r.left(), r.top() + h * 0.5), pos2(r.right(), r.top() + h * 0.5)], stroke);
            for dx in [-0.5f32, 0.5] {
                p.line_segment([pos2(c.x + dx * h, r.top() - h * 0.25), pos2(c.x + dx * h, r.top() + h * 0.2)], stroke);
            }
        }
        Icon::Composer => {
            // a pen nib
            let h = s * 0.34;
            poly(
                p,
                &[pos2(c.x, c.y + h), pos2(c.x - h * 0.55, c.y - h * 0.1), pos2(c.x - h * 0.3, c.y - h), pos2(c.x + h * 0.3, c.y - h), pos2(c.x + h * 0.55, c.y - h * 0.1)],
                stroke,
                true,
            );
            p.line_segment([pos2(c.x, c.y + h), pos2(c.x, c.y - h * 0.05)], stroke);
            p.circle_filled(pos2(c.x, c.y - h * 0.15), w * 0.9, color);
        }
        Icon::Chart => {
            let h = s * 0.34;
            for (k, hh) in [(-1.0f32, 0.8f32), (0.0, 1.6), (1.0, 1.15)] {
                let x = c.x + k * h * 0.7;
                p.rect_filled(Rect::from_min_max(pos2(x - h * 0.22, c.y + h - hh * h), pos2(x + h * 0.22, c.y + h)), 1.0, color);
            }
        }
        Icon::Library => {
            let h = s * 0.34;
            for k in 0..2 {
                let x = c.x - h * 0.85 + k as f32 * h * 0.55;
                p.line_segment([pos2(x, c.y - h), pos2(x, c.y + h)], Stroke::new(w * 1.3, color));
            }
            p.line_segment([pos2(c.x + h * 0.15, c.y - h * 0.9), pos2(c.x + h * 0.85, c.y + h)], Stroke::new(w * 1.3, color));
        }
        Icon::People => {
            let h = s * 0.3;
            for (dx, k) in [(-0.45f32, 0.85f32), (0.45, 1.0)] {
                let cx = c.x + dx * h;
                p.circle_stroke(pos2(cx, c.y - h * 0.4), h * 0.38 * k, stroke);
                let pts: Vec<Pos2> = (0..=12)
                    .map(|i| {
                        let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                        pos2(cx + h * 0.7 * k * a.cos(), c.y + h * 0.95 + h * 0.6 * k * a.sin())
                    })
                    .collect();
                p.add(Shape::line(pts, stroke));
            }
        }
        Icon::Back => {
            let h = s * 0.3;
            p.add(Shape::line(vec![pos2(c.x + h * 0.3, c.y - h * 0.7), pos2(c.x - h * 0.4, c.y), pos2(c.x + h * 0.3, c.y + h * 0.7)], stroke));
        }
        Icon::ChevronUp | Icon::ChevronDown => {
            let h = s * 0.3;
            let d = if icon == Icon::ChevronUp { -1.0 } else { 1.0 };
            poly(p, &[pos2(c.x - h * 0.75, c.y - d * h * 0.35), pos2(c.x, c.y + d * h * 0.4), pos2(c.x + h * 0.75, c.y - d * h * 0.35)], stroke, false);
        }
        Icon::Close => {
            let h = s * 0.22;
            p.line_segment([pos2(c.x - h, c.y - h), pos2(c.x + h, c.y + h)], stroke);
            p.line_segment([pos2(c.x - h, c.y + h), pos2(c.x + h, c.y - h)], stroke);
        }
        Icon::Tiles => {
            let (q, g) = (s * 0.38, s * 0.07);
            let radius = egui::CornerRadius::same((s * 0.07).round() as u8);
            for (x0, y0) in [(-q, -q), (g, -q), (-q, g), (g, g)] {
                p.rect_filled(Rect::from_min_size(pos2(c.x + x0, c.y + y0), Vec2::splat(q - g)), radius, color);
            }
        }
        Icon::ListView => {
            let q = s * 0.07;
            for dy in [-0.3f32, 0.0, 0.3] {
                let y = c.y + dy * s;
                p.rect_filled(Rect::from_min_max(pos2(c.x - 0.42 * s, y - q), pos2(c.x - 0.28 * s, y + q)), 0.0, color);
                p.line_segment([pos2(c.x - 0.14 * s, y), pos2(c.x + 0.42 * s, y)], stroke);
            }
        }
        Icon::Filter => {
            let pts = [
                pos2(c.x - 0.38 * s, c.y - 0.32 * s),
                pos2(c.x + 0.38 * s, c.y - 0.32 * s),
                pos2(c.x + 0.09 * s, c.y + 0.04 * s),
                pos2(c.x + 0.09 * s, c.y + 0.36 * s),
                pos2(c.x - 0.09 * s, c.y + 0.26 * s),
                pos2(c.x - 0.09 * s, c.y + 0.04 * s),
            ];
            poly(p, &pts, stroke, true);
        }
        Icon::Mood | Icon::MoodSad => {
            p.circle_stroke(c, s * 0.36, stroke);
            for dx in [-0.13f32, 0.13] {
                p.circle_filled(pos2(c.x + dx * s, c.y - 0.11 * s), s * 0.05, color);
            }
            // the mouth: an arc below the eyes, turned up (smiling) or down
            let sad = icon == Icon::MoodSad;
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (0.15 + 0.7 * i as f32 / 12.0);
                    let (x, y) = (c.x - 0.2 * s * a.cos(), 0.12 * s * a.sin());
                    if sad {
                        pos2(x, c.y + 0.2 * s - y)
                    } else {
                        pos2(x, c.y + 0.05 * s + y)
                    }
                })
                .collect();
            poly(p, &pts, stroke, false);
        }
        Icon::Sparkle => {
            for (x, y, r) in [(c.x - 0.08 * s, c.y + 0.06 * s, 0.4 * s), (c.x + 0.3 * s, c.y - 0.3 * s, 0.17 * s)] {
                let q = 0.28 * r;
                let inner = [pos2(x + q, y - q), pos2(x + q, y + q), pos2(x - q, y + q), pos2(x - q, y - q)];
                let tips = [pos2(x, y - r), pos2(x + r, y), pos2(x, y + r), pos2(x - r, y)];
                p.add(Shape::convex_polygon(inner.to_vec(), color, Stroke::NONE));
                for i in 0..4 {
                    // a point between two corners of the inner square
                    p.add(Shape::convex_polygon(vec![inner[(i + 3) % 4], tips[i], inner[i]], color, Stroke::NONE));
                }
            }
        }
        Icon::Tempo => {
            // a metronome: its body, the base and the pendulum
            let pts = [
                pos2(c.x - 0.14 * s, c.y - 0.42 * s),
                pos2(c.x + 0.14 * s, c.y - 0.42 * s),
                pos2(c.x + 0.32 * s, c.y + 0.4 * s),
                pos2(c.x - 0.32 * s, c.y + 0.4 * s),
            ];
            poly(p, &pts, stroke, true);
            p.line_segment([pos2(c.x - 0.24 * s, c.y + 0.16 * s), pos2(c.x + 0.24 * s, c.y + 0.16 * s)], stroke);
            p.line_segment([pos2(c.x, c.y + 0.16 * s), pos2(c.x + 0.3 * s, c.y - 0.36 * s)], stroke);
        }
        Icon::Video => {
            // a screen (rounded, wider than high) with a play triangle in its middle
            let r = Rect::from_center_size(c, vec2(0.8 * s, 0.6 * s));
            p.rect_stroke(r, egui::CornerRadius::same((0.1 * s).round() as u8), stroke, egui::StrokeKind::Middle);
            let h = 0.26 * s;
            p.add(Shape::convex_polygon(
                vec![pos2(c.x - h * 0.4, c.y - h * 0.5), pos2(c.x + h * 0.55, c.y), pos2(c.x - h * 0.4, c.y + h * 0.5)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Refresh => {
            // an arc open at the top right, its arrowhead at the top pointing on clockwise
            let r = s * 0.3;
            let (a0, a1) = (-0.12 * std::f32::consts::PI, 1.35 * std::f32::consts::PI);
            let at = |a: f32| pos2(c.x + r * a.cos(), c.y + r * a.sin());
            let pts: Vec<Pos2> = (0..=28).map(|i| at(a0 + (a1 - a0) * i as f32 / 28.0)).collect();
            poly(p, &pts, stroke, false);
            let dir = vec2(-a1.sin(), a1.cos()); // the clockwise tangent at the arc's end
            let head = s * 0.26;
            arrow_head(p, at(a1) + dir * head * 0.8, dir, head, color);
        }
        Icon::Map => {
            // three panels, folded: their tops and bottoms zigzag
            let (hw, hh) = (s * 0.36, s * 0.28);
            let xs = [c.x - hw, c.x - hw / 3.0, c.x + hw / 3.0, c.x + hw];
            let lift = |i: usize| if i % 2 == 1 { -s * 0.06 } else { 0.0 };
            let top: Vec<Pos2> = (0..4).map(|i| pos2(xs[i], c.y - hh + lift(i))).collect();
            let bottom: Vec<Pos2> = (0..4).rev().map(|i| pos2(xs[i], c.y + hh + lift(i))).collect();
            let outline: Vec<Pos2> = top.iter().chain(bottom.iter()).copied().collect();
            poly(p, &outline, stroke, true);
            for i in 1..3 {
                p.line_segment([top[i], pos2(xs[i], c.y + hh + lift(i))], stroke);
            }
        }
        Icon::Book => {
            // an open book: two pages meeting at the spine, their tops dipping to it
            let (hw, hh) = (s * 0.36, s * 0.26);
            let dip = s * 0.06;
            let spine_top = pos2(c.x, c.y - hh + dip);
            let spine_bottom = pos2(c.x, c.y + hh);
            for side in [-1.0f32, 1.0] {
                let outer_top = pos2(c.x + side * hw, c.y - hh);
                let outer_bottom = pos2(c.x + side * hw, c.y + hh - dip);
                poly(p, &[spine_top, outer_top, outer_bottom, spine_bottom], stroke, false);
                for k in 1..3 {
                    let t = k as f32 / 3.0;
                    let y = c.y - hh + dip + t * (hh * 1.2);
                    p.line_segment([pos2(c.x + side * hw * 0.25, y), pos2(c.x + side * hw * 0.75, y - dip * 0.5)], Stroke::new(w * 0.7, color));
                }
            }
            p.line_segment([spine_top, spine_bottom], stroke);
        }
        Icon::Keys => {
            // piano keys: four white keys in a frame and three black ones over their joins
            let r = Rect::from_center_size(c, vec2(s * 0.72, s * 0.52));
            p.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Middle);
            let kw = r.width() / 4.0;
            for i in 1..4 {
                let x = r.left() + kw * i as f32;
                p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(w * 0.8, color));
                p.rect_filled(Rect::from_min_max(pos2(x - kw * 0.28, r.top()), pos2(x + kw * 0.28, r.top() + r.height() * 0.58)), 1.0, color);
            }
        }
        Icon::Profile => {
            // a head and shoulders inside a ring
            p.circle_stroke(c, s * 0.4, stroke);
            p.circle_stroke(pos2(c.x, c.y - s * 0.1), s * 0.13, stroke);
            let shoulders: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let t = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                    pos2(c.x + t.cos() * s * 0.22, c.y + s * 0.3 + t.sin() * s * 0.16)
                })
                .collect();
            p.add(Shape::line(shoulders, stroke));
        }
        Icon::Home => {
            // a roof and a body with a door
            let (hw, top, eave, bottom) = (s * 0.3, c.y - s * 0.34, c.y - s * 0.04, c.y + s * 0.32);
            poly(p, &[pos2(c.x - hw - s * 0.08, eave + s * 0.02), pos2(c.x, top), pos2(c.x + hw + s * 0.08, eave + s * 0.02)], stroke, false);
            poly(p, &[pos2(c.x - hw, eave - s * 0.04), pos2(c.x - hw, bottom), pos2(c.x + hw, bottom), pos2(c.x + hw, eave - s * 0.04)], stroke, false);
            poly(p, &[pos2(c.x - s * 0.08, bottom), pos2(c.x - s * 0.08, c.y + s * 0.1), pos2(c.x + s * 0.08, c.y + s * 0.1), pos2(c.x + s * 0.08, bottom)], stroke, false);
        }
        Icon::Menu => {
            for dy in [-0.26f32, 0.0, 0.26] {
                let y = c.y + dy * s;
                p.line_segment([pos2(c.x - 0.36 * s, y), pos2(c.x + 0.36 * s, y)], stroke);
            }
        }
        Icon::DragHandle => {
            for dy in [-0.12f32, 0.12] {
                let y = c.y + dy * s;
                p.line_segment([pos2(c.x - 0.32 * s, y), pos2(c.x + 0.32 * s, y)], stroke);
            }
        }
        Icon::Trash => {
            // the lid with its handle, and the bin narrowing to its foot, with two slats
            let top = c.y - s * 0.22;
            p.line_segment([pos2(c.x - s * 0.32, top), pos2(c.x + s * 0.32, top)], stroke);
            p.line_segment([pos2(c.x - s * 0.1, top - s * 0.1), pos2(c.x + s * 0.1, top - s * 0.1)], stroke);
            p.line_segment([pos2(c.x - s * 0.1, top - s * 0.1), pos2(c.x - s * 0.1, top)], stroke);
            p.line_segment([pos2(c.x + s * 0.1, top - s * 0.1), pos2(c.x + s * 0.1, top)], stroke);
            let (bl, br, foot) = (pos2(c.x - s * 0.24, top), pos2(c.x + s * 0.24, top), c.y + s * 0.34);
            p.line_segment([bl, pos2(c.x - s * 0.19, foot)], stroke);
            p.line_segment([br, pos2(c.x + s * 0.19, foot)], stroke);
            p.line_segment([pos2(c.x - s * 0.19, foot), pos2(c.x + s * 0.19, foot)], stroke);
            for x in [-0.07f32, 0.07] {
                p.line_segment([pos2(c.x + x * s, top + s * 0.12), pos2(c.x + x * s, foot - s * 0.1)], stroke);
            }
        }
        Icon::Flip => {
            // a U-turn: up on the right, over the top and down on the left to the arrowhead
            let r = s * 0.2;
            let mid = pos2(c.x, c.y - s * 0.02);
            let pi = std::f32::consts::PI;
            let mut pts = vec![pos2(mid.x + r, c.y + s * 0.3)];
            pts.extend((0..=20).map(|i| {
                let a = -pi * i as f32 / 20.0;
                pos2(mid.x + r * a.cos(), mid.y + r * a.sin())
            }));
            pts.push(pos2(mid.x - r, c.y + s * 0.08));
            poly(p, &pts, stroke, false);
            let head = s * 0.2;
            arrow_head(p, pos2(mid.x - r, c.y + s * 0.08 + head * 0.9), vec2(0.0, 1.0), head, color);
        }
        Icon::FillIn => {
            // a line from the bottom right up to the top left, its head an open corner there
            let tip = pos2(c.x - s * 0.26, c.y - s * 0.26);
            p.line_segment([pos2(c.x + s * 0.26, c.y + s * 0.26), tip + vec2(s * 0.03, s * 0.03)], stroke);
            let arm = s * 0.3;
            poly(p, &[pos2(tip.x + arm, tip.y), tip, pos2(tip.x, tip.y + arm)], stroke, false);
        }
        Icon::Lock | Icon::Unlock => {
            // a padlock: its body, and the shackle over it (open: lifted, its right leg free)
            let body = Rect::from_center_size(pos2(c.x, c.y + s * 0.13), vec2(s * 0.54, s * 0.38));
            p.rect_filled(body, s * 0.06, color);
            let r = s * 0.16;
            let open = icon == Icon::Unlock;
            let base = body.top() - s * 0.06 - if open { s * 0.1 } else { 0.0 };
            let mut pts = vec![pos2(c.x - r, body.top())];
            for i in 0..=16 {
                let a = std::f32::consts::PI * i as f32 / 16.0;
                pts.push(pos2(c.x - r * a.cos(), base - r * a.sin()));
            }
            pts.push(pos2(c.x + r, if open { base + s * 0.05 } else { body.top() }));
            poly(p, &pts, Stroke::new(w * 1.2, color), false);
        }
        Icon::SidePanel => {
            // a window, its right third filled
            let r = Rect::from_center_size(c, vec2(s * 0.74, s * 0.58));
            p.rect_stroke(r, 3.0, stroke, egui::StrokeKind::Middle);
            let panel = Rect::from_min_max(pos2(r.right() - r.width() * 0.36, r.top()), r.max);
            p.rect_filled(panel, 2.0, color);
        }
        Icon::Pin => {
            // a pushpin seen from the side, leaning 45° to the right: a round head on top,
            // a short body, a collar, and the needle down to the bottom left
            let d = vec2(0.7071, -0.7071); // up the pin, towards the head
            let n = vec2(d.y.abs(), d.x.abs()); // across it
            let base = c - d * (s * 0.06);
            let head = base + d * (s * 0.26);
            p.circle_filled(head, s * 0.15, color);
            let body = [base + n * (s * 0.09), head + n * (s * 0.07), head - n * (s * 0.07), base - n * (s * 0.09)];
            p.add(Shape::convex_polygon(body.to_vec(), color, Stroke::NONE));
            p.line_segment([base + n * (s * 0.2), base - n * (s * 0.2)], Stroke::new(w * 1.2, color));
            p.line_segment([base, base - d * (s * 0.34)], stroke);
        }
        Icon::FullScreen | Icon::ExitFullScreen => {
            // a corner bracket at each corner: its point outwards, or (leave) inwards
            let (q, k) = (s * 0.3, s * 0.14);
            let inward = icon == Icon::ExitFullScreen;
            for (dx, dy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = if inward { pos2(c.x + dx * (q - k), c.y + dy * (q - k)) } else { pos2(c.x + dx * q, c.y + dy * q) };
                let (sx, sy) = if inward { (dx, dy) } else { (-dx, -dy) };
                poly(p, &[pos2(corner.x + sx * k, corner.y), corner, pos2(corner.x, corner.y + sy * k)], stroke, false);
            }
        }
        Icon::MiniPlayer => {
            let window = Rect::from_center_size(c, vec2(s * 0.66, s * 0.5));
            p.rect_stroke(window, s * 0.07, stroke, egui::StrokeKind::Middle);
            let small = Rect::from_min_max(pos2(c.x + s * 0.01, c.y + s * 0.02), pos2(window.right() - s * 0.07, window.bottom() - s * 0.07));
            p.rect_filled(small, s * 0.03, color);
        }
        Icon::Plus => {
            let h = s * 0.3;
            p.line_segment([pos2(c.x - h, c.y), pos2(c.x + h, c.y)], Stroke::new(w * 1.2, color));
            p.line_segment([pos2(c.x, c.y - h), pos2(c.x, c.y + h)], Stroke::new(w * 1.2, color));
        }
        Icon::Flame => {
            // from its tip down the right side, up the left one and into the notch
            let curves = [
                [(0.10, -0.20), (0.30, -0.08), (0.30, 0.14)],
                [(0.30, 0.31), (0.16, 0.42), (0.0, 0.42)],
                [(-0.17, 0.42), (-0.30, 0.30), (-0.30, 0.12)],
                [(-0.30, -0.02), (-0.22, -0.10), (-0.16, -0.18)],
                [(-0.14, -0.08), (-0.10, -0.03), (-0.05, -0.04)],
                [(0.03, -0.12), (-0.04, -0.28), (0.04, -0.42)],
            ];
            let (mut from, mut pts) = ((0.04, -0.42), vec![]);
            for [a, b, to] in curves {
                for i in 0..8 {
                    let (t, u) = (i as f32 / 8.0, 1.0 - i as f32 / 8.0);
                    let at = |f: f32, a: f32, b: f32, to: f32| u * u * u * f + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * to;
                    pts.push(pos2(c.x + s * at(from.0, a.0, b.0, to.0), c.y + s * at(from.1, a.1, b.1, to.1)));
                }
                from = to;
            }
            poly(p, &pts, stroke, true);
        }
        Icon::Microphone => {
            // a capsule head, the cradle under it, and the stand
            let head = Rect::from_center_size(pos2(c.x, c.y - s * 0.1), vec2(s * 0.22, s * 0.36));
            p.rect_stroke(head, egui::CornerRadius::same((s * 0.11) as u8), stroke, egui::StrokeKind::Middle);
            let r = s * 0.2;
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = std::f32::consts::PI * i as f32 / 12.0;
                    pos2(c.x - r * t.cos(), c.y - s * 0.02 + r * t.sin())
                })
                .collect();
            poly(p, &pts, stroke, false);
            p.line_segment([pos2(c.x, c.y + s * 0.18), pos2(c.x, c.y + s * 0.32)], stroke);
            p.line_segment([pos2(c.x - s * 0.12, c.y + s * 0.32), pos2(c.x + s * 0.12, c.y + s * 0.32)], stroke);
        }
        Icon::Network => {
            // three devices joined: one at the top, two below
            let (top, left, right) = (pos2(c.x, c.y - s * 0.24), pos2(c.x - s * 0.27, c.y + s * 0.2), pos2(c.x + s * 0.27, c.y + s * 0.2));
            p.line_segment([top, left], stroke);
            p.line_segment([top, right], stroke);
            p.line_segment([left, right], stroke);
            for q in [top, left, right] {
                p.circle_filled(q, s * 0.11, color);
            }
        }
        Icon::Phone => {
            // a phone standing up, with a line for its home bar
            let body = Rect::from_center_size(c, vec2(s * 0.46, s * 0.78));
            p.rect_stroke(body, s * 0.09, stroke, egui::StrokeKind::Middle);
            p.line_segment([pos2(c.x - s * 0.08, body.bottom() - s * 0.11), pos2(c.x + s * 0.08, body.bottom() - s * 0.11)], stroke);
        }
        Icon::Computer => {
            // a screen on its foot
            let screen = Rect::from_center_size(pos2(c.x, c.y - s * 0.07), vec2(s * 0.78, s * 0.5));
            p.rect_stroke(screen, s * 0.06, stroke, egui::StrokeKind::Middle);
            p.line_segment([pos2(c.x, screen.bottom()), pos2(c.x, screen.bottom() + s * 0.14)], stroke);
            p.line_segment([pos2(c.x - s * 0.17, screen.bottom() + s * 0.14), pos2(c.x + s * 0.17, screen.bottom() + s * 0.14)], stroke);
        }
        Icon::PlayOn => {
            // a speaker cabinet with its cone, and two waves going out to its right
            let body = Rect::from_center_size(pos2(c.x - s * 0.12, c.y), vec2(s * 0.34, s * 0.56));
            p.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Middle);
            p.circle_stroke(pos2(body.center().x, body.center().y + s * 0.07), s * 0.09, stroke);
            p.circle_filled(pos2(body.center().x, body.top() + s * 0.12), w * 0.8, color);
            for r in [s * 0.16, s * 0.3] {
                let o = pos2(body.right() + s * 0.02, c.y);
                let pts: Vec<Pos2> = (0..=10)
                    .map(|i| {
                        let a = -0.9 + 1.8 * i as f32 / 10.0;
                        pos2(o.x + r * a.cos(), o.y + r * a.sin())
                    })
                    .collect();
                poly(p, &pts, stroke, false);
            }
        }
        Icon::Info => {
            p.circle_stroke(c, s * 0.34, stroke);
            p.circle_filled(pos2(c.x, c.y - s * 0.15), w * 0.9, color);
            p.line_segment([pos2(c.x, c.y - s * 0.04), pos2(c.x, c.y + s * 0.18)], Stroke::new(w * 1.1, color));
        }
    }
}

/// The amber warning triangle with "!" (2.9, item 11: a genre with no exact match on the
/// genre map), centred on `c`, `size` pixels wide, ringed in `ring` so it stands out on covers.
pub fn paint_warning(p: &Painter, c: Pos2, size: f32, ring: Color32) {
    let h = size * 0.87;
    let pts = vec![pos2(c.x, c.y - h * 0.55), pos2(c.x + size * 0.5, c.y + h * 0.45), pos2(c.x - size * 0.5, c.y + h * 0.45)];
    p.add(Shape::convex_polygon(pts.clone(), Color32::from_rgb(0xf5, 0xb0, 0x16), Stroke::NONE));
    poly(p, &pts, Stroke::new((size * 0.09).max(1.2), ring), true);
    let ink = Color32::from_rgb(0x2b, 0x21, 0x0a);
    let w = (size * 0.11).max(1.4);
    p.line_segment([pos2(c.x, c.y - h * 0.22), pos2(c.x, c.y + h * 0.12)], Stroke::new(w, ink));
    p.circle_filled(pos2(c.x, c.y + h * 0.28), w * 0.6, ink);
}

/// How far left and right of its square's centre `icon` draws at `size` pixels (its ink,
/// strokes included), as (left, right) offsets.  Each icon keeps its own margin inside
/// its square (the Play triangle is narrow and sits right of the centre), so a button
/// that centres an icon and a text together measures the icon's ink (2.6, 1c).  The icon
/// is painted on a scratch layer that is emptied again, so nothing of it is shown.
pub fn ink_x(ctx: &egui::Context, icon: Icon, size: f32) -> (f32, f32) {
    let layer = egui::LayerId::new(egui::Order::Background, egui::Id::new("icon-ink-measure"));
    let painter = Painter::new(ctx.clone(), layer, Rect::EVERYTHING);
    paint(&painter, Rect::from_center_size(Pos2::ZERO, vec2(size, size)), icon, Color32::WHITE);
    let ink = ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let ink = list.all_entries().fold(Rect::NOTHING, |r, s| r.union(s.shape.visual_bounding_rect()));
        *list = Default::default();
        ink
    });
    if ink.is_finite() && ink.width() > 0.0 {
        (ink.left(), ink.right())
    } else {
        (-size / 2.0, size / 2.0)
    }
}

/// A round icon button; `active` draws it in the accent colour.
pub fn button(ui: &mut Ui, icon: Icon, size: f32, active: bool, enabled: bool, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), if enabled { Sense::click() } else { Sense::hover() });
    let pal = crate::look::current(ui.ctx());
    if enabled && resp.hovered() {
        ui.painter().circle_filled(rect.center(), size * 0.5, pal.hover);
    }
    let color = if !enabled {
        pal.disabled
    } else if active {
        pal.accent
    } else {
        pal.text
    };
    paint(ui.painter(), rect.shrink(size * 0.12), icon, color);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}
