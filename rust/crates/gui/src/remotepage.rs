//! The page of a paired player on the Network page (2.13, batch 3; `remotectl.rs` asks the player
//! and sends it what is chosen here): pairing with the code it shows, its library used here as
//! this device's own (2.16, `connlib.rs`), what it plays with its controls, its Up Next and a
//! search in its library.
//!
//! 2.53 (the user's reports of 2026-12-25 from their phone: "play from its library search bar text
//! doesn't work, keyboard just pops up", and a screenshot with the seek bar, the volume and the
//! times cut off at the right edge): the page scrolls, its text boxes keep their id while the page
//! above them changes and stay in view over the phone's keyboard (`phone::keep_in_view()`), and a
//! phone has a layout of its own: everything within its width, the search before Up Next, and
//! "this phone" where a computer says "this computer". A player that cannot be reached says what
//! to check (`reach_error()`), without an address; the error itself goes to the log.

use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Margin, Rect, RichText, Sense, Ui};
use realhires::i18n::tr_text;
use realhires::remote::{self, Command, Found, Status};
use realhires::{netshare, tr};

use crate::icons::{self, Icon};
use crate::library_pages::back_link;
use crate::look::{self, Palette};
use crate::pages::{elided, pill};
use crate::player::{plural, Page, Player};
use crate::remotectl::{clock, View, POLL};

/// Things the page asks for while it is drawn, done after.
enum Act {
    Send(Command),
    Pair,
    Search,
    Forget,
    Back,
}

/// The widest the page's rows get on a computer.
const ROWS_W: f32 = 720.0;
/// A row's height: on a computer, and on a phone (two lines for a finger).
const ROW: f32 = 28.0;
const PHONE_ROW: f32 = 52.0;

/// The id of the search box of the player at `location`, whatever stands above it.
pub fn query_id(location: &str) -> egui::Id {
    egui::Id::new(("remote-query", location))
}

/// The id of the box for the pairing code of the player at `location`.
pub fn code_id(location: &str) -> egui::Id {
    egui::Id::new(("remote-code", location))
}

/// A text box of the Network pages: `id` stays the same while the page around it changes (else it
/// loses the keyboard), as tall as a finger on a phone, and in view over the phone's keyboard.
pub(crate) fn text_box(ui: &mut Ui, id: egui::Id, text: &mut String, hint: &str, width: f32) -> egui::Response {
    let phone = crate::phone::is_phone(ui.ctx());
    let mut edit = egui::TextEdit::singleline(text).id(id).hint_text(hint).desired_width(width);
    if phone {
        edit = edit.font(look::text(16.0)).margin(Margin::symmetric(10, 9));
    }
    let r = ui.add(edit);
    crate::phone::keep_in_view(&r);
    r
}

fn picture(ui: &Ui, pal: &Palette, rect: Rect, cover: &Option<egui::TextureHandle>) {
    match cover {
        Some(t) => {
            ui.painter().image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => {
            ui.painter().rect_filled(rect, CornerRadius::same(8), pal.zebra);
            icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(36.0, 36.0).min(rect.size() * 0.4)), Icon::Note, pal.secondary);
        }
    }
}

/// Why the player `name` cannot be controlled from here, though it is paired.
pub(crate) fn not_controlled(name: &str, phone: bool) -> String {
    if phone {
        tr!(
            "{name} does not let paired devices control what it plays. To control it from this phone, turn on Settings → Network → Let paired computers control this player on {name}.",
            name = name
        )
        .to_string()
    } else {
        tr!(
            "{name} does not let paired computers control what it plays. To control it from here, turn on Settings → Network → Let paired computers control this player on {name}.",
            name = name
        )
        .to_string()
    }
}

/// "a · b · c" of what is not empty.
fn joined(parts: &[&str], between: &str) -> String {
    parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(between)
}

impl Player {
    /// 2.53: why the player named `name` did not do what it was asked, for the user: one that
    /// could not be reached says what to check.
    pub(crate) fn reach_error(&self, name: &str, error: &str) -> String {
        if realhires::link::SENTENCES.contains(&error) {
            tr_text(error) // 2.55: paired by a code: it says itself what to check
        } else if remote::unreachable(error) {
            tr!(
                "{name} can't be reached. Check that it is on with this app open there, and that both devices are on the same network. To use it from any network, choose Show a Code… on the Network page there and type the code on the Network page here.",
                name = name
            )
            .to_string()
        } else {
            tr_text(error)
        }
    }

    /// The page of the player at `location`: pairing, or what it plays and its controls.
    pub fn remote_page(&mut self, ui: &mut Ui, pal: &Palette, location: &str) {
        let mut act = None;
        // (a phone has its Back in the bar at the top)
        if !crate::phone::is_phone(ui.ctx()) && ui.horizontal(|ui| back_link(ui, pal, tr!("Network"))).inner.clicked() {
            act = Some(Act::Back);
        }
        egui::ScrollArea::vertical().id_salt(("remote-page", location)).auto_shrink([false, false]).show(ui, |ui| {
            self.remote_parts(ui, pal, location, &mut act);
            ui.add_space(16.0);
        });
        self.remote_act(location, act);
    }

    fn remote_parts(&mut self, ui: &mut Ui, pal: &Palette, location: &str, act: &mut Option<Act>) {
        let phone = crate::phone::is_phone(ui.ctx());
        self.remote.addon_rows.clear();
        let full = self.remote_name(location);
        let name = if phone { netshare::short_name(&full).to_string() } else { full };
        ui.label(RichText::new(&name).font(look::title(28.0)).color(pal.text));
        ui.add_space(8.0);
        let Some(token) = self.remote_link(location).map(|l| l.token.clone()) else {
            return self.remote_pairing(ui, pal, location, &name, act);
        };
        // 2.16: its library, used here as this computer's own
        ui.label(RichText::new(tr!("Its library")).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        self.connect_button(ui, pal, location);
        // asked what it plays every second while the page is shown
        {
            let v = self.remote_view(location);
            v.ask(&token, POLL);
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        let (error, status) = {
            let v = self.remote_view(location);
            (v.error.clone(), v.status.clone())
        };
        if error == remote::NOT_CONTROLLED {
            // 2.16: it shares its library with this computer, but is not controlled from here
            ui.label(RichText::new(tr!("What it plays")).font(look::title(17.0)).color(pal.text));
            ui.add_space(4.0);
            ui.label(RichText::new(not_controlled(&name, phone)).color(pal.secondary));
            ui.add_space(18.0);
            self.remote_forget_button(ui, act);
            return;
        }
        if !error.is_empty() {
            ui.label(RichText::new(self.reach_error(&name, &error)).color(pal.accent));
            ui.add_space(6.0);
        }
        let Some((status, heard)) = status else {
            if error.is_empty() {
                ui.label(RichText::new(tr!("Connecting to {name}…", name = name)).color(pal.secondary));
            } else {
                ui.add_space(12.0);
                self.remote_forget_button(ui, act);
            }
            return;
        };
        self.addon_rows(ui, pal, location); // 2.60: its add-ons' remotes
        if phone {
            self.remote_playing_phone(ui, pal, location, &name, &status, heard, act);
            self.remote_library(ui, pal, location, act);
            self.remote_up_next(ui, pal, &status, act);
        } else {
            self.remote_playing(ui, pal, location, &name, &status, heard, act);
            self.remote_up_next(ui, pal, &status, act);
            self.remote_library(ui, pal, location, act);
        }
        ui.add_space(18.0);
        self.remote_forget_button(ui, act);
    }

    fn remote_forget_button(&self, ui: &mut Ui, act: &mut Option<Act>) {
        let r = ui.button(tr!("Forget This Player"));
        if r.on_hover_text(tr!("This computer no longer controls it. To remove the pairing there too, use Remove in its Settings → Network.")).clicked() {
            *act = Some(Act::Forget);
        }
    }

    /// Not paired (any more): how, and the box for the code the player shows.
    fn remote_pairing(&mut self, ui: &mut Ui, pal: &Palette, location: &str, name: &str, act: &mut Option<Act>) {
        let phone = crate::phone::is_phone(ui.ctx());
        if self.remote_view(location).not_paired {
            let text = if phone {
                tr!("{name} no longer accepts this phone. Pair them again.", name = name)
            } else {
                tr!("{name} no longer accepts this computer. Pair them again.", name = name)
            };
            ui.label(RichText::new(text).color(pal.accent));
            ui.add_space(4.0);
        }
        let how = if phone {
            tr!(
                "To use {name}'s library and play songs on it from this phone, pair them once: on {name}, open Settings → Network, turn on Share my library on the local network and Let paired computers control this player, and choose Pair a Computer…. Then type the code it shows.",
                name = name
            )
        } else {
            tr!(
                "To control {name} or use its library from here, pair this computer with it once: on {name}, open Settings → Network, turn on Share my library on the local network or Let paired computers control this player, and choose Pair a Computer…. Then type the code it shows.",
                name = name
            )
        };
        ui.label(RichText::new(how).color(pal.secondary));
        ui.add_space(8.0);
        let v = self.remote_view(location);
        let pairing = v.pairing;
        ui.horizontal(|ui| {
            let edit = text_box(ui, code_id(location), &mut v.code, "123456", 120.0);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let label = if pairing { tr!("Pairing…") } else { tr!("Pair") };
            if (ui.add_enabled(!pairing, egui::Button::new(label)).clicked() || enter) && !pairing {
                *act = Some(Act::Pair);
            }
        });
        let error = v.pair_error.clone();
        if !error.is_empty() {
            ui.label(RichText::new(error).color(pal.accent));
        }
    }

    /// The position of the song the player plays, moving on between its answers.
    fn remote_seek(&mut self, ui: &mut Ui, location: &str, status: &Status, heard: Instant, width: f32, act: &mut Option<Act>) -> (f64, f64, Rect) {
        let len = status.song.as_ref().map(|s| s.length.max(0.0)).unwrap_or(0.0);
        let at = if status.playing { status.position + heard.elapsed().as_secs_f64() } else { status.position };
        let v = self.remote_view(location);
        let mut pos = v.seeking.unwrap_or(at.min(len));
        ui.spacing_mut().slider_width = width;
        let r = ui.add(egui::Slider::new(&mut pos, 0.0..=len.max(0.1)).show_value(false));
        if r.dragged() || r.has_focus() {
            v.seeking = Some(pos);
        }
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            v.seeking = None;
            *act = Some(Act::Send(Command::Seek(pos)));
        }
        (pos, len, r.rect)
    }

    /// What it plays, on a computer: the cover beside the song and its position, then the buttons.
    #[allow(clippy::too_many_arguments)]
    fn remote_playing(&mut self, ui: &mut Ui, pal: &Palette, location: &str, name: &str, status: &Status, heard: Instant, act: &mut Option<Act>) {
        let cover = self.remote_view(location).cover.as_ref().and_then(|(_, t)| t.clone());
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(120.0, 120.0), Sense::hover());
            picture(ui, pal, rect, &cover);
            ui.add_space(12.0);
            ui.vertical(|ui| match &status.song {
                Some(song) => {
                    ui.label(RichText::new(&song.title).font(look::title(20.0)).color(pal.text));
                    ui.label(RichText::new(joined(&[&song.artist, &song.album], " — ")).color(pal.secondary));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let left = ui.label(RichText::new(clock(0.0)).color(Color32::TRANSPARENT).small());
                        let (pos, len, _) = self.remote_seek(ui, location, status, heard, 280.0, act);
                        ui.painter().text(left.rect.left_center(), Align2::LEFT_CENTER, clock(pos), egui::TextStyle::Small.resolve(ui.style()), pal.secondary);
                        ui.label(RichText::new(clock(len)).color(pal.secondary).small());
                    });
                }
                None => {
                    ui.label(RichText::new(tr!("Nothing is playing on {name}.", name = name)).color(pal.secondary));
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let some = status.song.is_some();
            if ui.add_enabled_ui(some, |ui| pill(ui, pal, Icon::Previous, tr!("Previous"))).inner.clicked() {
                *act = Some(Act::Send(Command::Previous));
            }
            let (icon, label) = if status.playing { (Icon::Pause, tr!("Pause")) } else { (Icon::Play, tr!("Play")) };
            if ui.add_enabled_ui(some, |ui| pill(ui, pal, icon, label)).inner.clicked() {
                *act = Some(Act::Send(Command::PlayPause));
            }
            if ui.add_enabled_ui(some, |ui| pill(ui, pal, Icon::Next, tr!("Next"))).inner.clicked() {
                *act = Some(Act::Send(Command::Next));
            }
            ui.add_space(16.0);
            ui.add_enabled_ui(!status.volume_fixed, |ui| {
                ui.label(RichText::new(tr!("Volume")).color(pal.secondary));
                Self::remote_volume(ui, status, 140.0, act);
            });
        });
        if status.volume_fixed {
            ui.label(RichText::new(tr!("{name} plays bit-perfect, so its volume is set on its amplifier or DAC.", name = name)).color(pal.secondary).small());
        }
    }

    fn remote_volume(ui: &mut Ui, status: &Status, width: f32, act: &mut Option<Act>) -> Rect {
        let mut vol = (status.volume * 100.0).round();
        ui.spacing_mut().slider_width = width;
        let r = ui.add(egui::Slider::new(&mut vol, 0.0..=100.0).show_value(false));
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            *act = Some(Act::Send(Command::Volume(vol / 100.0)));
        }
        r.rect
    }

    /// What it plays, on a phone: everything within the screen's width.
    #[allow(clippy::too_many_arguments)]
    fn remote_playing_phone(&mut self, ui: &mut Ui, pal: &Palette, location: &str, name: &str, status: &Status, heard: Instant, act: &mut Option<Act>) {
        ui.label(RichText::new(tr!("What it plays")).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        let Some(song) = &status.song else {
            ui.label(RichText::new(tr!("Nothing is playing on {name}.", name = name)).color(pal.secondary));
            return;
        };
        let cover = self.remote_view(location).cover.as_ref().and_then(|(_, t)| t.clone());
        let width = ui.available_width();
        let side = 72.0;
        let (row, _) = ui.allocate_exact_size(vec2(width, side), Sense::hover());
        picture(ui, pal, Rect::from_min_size(row.min, vec2(side, side)), &cover);
        let x = row.left() + side + 12.0;
        let title = elided(ui, &song.title, look::title(18.0), pal.text, row.right() - x);
        let under = elided(ui, &joined(&[&song.artist, &song.album], " — "), look::text(14.0), pal.secondary, row.right() - x);
        let top = row.center().y - (title.size().y + 4.0 + under.size().y) / 2.0;
        let below = top + title.size().y + 4.0;
        ui.painter().galley(pos2(x, top), title, pal.text);
        ui.painter().galley(pos2(x, below), under, pal.secondary);
        ui.add_space(6.0);
        // the position over the whole width, the times under its ends
        let (pos, len, bar) = self.remote_seek(ui, location, status, heard, width, act);
        self.phone.no_swipe.push(bar.expand(8.0)); // (a finger on it moves it, not the page)
        self.phone.hits.push(("remote_seek", bar));
        let (times, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
        ui.painter().text(times.left_center(), Align2::LEFT_CENTER, clock(pos), look::text(12.0), pal.secondary);
        ui.painter().text(times.right_center(), Align2::RIGHT_CENTER, clock(len), look::text(12.0), pal.secondary);
        // Previous, Play / Pause, Next
        let buttons = [
            (Icon::Previous, tr!("Previous"), Command::Previous, 48.0),
            if status.playing { (Icon::Pause, tr!("Pause"), Command::PlayPause, 60.0) } else { (Icon::Play, tr!("Play"), Command::PlayPause, 60.0) },
            (Icon::Next, tr!("Next"), Command::Next, 48.0),
        ];
        let gap = 24.0;
        let all = buttons.iter().map(|b| b.3).sum::<f32>() + 2.0 * gap;
        ui.allocate_ui_with_layout(vec2(width, 60.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.add_space(((width - all) / 2.0 - gap).max(0.0));
            for (icon, label, command, size) in buttons {
                if icons::button(ui, icon, size, false, true, label).clicked() {
                    *act = Some(Act::Send(command));
                }
            }
        });
        if status.volume_fixed {
            ui.label(RichText::new(tr!("{name} plays bit-perfect, so its volume is set on its amplifier or DAC.", name = name)).color(pal.secondary).small());
        } else {
            ui.horizontal(|ui| {
                let (at, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                icons::paint(ui.painter(), at.shrink(3.0), Icon::Speaker, pal.secondary);
                let bar = Self::remote_volume(ui, status, ui.available_width(), act);
                self.phone.no_swipe.push(bar.expand(8.0));
                self.phone.hits.push(("remote_volume", bar));
            });
        }
    }

    /// Its Up Next: a click or a tap on a song plays it, Remove takes it off the list.
    fn remote_up_next(&mut self, ui: &mut Ui, pal: &Palette, status: &Status, act: &mut Option<Act>) {
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("Up Next")).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        if status.up_next.is_empty() {
            ui.label(RichText::new(tr!("Nothing comes after this song.")).color(pal.secondary));
        }
        for (i, s) in status.up_next.iter().enumerate() {
            let row = self.remote_row(ui, pal, ("up-next", i), &s.title, &s.artist, &clock(s.length), true);
            if row.0.clicked() {
                *act = Some(Act::Send(Command::Jump(i)));
            }
            if row.1.is_some_and(|r| r.on_hover_text(tr!("Remove from Up Next")).clicked()) {
                *act = Some(Act::Send(Command::Remove(i)));
            }
        }
        if status.up_next_count > status.up_next.len() {
            ui.label(RichText::new(tr!("and {n} more", n = status.up_next_count - status.up_next.len())).color(pal.secondary));
        }
    }

    /// A row of the page: the song at the left, cut off with "…" where the time at the right
    /// begins, and with `remove` a button at its end (a phone's is a cross). Returns the row's
    /// click and the button's.
    #[allow(clippy::too_many_arguments)]
    fn remote_row(&mut self, ui: &mut Ui, pal: &Palette, id: (&'static str, usize), title: &str, under: &str, right: &str, remove: bool) -> (egui::Response, Option<egui::Response>) {
        let phone = crate::phone::is_phone(ui.ctx());
        let width = ui.available_width().min(if phone { f32::INFINITY } else { ROWS_W });
        let (rect, resp) = ui.allocate_exact_size(vec2(width, if phone { PHONE_ROW } else { ROW }), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
        }
        let mut end = rect.right() - 4.0;
        let removed = remove.then(|| {
            let label = tr!("Remove");
            let w = if phone { 40.0 } else { crate::pages::text_width(ui, label, &look::text(11.0)) + 14.0 };
            let at = Rect::from_center_size(pos2(end - w / 2.0, rect.center().y), vec2(w, if phone { 40.0 } else { 20.0 }));
            end = at.left() - 6.0;
            if phone {
                let r = ui.interact(at, ui.scope_id().with(("remote-row", id)), Sense::click());
                icons::paint(ui.painter(), at.shrink(13.0), Icon::Close, pal.secondary);
                r
            } else {
                ui.put(at, egui::Button::new(RichText::new(label).font(look::text(11.0))).small())
            }
        });
        if !right.is_empty() {
            end = ui.painter().text(pos2(end, rect.center().y), Align2::RIGHT_CENTER, right, look::text(12.0), pal.secondary).left() - 10.0;
        }
        let left = rect.left() + 4.0;
        if phone && !under.is_empty() {
            let a = elided(ui, title, look::text(16.0), pal.text, end - left);
            let b = elided(ui, under, look::text(13.0), pal.secondary, end - left);
            let top = rect.center().y - (a.size().y + 2.0 + b.size().y) / 2.0;
            let below = top + a.size().y + 2.0;
            ui.painter().galley(pos2(left, top), a, pal.text);
            ui.painter().galley(pos2(left, below), b, pal.secondary);
        } else {
            let g = elided(ui, &joined(&[title, under], " — "), look::text(if phone { 16.0 } else { 13.5 }), pal.text, end - left);
            ui.painter().galley(pos2(left, rect.center().y - g.size().y / 2.0), g, pal.text);
        }
        (resp, removed)
    }

    /// Play from its library: the search box and what it found.
    fn remote_library(&mut self, ui: &mut Ui, pal: &Palette, location: &str, act: &mut Option<Act>) {
        let phone = crate::phone::is_phone(ui.ctx());
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("Play from its library")).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        let hint = tr!("Songs, albums, artists");
        let mut box_rect = Rect::NOTHING;
        {
            let v = self.remote_view(location);
            // (on a phone the box is as wide as the page, and the keyboard's Enter searches)
            let button = tr!("Search");
            ui.horizontal(|ui| {
                let room = ui.available_width() - crate::pages::text_width(ui, button, &look::text(14.0)) - 48.0;
                let edit = text_box(ui, query_id(location), &mut v.query, hint, if phone { room } else { 260.0 });
                box_rect = edit.rect;
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button(button).clicked() || enter {
                    *act = Some(Act::Search);
                }
            });
        }
        self.phone.hits.push(("remote_query", box_rect));
        let v = self.remote_view(location);
        let (searching, found, query) = (v.searching, v.found.clone(), v.query.trim().to_string());
        if searching {
            ui.label(RichText::new(tr!("Searching…")).color(pal.secondary));
        }
        match found {
            Some(Err(e)) => {
                let name = netshare::short_name(&self.remote_name(location)).to_string();
                ui.label(RichText::new(self.reach_error(&name, &e)).color(pal.accent));
            }
            Some(Ok(found)) => {
                if found.songs.is_empty() && found.albums.is_empty() {
                    ui.label(RichText::new(tr!("Nothing in its library matches.")).color(pal.secondary));
                }
                if phone {
                    self.remote_found_phone(ui, pal, &found, &query, act);
                } else {
                    Self::remote_found(ui, pal, &found, &query, act);
                }
            }
            None => {}
        }
    }

    /// What the search found, on a computer: a line for each album and song with its buttons.
    fn remote_found(ui: &mut Ui, pal: &Palette, found: &Found, query: &str, act: &mut Option<Act>) {
        for a in &found.albums {
            ui.horizontal(|ui| {
                let what = plural(a.codes.len(), "song");
                ui.label(RichText::new(format!("{} ({what})", joined(&[&a.title, &a.artist], " — "))).color(pal.text));
                if ui.small_button(tr!("Play")).clicked() {
                    *act = Some(Act::Send(Command::Play { codes: a.codes.clone(), start: 0, name: a.title.clone() }));
                }
                if ui.small_button(tr!("Add to Queue")).clicked() {
                    *act = Some(Act::Send(Command::AddToQueue(a.codes.clone())));
                }
            });
        }
        for (i, s) in found.songs.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(joined(&[&s.title, &joined(&[&s.artist, &s.album], " · ")], " — ")).color(pal.text));
                if ui.small_button(tr!("Play")).clicked() {
                    let codes: Vec<String> = found.songs.iter().map(|x| x.code.clone()).collect();
                    *act = Some(Act::Send(Command::Play { codes, start: i, name: query.to_string() }));
                }
                if ui.small_button(tr!("Play Next")).clicked() {
                    *act = Some(Act::Send(Command::PlayNext(vec![s.code.clone()])));
                }
                if ui.small_button(tr!("Add to Queue")).clicked() {
                    *act = Some(Act::Send(Command::AddToQueue(vec![s.code.clone()])));
                }
            });
        }
    }

    /// What the search found, on a phone: a tap on a row plays it, holding it shows the rest.
    fn remote_found_phone(&mut self, ui: &mut Ui, pal: &Palette, found: &Found, query: &str, act: &mut Option<Act>) {
        for (i, a) in found.albums.iter().enumerate() {
            let (r, _) = self.remote_row(ui, pal, ("found-album", i), &a.title, &a.artist, &plural(a.codes.len(), "song"), false);
            if r.clicked() {
                *act = Some(Act::Send(Command::Play { codes: a.codes.clone(), start: 0, name: a.title.clone() }));
            }
            crate::popmenu::menu(&r, true, |ui| {
                if crate::popmenu::item(ui, Icon::UpNext, tr!("Add to Queue"), true) {
                    *act = Some(Act::Send(Command::AddToQueue(a.codes.clone())));
                    ui.close();
                }
            });
        }
        for (i, s) in found.songs.iter().enumerate() {
            let (r, _) = self.remote_row(ui, pal, ("found-song", i), &s.title, &joined(&[&s.artist, &s.album], " · "), &clock(s.length), false);
            if r.clicked() {
                let codes: Vec<String> = found.songs.iter().map(|x| x.code.clone()).collect();
                *act = Some(Act::Send(Command::Play { codes, start: i, name: query.to_string() }));
            }
            crate::popmenu::menu(&r, true, |ui| {
                if crate::popmenu::item(ui, Icon::Next, tr!("Play Next"), true) {
                    *act = Some(Act::Send(Command::PlayNext(vec![s.code.clone()])));
                    ui.close();
                }
                if crate::popmenu::item(ui, Icon::UpNext, tr!("Add to Queue"), true) {
                    *act = Some(Act::Send(Command::AddToQueue(vec![s.code.clone()])));
                    ui.close();
                }
            });
        }
    }

    fn remote_act(&mut self, location: &str, act: Option<Act>) {
        match act {
            Some(Act::Send(c)) => self.remote_send(location, c),
            Some(Act::Pair) => self.remote_pair(location),
            Some(Act::Search) => self.remote_search(location),
            Some(Act::Forget) => {
                self.remote_forget(location);
                self.go(Page::Network(String::new()));
            }
            Some(Act::Back) => self.go(Page::Network(String::new())),
            None => {}
        }
    }
}

impl View {
    /// Asks what the player plays, unless it was asked less than `every` ago.
    fn ask(&mut self, token: &str, every: Duration) {
        if !self.asking && self.asked.is_none_or(|t| t.elapsed() >= every) {
            self.asking = true;
            self.asked = Some(Instant::now());
            let _ = self.jobs.send(crate::remotectl::Job::Status(token.to_string()));
        }
    }
}
