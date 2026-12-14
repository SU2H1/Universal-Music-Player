//! APK 1.2 (issue #96, the user's asks of 2026-12-14): Up Next on a phone held upright is a page
//! of its own under the full-screen player, as if the two were one long page: the Queue button
//! scrolls down to it, the player going up off the screen while the queue comes up from the foot
//! ("Queue button should redirect to downwards and show queue list", "When queue button is
//! pressed, there should be animation where the display likes it hidden down there"), and the
//! button pointing up at its top ("it scrolls up automatically back to jacket"), Android's back
//! gesture, pulling its top down or swiping it to the right (as Back) go back up to the player. Under its top, the song playing and where it plays from, then the songs
//! to come, each with its cover, title and artist and a handle (two bars) at its right:
//!
//! - a tap plays the song now;
//! - a swipe from right to left takes the song out ("Instead of pressing x, swiping to right to
//!   left should remove song from queue"): the row follows the finger over a red band with a
//!   bin, ticks once it is far enough (`REMOVE_AT`, or thrown), and goes back otherwise;
//! - holding the row (`HOLD_S`) or dragging its handle lifts it; it then follows the finger, the
//!   others make room, every new place gives a tick and the drop a confirmation ("provide haptic
//!   feedback when" a song "is reordered", `phone::haptic()`).
//!
//! The rows take taps only, so a finger going up or down scrolls the list; while a row is lifted
//! or swiped the list does not scroll. Held sideways, Up Next stays in the player's side square.

use std::time::Instant;

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Order, Pos2, Rect, Sense, Stroke, Vec2};
use realhires::i18n::tr_name;
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::phone::{haptic, Haptic, DRAG_DECIDE, FLICK, SWIPE, TOP_BAR};
use crate::player::Player;

/// A song's row, in points.
pub const ROW_H: f32 = 64.0;
/// The handle at a row's right, in points.
const HANDLE_W: f32 = 52.0;
/// How long a finger holds a row before it is lifted (seconds).
pub const HOLD_S: f64 = 0.35;
/// How far a row is swiped (a share of its width) before letting go takes it out.
pub const REMOVE_AT: f32 = 0.35;
/// How long the page takes to come up or go down (ms).
const SLIDE_MS: f32 = 300.0;
/// The most songs listed (the rest is counted under them).
const MOST: usize = 100;
/// The band behind a row being swiped away.
const REMOVE_RED: Color32 = Color32::from_rgb(0xD9, 0x3A, 0x3A);

/// What a finger on the page does, once it has moved far enough to tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// a row going to the left, to be taken out
    Remove,
    /// the page going to the right (as Back)
    Close,
    /// the page's top pulled down
    Down,
    /// a row lifted, to be moved
    Lift,
    /// up and down: the list's own (it scrolls)
    Scroll,
}

#[derive(Clone, Copy, Debug)]
struct Touch {
    /// the row under the finger when it came down, and whether it was on its handle
    row: Option<usize>,
    handle: bool,
    /// on the page's top (⌄, the title, Clear)
    top: bool,
    origin: Pos2,
    /// egui's time when the finger came down
    since: f64,
    way: Option<Way>,
    /// a swiped row is far enough that letting go takes it out (its tick was given)
    armed: bool,
}

#[derive(Clone, Copy, Debug)]
struct Lift {
    src: usize,
    /// the place it would be dropped at now
    slot: usize,
    /// the finger's height over the row's top when it was lifted
    grab: f32,
}

/// The phone's Up Next page (kept in `Phone::queue`).
#[derive(Default)]
pub struct QueueUi {
    was_open: bool,
    /// the pass it was last drawn in (a page that was not on screen in the last frame does not
    /// slide down: the player was left meanwhile)
    last_pass: u64,
    /// its slide up or down: when it began and whether it opens
    slide: Option<(Instant, bool)>,
    touch: Option<Touch>,
    lift: Option<Lift>,
    /// how far the swiped row and the page are moved by the finger
    row_dx: f32,
    page: Vec2,
    /// a swiped row or the page going back into place: when, the row (None: the page), from where
    settle: Option<(Instant, Option<usize>, Vec2)>,
    /// where the list's first row was last drawn, the list's visible part (None before it was
    /// drawn), and its number of rows
    list_top: f32,
    list_clip: Option<Rect>,
    count: usize,
    /// a finger ended a swipe, a lift or a pull in this frame (its rows take no tap then)
    ended: bool,
    /// tests: the rows drawn last (their index, the row, its handle), and the top's parts
    /// ("close", "title", "clear") and the page itself ("page")
    pub rows: Vec<(usize, Rect, Rect)>,
    pub hits: Vec<(&'static str, Rect)>,
}

impl QueueUi {
    pub fn hit(&self, key: &str) -> Option<Rect> {
        self.hits.iter().find(|(k, _)| *k == key).map(|(_, r)| *r)
    }

    /// The row a point is on (from the last frame), and whether it is on its handle.
    fn row_at(&self, at: Pos2) -> Option<(usize, bool)> {
        if !self.list_clip.is_some_and(|c| c.contains(at)) {
            return None;
        }
        self.rows.iter().find(|(_, r, _)| r.contains(at)).map(|(i, _, h)| (*i, h.contains(at)))
    }

    /// The place a lifted row would drop at, its top at `top`.
    fn slot_at(&self, top: f32) -> usize {
        let n = self.count.max(1);
        (((top + ROW_H / 2.0 - self.list_top) / ROW_H).floor().max(0.0) as usize).min(n - 1)
    }
}

/// What happened on the page in this frame, for `Player::phone_queue()`.
enum Done {
    Play(usize),
    Remove(usize),
    Move(usize, usize),
    Clear,
    Close,
}

impl Player {
    /// The phone's Up Next page over the full-screen player: drawn while `open`, and while it
    /// goes down after it was closed. Returns true when it was closed on the page itself (⌄, a
    /// swipe to the right, its top pulled down); the player's Back closes it as before.
    pub(crate) fn phone_queue(&mut self, ctx: &egui::Context, pal: &Palette, open: bool) -> bool {
        let screen = ctx.viewport_rect();
        let safe = ctx.content_rect();
        let anim = crate::phoneanim::on();
        let pass = ctx.cumulative_pass_nr();
        // ---- its slide up when it opens, down when it is closed
        let q = &mut self.phone.queue;
        if open != q.was_open {
            let shown = q.last_pass + 1 >= pass;
            q.was_open = open;
            q.slide = (anim && (open || shown)).then(|| (Instant::now(), open));
            if open {
                *q = QueueUi { was_open: true, slide: q.slide, ..Default::default() };
            }
        }
        let mut hidden = 0.0;
        if let Some((since, opens)) = q.slide {
            let t = since.elapsed().as_secs_f32() * 1000.0 / SLIDE_MS;
            if t >= 1.0 || opens != open {
                q.slide = None;
            } else {
                ctx.request_repaint();
                let e = crate::phoneanim::ease_out(t);
                hidden = if opens { 1.0 - e } else { e };
            }
        }
        if !open && q.slide.is_none() {
            q.touch = None;
            q.lift = None;
            return false;
        }
        let dialog = self.confirm.is_some() || self.name_dialog.is_some();
        let live = open && !dialog;
        let layer = egui::LayerId::new(Order::Middle, egui::Id::unique("phone-up-next"));
        self.phone.queue.last_pass = pass;
        let mut done: Option<Done> = None;
        if live {
            done = self.queue_touch(ctx, layer.id);
        } else {
            self.phone.queue.touch = None;
            self.phone.queue.lift = None;
        }
        // ---- a swiped row or the page going back into place
        let q = &mut self.phone.queue;
        if let Some((since, row, from)) = q.settle {
            let t = since.elapsed().as_secs_f32() * 1000.0 / crate::phone::SETTLE_MS;
            if t >= 1.0 {
                q.settle = None;
            } else {
                ctx.request_repaint();
                let left = from * (1.0 - crate::phoneanim::ease_out(t));
                match row {
                    Some(_) => q.row_dx = left.x,
                    None => q.page = left,
                }
            }
        }
        let shift = q.page + vec2(0.0, hidden * screen.height());
        // APK 1.2 (the user's asks of 2026-12-14: "When queue button is pressed, there should
        // be animation where the display likes it hidden down there", "There should be a button
        // pointing up an when pressed it scrolls up automatically back to jacket"): the queue
        // lies under the player like one long page, so the player moves up off the screen as the
        // queue comes up, and comes down from above as the queue goes down (pulled by its top,
        // or with the button pointing up); `Player::ui()` puts the player back in place each frame
        let player_dy = if q.slide.is_some() {
            -(1.0 - hidden) * screen.height()
        } else if q.page.y > 0.0 {
            q.page.y - screen.height()
        } else {
            0.0
        };
        if player_dy != 0.0 {
            ctx.set_transform_layer(egui::LayerId::background(), egui::emath::TSTransform::from_translation(vec2(0.0, player_dy)));
        }
        let settling_row = q.settle.and_then(|(_, r, _)| r);
        let swiped_row = match q.touch {
            Some(Touch { row: Some(r), way: Some(Way::Remove), .. }) => Some(r),
            _ => settling_row,
        };
        let row_dx = q.row_dx;
        let lift = q.lift;
        let shown = egui::Area::new(layer.id)
            .order(Order::Middle)
            .fixed_pos(screen.min)
            .constrain(false)
            .interactable(live)
            .show(ctx, |ui| {
                let p = crate::phone::painter_in(ui, screen);
                p.rect_filled(screen, 0.0, pal.bg);
                let mut hits: Vec<(&'static str, Rect)> = vec![("page", screen)];
                // ---- the top: ⌄, Up Next, Clear
                let top = Rect::from_min_size(pos2(safe.left(), safe.top()), vec2(safe.width(), TOP_BAR));
                let close = Rect::from_min_size(pos2(top.left() + 8.0, top.top() + 6.0), vec2(40.0, 40.0));
                hits.push(("close", close));
                if crate::fullscreen::icon_at(ui, close, Icon::ChevronUp, false, true, tr!("Back to the player"), "queue-close").clicked() {
                    done = Some(Done::Close);
                }
                let title = p.text(pos2(close.right() + 8.0, top.center().y), Align2::LEFT_CENTER, tr!("Up Next"), look::title(22.0), pal.text);
                hits.push(("title", title));
                let any = self.queue.as_ref().is_some_and(|q| q.upcoming_count() > 0);
                let clear_text = p.layout_no_wrap(tr!("Clear").to_string(), look::text(15.0), pal.text);
                let clear = Rect::from_min_size(pos2(top.right() - 16.0 - clear_text.size().x - 16.0, top.top() + 8.0), vec2(clear_text.size().x + 16.0, 36.0));
                hits.push(("clear", clear));
                let c = ui.interact(clear, ui.scope_id().with("queue-clear"), if any { Sense::click() } else { Sense::hover() });
                if any && c.hovered() {
                    p.rect_filled(clear, CornerRadius::same(18), pal.hover);
                }
                p.galley(clear.center() - clear_text.size() / 2.0, clear_text, if any { pal.text } else { pal.disabled });
                if any && c.clicked() {
                    done = Some(Done::Clear);
                }
                // ---- the song playing, and where it plays from
                let mut y = top.bottom() + 4.0;
                let now = self.now.as_ref().map(|n| n.path.clone());
                if let Some(path) = &now {
                    let row = Rect::from_min_size(pos2(safe.left() + 16.0, y), vec2(safe.width() - 32.0, ROW_H));
                    self.queue_song(ui, &p, pal, row, path, true);
                    y = row.bottom();
                }
                if !self.queue_name.is_empty() {
                    let from = tr!("Playing from {name}", name = crate::player::shown_queue_name(&self.queue_name));
                    let g = crate::pages::elided(ui, &from, look::text(13.0), pal.secondary, safe.width() - 32.0);
                    p.galley(pos2(safe.left() + 16.0, y + 2.0), g, pal.secondary);
                    y += 22.0;
                }
                y += 6.0;
                p.line_segment([pos2(safe.left() + 16.0, y), pos2(safe.right() - 16.0, y)], Stroke::new(1.0, pal.separator));
                y += 6.0;
                // ---- the songs to come
                let upcoming: Vec<String> = self.queue.as_ref().map(|q| q.up_next(MOST)).unwrap_or_default();
                let total = self.queue.as_ref().map_or(0, |q| q.upcoming_count());
                let list = Rect::from_min_max(pos2(safe.left(), y), pos2(safe.right(), safe.bottom()));
                let busy = matches!(self.phone.queue.touch.and_then(|t| t.way), Some(Way::Remove | Way::Lift | Way::Close | Way::Down));
                let mut rows: Vec<(usize, Rect, Rect)> = Vec::with_capacity(upcoming.len());
                let mut first_top = list.top();
                let mut lifted_at: Option<(usize, Rect)> = None;
                ui.scope_builder(egui::UiBuilder::new().max_rect(list).id_salt("phone-queue-list"), |ui| {
                    if self.queue.is_none() {
                        ui.add_space(12.0);
                        ui.label(egui::RichText::new(tr!("Nothing is queued.")).color(pal.secondary));
                        return;
                    }
                    if upcoming.is_empty() {
                        ui.add_space(12.0);
                        ui.label(egui::RichText::new(tr!("Nothing comes after this song.")).color(pal.secondary));
                        return;
                    }
                    let source = egui::containers::scroll_area::ScrollSource {
                        drag: if busy { egui::containers::scroll_area::DragScroll::Never } else { egui::containers::scroll_area::DragScroll::OnTouch },
                        ..Default::default()
                    };
                    egui::ScrollArea::vertical().id_salt("phone-queue-rows").auto_shrink([false, false]).scroll_source(source).show(ui, |ui| {
                        let w = ui.available_width();
                        let (all, _) = ui.allocate_exact_size(vec2(w, ROW_H * upcoming.len() as f32 + 24.0), Sense::hover());
                        first_top = all.top();
                        let clip = ui.clip_rect();
                        for (i, path) in upcoming.iter().enumerate() {
                            // where the row stands: lifted rows let the others make room
                            let place = match lift {
                                Some(l) if i == l.src => {
                                    lifted_at = Some((i, Rect::from_min_size(pos2(all.left(), all.top() + i as f32 * ROW_H), vec2(w, ROW_H))));
                                    continue;
                                }
                                Some(l) if l.src < i && i <= l.slot => i - 1,
                                Some(l) if l.slot <= i && i < l.src => i + 1,
                                _ => i,
                            };
                            let rect = Rect::from_min_size(pos2(all.left(), all.top() + place as f32 * ROW_H), vec2(w, ROW_H));
                            let handle = Rect::from_min_max(pos2(rect.right() - HANDLE_W, rect.top()), rect.max);
                            rows.push((i, rect, handle));
                            if !rect.intersects(clip) {
                                continue;
                            }
                            let resp = ui.interact(rect, crate::upnext::row_id("phone", i), Sense::click());
                            let dx = if swiped_row == Some(i) { row_dx } else { 0.0 };
                            let painter = ui.painter_at(rect.intersect(clip));
                            if dx < 0.0 {
                                // the red band with the bin, uncovered as the row goes left
                                painter.rect_filled(rect, CornerRadius::ZERO, REMOVE_RED);
                                let far = -dx >= rect.width() * REMOVE_AT;
                                let bin = Rect::from_center_size(pos2(rect.right() - 36.0, rect.center().y), vec2(28.0, 28.0));
                                icons::paint(&painter, bin, Icon::Trash, Color32::WHITE);
                                if far || -dx > 120.0 {
                                    painter.text(pos2(bin.left() - 8.0, rect.center().y), Align2::RIGHT_CENTER, tr!("Remove"), look::title(15.0), Color32::WHITE);
                                }
                            }
                            let face = rect.translate(vec2(dx, 0.0));
                            if dx < 0.0 || resp.is_pointer_button_down_on() {
                                painter.rect_filled(face, CornerRadius::ZERO, if dx < 0.0 { pal.bg } else { pal.row_hover });
                            }
                            let inner = Rect::from_min_max(pos2(face.left() + 16.0, face.top()), pos2(face.right() - HANDLE_W, face.bottom()));
                            self.queue_song(ui, &painter, pal, inner, path, false);
                            icons::paint(&painter, Rect::from_center_size(pos2(face.right() - HANDLE_W / 2.0, face.center().y), vec2(24.0, 24.0)), Icon::DragHandle, pal.secondary);
                            if resp.clicked() && !self.phone.queue.ended && done.is_none() {
                                done = Some(Done::Play(i));
                            }
                        }
                        if total > upcoming.len() {
                            let at = pos2(all.left() + 16.0, all.top() + upcoming.len() as f32 * ROW_H + 4.0);
                            ui.painter().text(at, Align2::LEFT_TOP, tr!("and {n} more", n = total - upcoming.len()), look::text(13.0), pal.secondary);
                        }
                        // near the top or the foot a lifted row scrolls the list along
                        if let (Some(_), Some(at)) = (lift, ui.input(|i| i.pointer.latest_pos())) {
                            if at.y < clip.top() + ROW_H * 0.5 {
                                ui.scroll_with_delta_animation(vec2(0.0, 6.0), egui::style::ScrollAnimation::none());
                                ui.ctx().request_repaint();
                            } else if at.y > clip.bottom() - ROW_H * 0.5 {
                                ui.scroll_with_delta_animation(vec2(0.0, -6.0), egui::style::ScrollAnimation::none());
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                });
                // ---- the lifted row, over the others under the finger, with a shadow
                if let (Some((i, rect)), Some(l), Some(at)) = (lifted_at, lift, ui.input(|i| i.pointer.latest_pos())) {
                    let face = Rect::from_min_size(pos2(rect.left(), at.y - l.grab), rect.size());
                    let over = ui.ctx().layer_painter(egui::LayerId::new(Order::Foreground, egui::Id::unique("phone-up-next-lifted")));
                    over.rect_filled(face.translate(vec2(0.0, 4.0)).expand(2.0), CornerRadius::same(10), Color32::from_black_alpha(70));
                    over.rect_filled(face, CornerRadius::same(10), look::mix(pal.bg, pal.text, 0.08));
                    let path = upcoming[i].clone();
                    let inner = Rect::from_min_max(pos2(face.left() + 16.0, face.top()), pos2(face.right() - HANDLE_W, face.bottom()));
                    self.queue_song(ui, &over, pal, inner, &path, false);
                    icons::paint(&over, Rect::from_center_size(pos2(face.right() - HANDLE_W / 2.0, face.center().y), vec2(24.0, 24.0)), Icon::DragHandle, pal.accent);
                    rows.push((i, face, Rect::from_min_max(pos2(face.right() - HANDLE_W, face.top()), face.max)));
                }
                let q = &mut self.phone.queue;
                q.rows = rows;
                q.hits = hits;
                q.list_top = first_top;
                q.list_clip = Some(list);
                q.count = upcoming.len();
            });
        ctx.set_transform_layer(shown.response.layer_id, egui::emath::TSTransform::from_translation(shift));
        self.phone.queue.ended = false;
        match done {
            Some(Done::Play(i)) => self.jump_up_next(i),
            Some(Done::Remove(i)) => self.remove_from_up_next(i),
            Some(Done::Move(src, dst)) => self.move_in_up_next(src, dst),
            Some(Done::Clear) => self.ask_clear_up_next(),
            Some(Done::Close) => return true,
            None => {}
        }
        false
    }

    /// A song of the page: its cover, title and artist in `rect` (the one playing in the accent
    /// colour).
    fn queue_song(&mut self, ui: &egui::Ui, p: &egui::Painter, pal: &Palette, rect: Rect, path: &str, playing: bool) {
        let side = ROW_H - 16.0;
        let cover = Rect::from_min_size(pos2(rect.left(), rect.center().y - side / 2.0), vec2(side, side));
        let t = self.lib.track(path).cloned();
        let album = t.as_ref().and_then(|t| self.lib.album_index.get(&t.song().album_key()).copied());
        let tex = album.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
        let album_name = t.as_ref().map(|t| t.display_album()).unwrap_or_default();
        crate::player::cover(p, cover, tex.as_ref(), &album_name, 6);
        let left = cover.right() + 12.0;
        let room = (rect.right() - left - 8.0).max(20.0);
        let title = t.as_ref().map(|t| t.display_title()).unwrap_or_else(|| realhires::paths::file_name(path));
        let artist = t.as_ref().map(|t| tr_name(&t.display_artist()).to_string()).unwrap_or_default();
        let g = crate::pages::elided(ui, &title, look::title(15.0), if playing { pal.accent } else { pal.text }, room);
        p.galley(pos2(left, rect.center().y - 19.0), g, pal.text);
        let g = crate::pages::elided(ui, &artist, look::text(13.0), pal.secondary, room);
        p.galley(pos2(left, rect.center().y + 3.0), g, pal.secondary);
    }

    /// A finger on the page in this frame: what it does with a row or the page, and what that
    /// comes to when it is lifted.
    fn queue_touch(&mut self, ctx: &egui::Context, layer: egui::Id) -> Option<Done> {
        let (origin, at, down, vel, time, since) = ctx.input(|i| {
            (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.velocity(), i.time, i.pointer.press_start_time())
        });
        let width = ctx.content_rect().width().max(1.0);
        let height = ctx.viewport_rect().height().max(1.0);
        let q = &mut self.phone.queue;
        if down {
            let (Some(o), Some(p)) = (origin, at) else { return None };
            if q.touch.is_none() {
                // only a finger that came down on the page itself (not on a menu over it)
                if ctx.layer_id_at(o).is_some_and(|l| l.id != layer) {
                    return None;
                }
                let (row, handle) = match q.row_at(o) {
                    Some((r, h)) => (Some(r), h),
                    None => (None, false),
                };
                let top = q.list_clip.is_some_and(|c| o.y < c.top());
                q.touch = Some(Touch { row, handle, top, origin: o, since: since.unwrap_or(time), way: None, armed: false });
                q.settle = None;
                q.row_dx = 0.0;
                q.page = Vec2::ZERO;
            }
            let Some(mut t) = q.touch else { return None };
            let moved = p - t.origin;
            if t.way.is_none() {
                let lift_now = match t.row {
                    Some(_) if t.handle => moved.length() > 4.0,
                    Some(_) => moved.length() < 6.0 && time - t.since >= HOLD_S,
                    None => false,
                };
                if lift_now {
                    let r = t.row.unwrap_or(0);
                    let top = q.rows.iter().find(|(i, ..)| *i == r).map_or(p.y, |(_, rect, _)| rect.top());
                    q.lift = Some(Lift { src: r, slot: r, grab: t.origin.y - top });
                    t.way = Some(Way::Lift);
                    haptic(ctx, Haptic::Hold);
                } else if moved.length() > DRAG_DECIDE {
                    t.way = Some(if moved.x.abs() > 2.0 * moved.y.abs() {
                        if moved.x < 0.0 && t.row.is_some() {
                            Way::Remove
                        } else if moved.x > 0.0 {
                            Way::Close
                        } else {
                            Way::Scroll
                        }
                    } else if t.top && moved.y > 0.0 {
                        Way::Down
                    } else {
                        Way::Scroll
                    });
                } else if t.row.is_some() && !t.handle {
                    // (to lift the row when it has been held long enough)
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64((HOLD_S - (time - t.since)).max(0.01)));
                }
            }
            match t.way {
                Some(Way::Remove) => {
                    q.row_dx = (moved.x + DRAG_DECIDE).min(0.0);
                    let far = -q.row_dx >= width * REMOVE_AT;
                    if far != t.armed {
                        t.armed = far;
                        if far {
                            haptic(ctx, Haptic::Tick);
                        }
                    }
                    ctx.request_repaint();
                }
                Some(Way::Close) => {
                    q.page = vec2((moved.x - DRAG_DECIDE).max(0.0), 0.0);
                    ctx.request_repaint();
                }
                Some(Way::Down) => {
                    q.page = vec2(0.0, (moved.y - DRAG_DECIDE).max(0.0));
                    ctx.request_repaint();
                }
                Some(Way::Lift) => {
                    if let Some(mut l) = q.lift {
                        let slot = q.slot_at(p.y - l.grab);
                        if slot != l.slot {
                            l.slot = slot;
                            haptic(ctx, Haptic::Tick);
                        }
                        q.lift = Some(l);
                    }
                    ctx.request_repaint();
                }
                _ => {}
            }
            q.touch = Some(t);
            return None;
        }
        // ---- the finger was lifted
        let t = q.touch.take()?;
        q.ended = t.way.is_some_and(|w| w != Way::Scroll);
        let anim = crate::phoneanim::on();
        match t.way {
            Some(Way::Remove) => {
                let dx = q.row_dx;
                let thrown = vel.x < -FLICK && -dx > SWIPE * 0.5;
                q.row_dx = 0.0;
                if let Some(r) = t.row.filter(|_| -dx >= width * REMOVE_AT || thrown) {
                    haptic(ctx, Haptic::Confirm);
                    return Some(Done::Remove(r));
                }
                if anim && dx < 0.0 {
                    q.settle = Some((Instant::now(), t.row, vec2(dx, 0.0)));
                }
            }
            Some(Way::Close | Way::Down) => {
                let d = q.page;
                q.page = Vec2::ZERO;
                let far = if t.way == Some(Way::Close) {
                    d.x >= (width * crate::phone::TAB_SWIPE).max(SWIPE) || (vel.x > FLICK && d.x > SWIPE * 0.5)
                } else {
                    d.y >= (height * 0.2).max(2.0 * SWIPE) || (vel.y > FLICK && d.y > SWIPE * 0.5)
                };
                if far {
                    return Some(Done::Close);
                }
                if anim && d != Vec2::ZERO {
                    q.settle = Some((Instant::now(), None, d));
                }
            }
            Some(Way::Lift) => {
                if let Some(l) = q.lift.take() {
                    haptic(ctx, Haptic::Confirm);
                    if l.slot != l.src {
                        return Some(Done::Move(l.src, l.slot));
                    }
                }
            }
            _ => {}
        }
        q.lift = None;
        None
    }
}
