//! 2.52 (the user's ask of 2026-12-25, "when player is idle during play"): an add-on's stage that
//! comes by itself while a song plays and nobody uses the player, as the Idle screen add-on's.
//!
//! An add-on asks for it with `idle_after` (`Bridge::idle_after()`), is told once (`idle_json()`)
//! when nobody has touched the player for so long, and opens its stage with its answer
//! (`addonstage.rs`, `StageUi::by_idle`).  Any movement of the pointer, a click or a key puts the
//! player back as it was and does nothing else, and so does the end of the music.  It never comes
//! over an open window or menu, over another stage or on a phone, nor right when a window that was
//! hidden is shown again.

use std::time::{Duration, Instant};

use egui::{Event, Order, Pos2};
use realhires::addons::{Status, Want};
use realhires::addonstage as s;

use crate::player::Player;

/// The pointer moves by more than this (points) when a hand moves it.
const STILL: f32 = 6.0;
/// The window that goes full screen, or back, moves under the pointer: for this long after it
/// the pointer's movements are not the user's.
const STEADY: Duration = Duration::from_millis(1500);
/// The player was not drawn for this long: its window was hidden.
const HIDDEN: Duration = Duration::from_secs(3);
/// A stage that came by itself goes this long after the music has ended.
const SILENCE: Duration = Duration::from_secs(3);

/// Whether somebody uses the player.
pub struct IdleWatch {
    /// the last movement, click, scroll or key
    pub touched: Instant,
    /// since when nobody has used it while a song plays in a window that is shown
    still: Instant,
    /// the last frame drawn
    drawn: Instant,
    /// where the pointer was when it was last moved
    pointer: Option<Pos2>,
    /// the pointer's movements until then are the window's
    steady: Instant,
    /// the add-on that was told since the last touch
    pub told: Option<String>,
    /// a button was pressed over the stage: it goes once the button is let go
    leaving: bool,
    /// since when no song plays
    silent: Option<Instant>,
}

impl Default for IdleWatch {
    fn default() -> Self {
        let now = Instant::now();
        IdleWatch { touched: now, still: now, drawn: now, pointer: None, steady: now, told: None, leaving: false, silent: None }
    }
}

impl IdleWatch {
    /// The window goes full screen, or back.
    pub fn window_moves(&mut self) {
        self.steady = Instant::now() + STEADY;
    }

    /// What the user did since the last frame.
    fn touch(&mut self, events: &[Event]) -> bool {
        let now = Instant::now();
        let mut any = false;
        for e in events {
            any |= match e {
                Event::PointerMoved(at) => {
                    let moved = self.pointer.is_none_or(|p| p.distance(*at) > STILL);
                    if moved || now < self.steady {
                        self.pointer = Some(*at);
                    }
                    moved && now >= self.steady
                }
                Event::PointerButton { .. } | Event::MouseWheel { .. } | Event::Touch { .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut => true,
                Event::Key { pressed, .. } => *pressed,
                Event::WindowFocused(on) => *on && now >= self.steady,
                _ => false,
            };
        }
        if any {
            (self.touched, self.still, self.told) = (now, now, None);
        }
        any
    }
}

impl Player {
    /// Every frame, before the keys are read: whether an add-on's stage comes by itself, or goes.
    pub(crate) fn idle_tick(&mut self, ctx: &egui::Context) {
        if self.addons.phone {
            self.keep_awake(true);
            return;
        }
        let playing = self.is_playing();
        let active = self.now.as_ref().is_some_and(|n| n.active);
        let w = &mut self.addons.idle;
        let touched = ctx.input(|i| w.touch(&i.events));
        let now = Instant::now();
        if !playing || w.drawn.elapsed() > HIDDEN {
            w.still = now;
        }
        w.drawn = now;
        w.silent = if active { None } else { w.silent.or(Some(now)) };
        self.keep_awake(true);
        if self.addons.stage.as_ref().is_some_and(|s| s.by_idle) {
            self.leave_idle_stage(ctx, touched);
            return;
        }
        self.addons.idle.leaving = false;
        if !playing || self.addons.stage.is_some() || self.addons.idle.told.is_some() {
            return;
        }
        // the add-on that wants to be told first
        let list = &self.addons.list;
        let ready = |id: &str| list.status(id) == Status::Running;
        let waiting = list.entries.iter().filter(|e| e.manifest.stage && ready(&e.manifest.id));
        let waiting = waiting.filter_map(|e| Some((list.bridge.idle_after(&e.manifest.id)?, e.manifest.id.clone())));
        let Some((after, id)) = waiting.min_by(|a, b| a.0.total_cmp(&b.0)) else { return };
        let left = after - self.addons.idle.still.elapsed().as_secs_f64();
        if left > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        } else if !self.window_open(ctx) && self.addons.list.send(&id, &s::idle_json(after), Want::Idle) {
            self.addons.idle.told = Some(id);
        }
    }

    /// A stage that came by itself: any touch puts the player back, and does nothing else there.
    fn leave_idle_stage(&mut self, ctx: &egui::Context, touched: bool) {
        let (down, released) = ctx.input(|i| (i.pointer.any_down(), i.pointer.any_released()));
        let w = &mut self.addons.idle;
        w.leaving |= touched;
        let over = w.silent.is_some_and(|t| t.elapsed() > SILENCE);
        // (a button still held, or let go in this frame, would click what lies under the stage)
        if (w.leaving && !down && !released) || over {
            // (after the end of the music it may come again with the next song)
            (w.leaving, w.told) = (false, None);
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut)));
            self.close_addon_stage();
        } else if w.leaving {
            ctx.request_repaint();
        }
    }

    /// Whether a window, a question or a menu of the player's is open.
    fn window_open(&self, ctx: &egui::Context) -> bool {
        self.confirm.is_some()
            || self.video_win.as_ref().is_some_and(|w| !w.staged) // 2.57: a music video is watched
            || ctx.memory(|m| m.layer_ids().any(|l| matches!(l.order, Order::Middle | Order::Foreground) && m.areas().is_visible(&l)))
    }

    /// The display stays on while a stage that wants it is shown and a song plays (on a phone,
    /// whose display goes off after some seconds, also while none does).
    pub(crate) fn keep_awake(&mut self, shown: bool) {
        let wanted = shown && (self.is_playing() || self.addons.phone) && self.addons.stage.as_ref().and_then(|s| s.shown.as_ref()).is_some_and(|s| s.awake);
        self.addons.awake.set(wanted);
    }
}
