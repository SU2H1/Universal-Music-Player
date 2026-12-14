//! Up Next's song rows (2.3), shared by the Up Next panel and Now Playing's Up
//! Next view: a double-click plays the song, a press with the primary button
//! becomes a drag after `DRAG_START` pixels (a line in the accent colour with a
//! small circle at its left end shows the gap the song drops into, and the list
//! scrolls while the pointer is near its top or bottom edge), and a right click
//! opens a menu with "Remove from Up Next" (and, 2.6 1q, "Watch Music Video").  The row
//! under the pointer shows an × at its right that removes the song (2.6, 1h), and
//! `clear_button()` is the Clear at the top of both lists.  The
//! caller applies the returned action with `Player::jump_up_next()`,
//! `move_in_up_next()` or `remove_from_up_next()`, which set the gapless follower
//! again, or `watch_music_video()`.
//!
//! 2.6 (1k): a click chooses a row (Ctrl/Cmd-click adds or takes one away, Shift-click
//! chooses the rows from the last one clicked), the chosen rows are drawn in the selection
//! colour, and the Delete key (or a right click → Remove N Songs from Up Next) takes all of
//! them out.  The choice is kept in the context's data per list (`Chosen`) and forgotten
//! when the number of rows changes; a click in one list forgets the other's, and the caller
//! forgets the song tables' choice (`UpNextAction::Chose`).

use egui::{pos2, vec2, CornerRadius, Painter, Rect, Sense, Stroke, Ui};
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};

/// Pixels the pointer must move before a press becomes a drag.
pub const DRAG_START: f32 = 5.0;
/// Pixels from the top or bottom edge where a drag scrolls the list.
const EDGE: f32 = 18.0;

/// What the user did with a row (an index into the rows shown).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpNextAction {
    /// double-click: play it now
    Jump(usize),
    /// dragged from the first place to the second (counted after the move)
    Move(usize, usize),
    /// right click → Remove from Up Next, or the × of the row under the pointer (2.6, 1h)
    Remove(usize),
    /// right click → Watch Music Video (2.6, 1q)
    WatchVideo(usize),
    /// 2.6 (1k): the Delete key, or right click → Remove N Songs from Up Next: these rows
    RemoveMany(Vec<usize>),
    /// 2.6 (1k): a row was clicked (chosen): the song tables' choice is forgotten
    Chose,
}

/// 2.6 (1k): the rows chosen in a list, for the number of rows it had then.
#[derive(Clone, Default)]
struct Chosen {
    count: usize,
    rows: Vec<usize>,
    anchor: Option<usize>,
}

const LISTS: [&str; 2] = ["panel", "now-playing"];

fn chosen_id(list: &str) -> egui::Id {
    egui::Id::unique(("up-next-chosen", list))
}

/// The rows chosen in the list `list` (2.6, 1k), in order.
pub fn chosen(ctx: &egui::Context, list: &str) -> Vec<usize> {
    ctx.data(|d| d.get_temp::<Chosen>(chosen_id(list))).map(|c| c.rows).unwrap_or_default()
}

/// Forget the rows chosen in both lists (a click in a song table).
pub fn clear_chosen(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        for l in LISTS {
            d.remove::<Chosen>(chosen_id(l));
        }
    });
}

/// The id of row `i` of the list `list` ("panel" or "now-playing"; the tests find the rows by it).
pub fn row_id(list: &str, i: usize) -> egui::Id {
    egui::Id::unique(("up-next-row", list, i))
}

/// The id of the × that removes row `i` of the list `list` (2.6, 1h; the tests click it).
pub fn remove_id(list: &str, i: usize) -> egui::Id {
    egui::Id::unique(("up-next-remove", list, i))
}

/// The side of the × square at a row's right edge, and its gap to the edge.
const X_SIZE: f32 = 22.0;
const X_GAP: f32 = 8.0;

/// Up Next's Clear (2.6, 1h), at the right of its heading: true when it was clicked
/// (the caller asks first).  Greyed out when nothing is to come.  Its rectangle is kept
/// in the context's data under `clear_id(list)` for the tests.
pub fn clear_button(ui: &mut Ui, list: &'static str, enabled: bool) -> bool {
    let resp = ui
        .add_enabled(enabled, egui::Button::new(tr!("Clear")))
        .on_hover_text(tr!("Take every song out of Up Next"));
    ui.data_mut(|d| d.insert_temp(clear_id(list), resp.rect));
    resp.clicked()
}

/// Where `clear_button()` keeps its rectangle (2.6, 1h).
pub fn clear_id(list: &str) -> egui::Id {
    egui::Id::unique(("up-next-clear", list))
}

/// Draw `count` rows of `row_h` pixels (the width of the list less `trim`), each
/// painted by `paint(painter, rect, index)` over its hover background, inside the
/// caller's scroll area; `titled[i]` says whether row `i`'s song has a title (Watch
/// Music Video is greyed out in its menu otherwise).  Returns what the user did this
/// frame, if anything.
#[allow(clippy::too_many_arguments)]
pub fn rows(
    ui: &mut Ui,
    pal: &Palette,
    list: &'static str,
    count: usize,
    row_h: f32,
    trim: f32,
    titled: &[bool],
    mut paint: impl FnMut(&Painter, Rect, usize),
) -> Option<UpNextAction> {
    let key = egui::Id::unique(("up-next-drag", list));
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp::<usize>(key)).filter(|i| *i < count);
    let (origin, at, down, released) = ui.input(|i| {
        (i.pointer.press_origin(), i.pointer.interact_pos(), i.pointer.primary_down(), i.pointer.primary_released())
    });
    let mut rects: Vec<Rect> = Vec::with_capacity(count);
    let mut action = None;
    // 2.6 (1k): the rows chosen, while the list keeps its number of rows
    let mut chosen: Chosen = ui.data(|d| d.get_temp::<Chosen>(chosen_id(list))).filter(|c| c.count == count).unwrap_or_default();
    chosen.count = count;
    let mut clicked_row = false;
    let (cmd, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
    // APK 1.2: on a phone a finger on the rows scrolls them (the Up Next page moves songs by
    // their handles, `phonequeue.rs`), as on the album cards (the user's ask of 2026-12-14)
    let phone = crate::phone::is_phone(ui.ctx());
    for i in 0..count {
        let (_, rect) = ui.allocate_space(vec2((ui.available_width() - trim).max(1.0), row_h));
        let resp = ui.interact(rect, row_id(list, i), if phone { Sense::click() } else { Sense::click_and_drag() });
        rects.push(rect);
        // only the primary button drags, and only after the pointer has moved DRAG_START pixels
        if !phone && dragging.is_none() && down && resp.is_pointer_button_down_on() {
            if let (Some(o), Some(p)) = (origin, at) {
                if rect.contains(o) && o.distance(p) >= DRAG_START {
                    dragging = Some(i);
                }
            }
        }
        // the pointer anywhere on the row, its × too (which then takes the hover from the row)
        let under = dragging.is_none() && ui.rect_contains_pointer(rect);
        if chosen.rows.contains(&i) {
            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.selection);
        } else if dragging == Some(i) || under {
            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
        }
        paint(&ui.painter_at(rect), rect, i);
        // 2.6 (1h): the row under the pointer has an × at its right that removes the song
        if under {
            let xr = Rect::from_center_size(pos2(rect.right() - X_GAP - X_SIZE / 2.0, rect.center().y), vec2(X_SIZE, X_SIZE));
            // over a long title: the row's own background behind the ×
            ui.painter().rect_filled(xr.expand(4.0), CornerRadius::same(6), pal.row_hover);
            let x = ui.interact(xr, remove_id(list, i), Sense::click()).on_hover_text(tr!("Remove from Up Next"));
            let col = if x.hovered() {
                ui.painter().circle_filled(xr.center(), X_SIZE / 2.0, look::mix(pal.row_hover, pal.text, 0.12));
                pal.text
            } else {
                pal.secondary
            };
            icons::paint(ui.painter(), xr.shrink(6.0), Icon::Close, col);
            if x.clicked() {
                action = Some(UpNextAction::Remove(i));
            }
        }
        if resp.double_clicked() && dragging.is_none() {
            action = Some(UpNextAction::Jump(i));
        } else if resp.clicked() && dragging.is_none() && action.is_none() {
            // 2.6 (1k): choose the row; Ctrl/Cmd adds or takes it away, Shift the rows from the anchor
            if shift {
                let a = chosen.anchor.filter(|a| *a < count).unwrap_or(i);
                if !cmd {
                    chosen.rows.clear();
                }
                for k in a.min(i)..=a.max(i) {
                    if !chosen.rows.contains(&k) {
                        chosen.rows.push(k);
                    }
                }
            } else if cmd {
                if let Some(at) = chosen.rows.iter().position(|r| *r == i) {
                    chosen.rows.remove(at);
                } else {
                    chosen.rows.push(i);
                }
                chosen.anchor = Some(i);
            } else {
                chosen.rows = vec![i];
                chosen.anchor = Some(i);
            }
            chosen.rows.sort_unstable();
            clicked_row = true;
        }
        if resp.secondary_clicked() && !chosen.rows.contains(&i) {
            // a right click on another row chooses it alone (its menu is for it)
            chosen.rows = vec![i];
            chosen.anchor = Some(i);
            clicked_row = true;
        }
        let many: Vec<usize> = if chosen.rows.len() > 1 && chosen.rows.contains(&i) { chosen.rows.clone() } else { vec![] };
        // (no computer's menu on a held finger on a phone, APK 1.2: its Up Next page swipes a row
        // away, `phonequeue.rs`)
        if phone {
            continue;
        }
        resp.context_menu(|ui| {
            if !many.is_empty() {
                if ui.button(tr!("Remove {n} Songs from Up Next", n = many.len())).clicked() {
                    action = Some(UpNextAction::RemoveMany(many.clone()));
                    ui.close();
                }
                return;
            }
            if ui.button(tr!("Remove from Up Next")).clicked() {
                action = Some(UpNextAction::Remove(i));
                ui.close();
            }
            // (not on a phone, the user's word of 2026-12-14: "remove music video related stuff")
            if crate::phone::is_phone(ui.ctx()) {
                return;
            }
            let can = titled.get(i).copied().unwrap_or(false);
            let watch = ui.add_enabled(can, egui::Button::new(tr!("Watch Music Video")));
            if watch.on_disabled_hover_text(crate::musicvideo::no_title()).clicked() {
                action = Some(UpNextAction::WatchVideo(i));
                ui.close();
            }
        });
    }
    if let (Some(src), Some(at)) = (dragging, at) {
        // the gap nearest to the pointer: 0 = above the first song
        let gap = rects.iter().filter(|r| r.center().y < at.y).count();
        if released || !down {
            let dst = if gap <= src { gap } else { gap - 1 };
            if dst != src {
                action = Some(UpNextAction::Move(src, dst));
            }
            dragging = None;
        } else if let (Some(first), Some(last)) = (rects.first(), rects.last()) {
            let clip = ui.clip_rect();
            let y = rects.get(gap).map_or(last.bottom(), |r| r.top()).clamp(clip.top() + 2.0, clip.bottom() - 2.0);
            let stroke = Stroke::new(2.0, pal.accent);
            let p = ui.painter();
            p.line_segment([pos2(first.left() + 10.0, y), pos2(first.right() - 2.0, y)], stroke);
            p.circle_stroke(pos2(first.left() + 5.0, y), 4.0, stroke);
            // near an edge the list scrolls along
            if at.y < clip.top() + EDGE {
                ui.scroll_with_delta(vec2(0.0, row_h / 4.0));
            } else if at.y > clip.bottom() - EDGE {
                ui.scroll_with_delta(vec2(0.0, -row_h / 4.0));
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            ui.ctx().request_repaint();
        }
    } else {
        dragging = None;
    }
    // 2.6 (1k): the Delete key (on macOS also Backspace) takes the chosen rows out
    let delete = ui.input(|i| i.key_pressed(egui::Key::Delete) || (cfg!(target_os = "macos") && i.key_pressed(egui::Key::Backspace)));
    if delete && action.is_none() && !chosen.rows.is_empty() && !ui.ctx().egui_wants_keyboard_input() {
        action = Some(UpNextAction::RemoveMany(chosen.rows.clone()));
    }
    if matches!(action, Some(UpNextAction::Move(..) | UpNextAction::Remove(_) | UpNextAction::RemoveMany(_) | UpNextAction::Jump(_))) {
        chosen = Chosen::default(); // the rows move: nothing stays chosen
    }
    if clicked_row {
        clear_chosen(ui.ctx()); // the other list's choice
        if action.is_none() {
            action = Some(UpNextAction::Chose);
        }
    }
    ui.data_mut(|d| {
        if let Some(i) = dragging {
            d.insert_temp(key, i);
        } else {
            d.remove::<usize>(key);
        }
        d.insert_temp(chosen_id(list), chosen);
    });
    action
}
