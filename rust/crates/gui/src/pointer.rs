//! Hiding the pointer on Now Playing when the mouse rests (2.6, item 1w of
//! `docs/player-spec.md`), as video players do.
//!
//! On Now Playing, in every layout (the two halves, the cover centred, an instrumental
//! song or one without lyrics, Lyrics only, Up Next or Details), the pointer is hidden
//! once it has not moved for `HIDE_AFTER_S` seconds over the window.  Any movement,
//! click, scroll or key shows it again at once.  It is never hidden while a menu, a
//! window, a tooltip or a drag is open or a mouse button is held, nor on any other page.
//!
//! `Player::pointer_tick()` runs at the end of every frame, after everything that sets a
//! cursor (a link's hand): while the pointer is hidden it sets `CursorIcon::None`, and
//! while it waits it asks for a repaint at the 3-second mark, since eframe draws no
//! frame without input or a repaint asked for.  The time is egui's (`InputState::time`).
//! The Tk app's twin is `realhires/player_pointer.py`.

use std::time::Duration;

use crate::player::{Page, Player};

/// the rest after which the pointer is hidden, in seconds
pub const HIDE_AFTER_S: f64 = 3.0;

/// The pointer of the player's window (`Player::pointer`).
#[derive(Default)]
pub struct PointerIdle {
    /// egui's time of the last movement, click, scroll or key
    last_input: f64,
    /// where the pointer was in the last frame (a movement is a change of it)
    last_pos: Option<egui::Pos2>,
    /// hidden in the last frame
    pub hidden: bool,
}

/// An event a person made (a click, a scroll, a key, the pointer leaving the window…);
/// the pointer's own movements are told by its position, which a repeated
/// `PointerMoved` to the same place does not change.
fn is_input(e: &egui::Event) -> bool {
    match e {
        egui::Event::PointerMoved(_) | egui::Event::WindowFocused(_) => false,
        egui::Event::MouseMoved(v) => *v != egui::Vec2::ZERO,
        _ => true,
    }
}

impl Player {
    /// The end of every frame: hide the pointer at the 3-second mark, show it at once on
    /// any input or when hiding it is no longer allowed.
    pub(crate) fn pointer_tick(&mut self, ctx: &egui::Context) {
        let (now, pos, over, input, held) = ctx.input(|i| {
            (
                i.time,
                i.pointer.latest_pos(),
                i.pointer.has_pointer(),
                i.events.iter().any(is_input),
                i.pointer.any_down(),
            )
        });
        let moved = pos != self.pointer.last_pos;
        self.pointer.last_pos = pos;
        if moved || input {
            self.pointer.last_input = now;
        }
        // a window (Order::Middle), a menu or pop-up (Foreground) or a tooltip (Tooltip) is open
        let open = egui::Popup::is_any_open(ctx)
            || ctx.memory(|m| {
                m.areas()
                    .visible_layer_ids()
                    .iter()
                    .any(|l| matches!(l.order, egui::Order::Middle | egui::Order::Foreground | egui::Order::Tooltip))
            });
        let allowed = self.page == Page::NowPlaying && over && !held && !open && ctx.dragged_id().is_none();
        let rest = now - self.pointer.last_input;
        self.pointer.hidden = allowed && rest >= HIDE_AFTER_S;
        if self.pointer.hidden {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        } else if allowed {
            ctx.request_repaint_after(Duration::from_secs_f64((HIDE_AFTER_S - rest).max(0.0)));
        }
    }
}
