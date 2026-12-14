//! APK 1.1: the phone's tag sheet (the user's ask of 2026-12-13, "Be able to edit tags like
//! this", with a picture of another app's tag editor as a layout idea only).
//!
//! On a phone, Properties of one song or of several is this sheet instead of the desktop's
//! window: it rises from the foot over the song's cover (`Player::tag_sheet_backdrop()`, the
//! cover fading into a dark tint, the page under it out of reach) with "Edit Tags" and ⋯
//! (Acquire Metadata…, All Tags…) at the top, the file's path and format under it, the tabs
//! (Song info, Cover, File, Lyrics), then each field with its name above it and a line under
//! it: Title; Track, Disc and Release date side by side; Genre with ⌄ (the library's genres);
//! Artist, Album, Album Artist, Composer and Comment (the comment is read and written only
//! here, `tagedit::COMMENT`). Cancel and Save are at the foot, with Previous and Next before
//! them for a song opened from a list. The phone leaves out what the desktop's window adds for
//! a computer: the Search buttons (they watch the clipboard, which other apps do not share on
//! Android) and Tag Tools… (no desktop tools on a phone, the user's rule of 2026-12-14).

use egui::{pos2, vec2, Align, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke, Ui};
use realhires::i18n;
use realhires::settings::Settings;
use realhires::tagedit::{self, FIELDS};
use realhires::tr;

use super::{EditInfo, PropTab, Stage, SEVERAL, UNSAVED};
use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::Player;

/// The gap between the fields that stand side by side.
const GAP: f32 = 12.0;
/// The height of Cancel and Save.
const FOOT_BUTTON: f32 = 40.0;
/// The widest the list of genres pops out.
const GENRE_POPUP_W: f32 = 280.0;
/// The sheet's frame above and under its content (`frame()`'s margins and line).
const SHEET_MARGINS: f32 = 36.0;

/// The sheet's own layer (the Properties window's), which the player keeps above the backdrop.
pub fn sheet_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Middle, egui::Id::new(super::WINDOW_ID))
}

/// Where the sheet's parts were drawn last (the tests tap them).
#[derive(Clone, Debug, Default)]
pub struct SheetHits {
    /// each field (a key of `FIELDS`, or "comment") and its text box
    pub fields: Vec<(&'static str, Rect)>,
    pub more: Option<Rect>,
    pub genre_list: Option<Rect>,
    /// the genres the open list shows, and where
    pub genres: Vec<(String, Rect)>,
    pub cancel: Option<Rect>,
    pub save: Option<Rect>,
}

impl SheetHits {
    pub fn field(&self, key: &str) -> Option<Rect> {
        self.fields.iter().find(|(k, _)| *k == key).map(|(_, r)| *r)
    }
}

/// The sheet's frame: the Playback info card's colour, rounded at the top.  (The sheet does not
/// scroll as a whole, as other sheets do: its fields scroll, its foot stays.)
pub fn frame(pal: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(crate::phoneinfo::card_fill(pal))
        .stroke(Stroke::new(1.0, pal.separator))
        .corner_radius(CornerRadius { nw: 22, ne: 22, sw: 0, se: 0 })
        .inner_margin(egui::Margin { left: 20, right: 20, top: 18, bottom: 16 })
}

/// The sheet's first lines: the file's path as the phone's storage shows it ("Music/…"),
/// and its format ("FLAC, 4:10, 44.1 kHz, 16-bit, Stereo, 982 kbps, 29.9 MB").  Several songs:
/// how many, and nothing more.
pub fn facts(tracks: &[&realhires::musiclib::Track], paths: &[String]) -> (String, String) {
    if paths.len() != 1 {
        return (crate::player::count(paths.len(), realhires::n_!("1 song"), realhires::n_!("{n} songs")), String::new());
    }
    let path = &paths[0];
    let shown = path
        .strip_prefix(crate::androidpaths::SHARED_STORAGE)
        .map(|p| p.trim_start_matches('/').to_string())
        .unwrap_or_else(|| path.clone());
    let Some(t) = tracks.first() else { return (shown, String::new()) };
    let mut parts: Vec<String> = vec![];
    let format = crate::player::format_label(t);
    if !format.is_empty() {
        parts.push(format);
    }
    if t.duration > 0.0 {
        parts.push(crate::player::fmt_time(t.duration));
    }
    if t.sample_rate > 0 {
        parts.push(crate::eqwin::khz(t.sample_rate));
    }
    if !t.is_lossy && t.bits > 0 {
        parts.push(if t.is_float { tr!("{n}-bit float", n = t.bits) } else { tr!("{n}-bit", n = t.bits) });
    }
    match t.channels {
        0 => {}
        1 => parts.push(tr!("Mono").to_string()),
        2 => parts.push(tr!("Stereo").to_string()),
        n => parts.push(tr!("{n} channels", n = n)),
    }
    if t.bit_rate > 0 {
        parts.push(format!("{} kbps", realhires::stats::thousands((t.bit_rate as f64 / 1000.0).round() as i64)));
    }
    if t.size > 0 {
        parts.push(realhires::fix::fmt_bytes(t.size as f64));
    }
    (shown, parts.join(", "))
}

/// A pill at the sheet's foot: Save filled with the accent colour, Cancel quiet.
fn foot_button(ui: &mut Ui, pal: &Palette, label: &str, filled: bool, enabled: bool) -> egui::Response {
    let font = look::text(16.0);
    let colour = match (filled, enabled) {
        (_, false) => pal.disabled,
        (true, true) => pal.on_accent,
        (false, true) => pal.text,
    };
    let g = ui.painter().layout_no_wrap(label.to_string(), font, colour);
    let size = vec2(g.size().x + 40.0, FOOT_BUTTON);
    let (r, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    if filled {
        p.rect_filled(r, CornerRadius::same(20), if enabled { pal.accent } else { pal.accent.gamma_multiply(0.35) });
    } else if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
        p.rect_filled(r, CornerRadius::same(20), pal.row_hover);
    }
    p.galley(r.center() - g.size() / 2.0, g, colour);
    resp
}

/// A field: its name above, the text box without a frame, a line under it (the accent colour,
/// thicker, while it is typed into).
fn field_box(ui: &mut Ui, pal: &Palette, label: &str, text: &mut String, hint: &str, width: f32, editing: bool, key: &str) -> egui::Response {
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.label(RichText::new(label).size(13.0).color(pal.secondary));
        let edit = egui::TextEdit::singleline(text)
            .id_salt(("phone-tag", key))
            .frame(egui::Frame::NONE)
            .font(look::text(17.0))
            .text_color(pal.text)
            .desired_width(width)
            .margin(egui::Margin::symmetric(2, 7))
            .hint_text(RichText::new(hint).size(14.0).color(pal.secondary.gamma_multiply(0.7)));
        let r = ui.add_enabled(editing, edit);
        let focus = r.has_focus();
        let line = if focus { Stroke::new(2.0, pal.accent) } else { Stroke::new(1.0, pal.secondary.gamma_multiply(0.55)) };
        ui.painter().hline(r.rect.x_range(), r.rect.bottom(), line);
        ui.add_space(10.0);
        r
    })
    .inner
}

impl EditInfo {
    /// The hint of a field: "Several values…" where the songs differ, else the format a
    /// number or date takes ("3, or 3/12…").
    fn hint_of(&self, i: usize) -> String {
        if self.initial[i].is_none() {
            return i18n::tr(SEVERAL).to_string();
        }
        let h = tagedit::hint(FIELDS[i]);
        if h.is_empty() { String::new() } else { i18n::tr(h).to_string() }
    }

    fn index(field: &str) -> usize {
        FIELDS.iter().position(|f| *f == field).unwrap_or(0)
    }

    /// One field of `FIELDS`, `width` wide.
    fn phone_field(&mut self, ui: &mut Ui, pal: &Palette, field: &'static str, width: f32, editing: bool) {
        let i = Self::index(field);
        let hint = self.hint_of(i);
        let label = i18n::tr(tagedit::label(field)).to_string();
        let r = field_box(ui, pal, &label, &mut self.text[i], &hint, width, editing, field);
        // the cursor starts in Title for one song, in Album for several (as on the desktop)
        let first = if self.paths.len() == 1 { "title" } else { "album" };
        if editing && !self.focus_done && field == first {
            r.request_focus();
            self.focus_done = true;
        }
        self.sheet.fields.push((field, r.rect));
    }

    /// Genre: the field with ⌄ at its right end, which pops out the library's genres; the
    /// genre map's names for what is typed float under it, as on the desktop.
    fn genre_field(&mut self, ui: &mut Ui, pal: &Palette, width: f32, editing: bool) {
        let i = Self::index("genre");
        let hint = self.hint_of(i);
        let label = i18n::tr(tagedit::label("genre")).to_string();
        let mut list = None;
        let field = ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let r = field_box(ui, pal, &label, &mut self.text[i], &hint, width - 36.0, editing, "genre");
            ui.vertical(|ui| {
                ui.add_space(20.0);
                let b = icons::button(ui, Icon::ChevronDown, 30.0, false, editing && !self.genres.is_empty(), tr!("Genres"));
                self.sheet.genre_list = Some(b.rect);
                list = Some(b);
            });
            r
        });
        let r = field.inner;
        self.sheet.fields.push(("genre", r.rect));
        if let Some(b) = list {
            let genres = self.genres.clone();
            let tall = (ui.ctx().content_rect().height() * 0.45).max(160.0);
            let mut picked = None;
            let mut drawn = vec![];
            egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(GENRE_POPUP_W).show(|ui| {
                ui.set_width(GENRE_POPUP_W);
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().id_salt("phone-genre-list").max_height(tall).show(ui, |ui| {
                    for (k, g) in genres.iter().enumerate() {
                        let shown = i18n::tr_name(g).to_string();
                        let top = ui.cursor().top();
                        if crate::phonealbum::menu_row_n(ui, pal, Icon::Genres, &shown, true, ("tags_genre", k)) {
                            picked = Some(g.clone());
                            ui.close();
                        }
                        drawn.push((g.clone(), Rect::from_x_y_ranges(ui.min_rect().x_range(), top..=ui.min_rect().bottom())));
                    }
                });
            });
            self.sheet.genres = drawn;
            if let Some(g) = picked {
                self.text[i] = g;
            }
        }
        if editing {
            let text = self.text[i].clone();
            let pos = r.rect.left_bottom() + vec2(0.0, 2.0);
            let help = &mut self.genre_help;
            let picked = egui::Area::new(r.id.with("genre-help"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos)
                .show(ui.ctx(), |ui| help.ui(ui, pal, &text, &r))
                .inner;
            if let Some(new) = picked {
                self.text[i] = new;
            }
        }
        // 2.9 (item 11): the rule to take only genres on the map, under the field as on the desktop
        let mut on = self.map_only;
        let c = ui.add_enabled(editing, egui::Checkbox::new(&mut on, RichText::new(tr!("Only allow genres on the genre map")).size(13.0)));
        if c.changed() {
            self.map_only = on;
            self.set_map_only = Some(on);
        }
        ui.add_space(8.0);
    }

    /// The Song info tab's fields, notes and the song's own equalizer.
    fn phone_fields(&mut self, ui: &mut Ui, pal: &Palette, editing: bool, extra: &mut dyn FnMut(&mut Ui, PropTab)) {
        let n = self.paths.len();
        match &self.stage {
            Stage::Reading => {
                let text = if n == 1 {
                    tr!("Reading the information of 1 song…").to_string()
                } else {
                    tr!("Reading the information of {n} songs…", n = realhires::stats::thousands(n as i64))
                };
                ui.label(RichText::new(text).color(pal.secondary));
            }
            Stage::Saving(i, total) => {
                ui.label(RichText::new(tr!("Saving {i} of {n}…", i = (i + 1).min(*total), n = total)).color(pal.secondary));
            }
            _ => {}
        }
        let full = ui.available_width();
        self.phone_field(ui, pal, "title", full, editing);
        let third = ((full - 2.0 * GAP) / 3.0).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for f in ["track", "disc", "date"] {
                self.phone_field(ui, pal, f, third, editing);
            }
        });
        self.genre_field(ui, pal, full, editing);
        for f in ["artist", "album", "album_artist", "composer"] {
            self.phone_field(ui, pal, f, full, editing);
        }
        if self.with_comment {
            let hint = if self.comment_initial.is_none() { i18n::tr(SEVERAL).to_string() } else { String::new() };
            let label = i18n::tr(tagedit::label(tagedit::COMMENT)).to_string();
            let r = field_box(ui, pal, &label, &mut self.comment, &hint, full, editing, tagedit::COMMENT);
            self.sheet.fields.push((tagedit::COMMENT, r.rect));
        }
        if !self.error.is_empty() {
            // `tagedit::check_changes()`'s English message, translated when shown
            ui.label(RichText::new(i18n::tr_text(&self.error)).color(crate::style::error_color(pal)));
        }
        // 2.6 (1e): the song's own equalizer (drawn by the player)
        ui.add_space(4.0);
        extra(ui, PropTab::Info);
    }

    /// The sheet's content; true when it is to close (Cancel, or Save with nothing changed).
    pub(super) fn phone_sheet_ui(&mut self, ui: &mut Ui, pal: &Palette, cfg: &Settings, extra: &mut dyn FnMut(&mut Ui, PropTab)) -> bool {
        let ctx = ui.ctx().clone();
        let mut close = false;
        self.sheet = SheetHits::default();
        let editing = self.stage == Stage::Editing;
        let saving = self.saving();
        let n = self.paths.len();
        ui.spacing_mut().item_spacing.y = 4.0;
        // "Edit Tags" and ⋯ (Acquire Metadata…, All Tags…)
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Edit Tags")).font(look::title(20.0)).color(pal.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = icons::button(ui, Icon::More, 32.0, false, !saving, tr!("More"));
                self.sheet.more = Some(more.rect);
                egui::Popup::menu(&more).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(240.0).show(|ui| {
                    ui.set_width(240.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if crate::phonealbum::menu_row_n(ui, pal, Icon::Search, tr!("Acquire Metadata…"), true, ("tags_acquire", 0)) {
                        self.acquire = true;
                        ui.close();
                    }
                    if n == 1 && crate::phonealbum::menu_row_n(ui, pal, Icon::ListView, tr!("All Tags…"), true, ("tags_all", 0)) {
                        self.all_tags = true;
                        ui.close();
                    }
                });
            });
        });
        // the song's title (or the album's), then its file and format
        let (path_line, format_line) = self.facts.clone();
        ui.label(RichText::new(&self.heading).size(15.0).strong().color(pal.text));
        for line in [path_line, format_line] {
            if !line.is_empty() {
                ui.label(RichText::new(line).size(13.0).color(pal.secondary));
            }
        }
        ui.add_space(8.0);
        // 2.6 (1e): the tabs, as on the desktop
        let labels: Vec<&str> = PropTab::ALL.iter().map(|(_, l)| i18n::tr(l)).collect();
        let at = PropTab::ALL.iter().position(|(t, _)| *t == self.tab).unwrap_or(0);
        if let Some(i) = crate::style::segmented(ui, "properties-tabs", &labels, at, true) {
            self.tab = PropTab::ALL[i].0;
        }
        ui.add_space(12.0);
        // the tab's content scrolls under the header, so Cancel and Save stay at the foot
        let foot = FOOT_BUTTON + 30.0 + if self.ask_step.is_some() { 70.0 } else { 0.0 };
        let room = ctx.content_rect().height() - crate::phone::SHEET_TOP - SHEET_MARGINS - ui.min_rect().height() - foot;
        egui::ScrollArea::vertical().id_salt(("phone-tag-sheet", at)).max_height(room.max(160.0)).auto_shrink([false, true]).show(ui, |ui| {
            match self.tab {
                PropTab::Info => self.phone_fields(ui, pal, editing, extra),
                tab => extra(ui, tab),
            }
        });
        // 2.6 (1as): Previous or Next with unsaved changes asks first
        if let Some(dir) = self.ask_step.filter(|_| editing) {
            ui.add_space(6.0);
            ui.label(RichText::new(i18n::tr(UNSAVED)).color(pal.text));
            ui.horizontal_wrapped(|ui| {
                if crate::style::primary_button(ui, tr!("Save and Go On"), true).clicked() {
                    self.ask_step = None;
                    if !self.save(&ctx, cfg) {
                        self.step_to = Some(((self.at as i64 + dir as i64) as usize, dir));
                    } else if self.saving() {
                        self.step_after_save = Some(dir);
                    }
                }
                if crate::style::flat_button(ui, tr!("Discard Changes"), true).clicked() {
                    self.ask_step = None;
                    self.step_to = Some(((self.at as i64 + dir as i64) as usize, dir));
                }
                if crate::style::flat_button(ui, tr!("Stay Here"), true).clicked() {
                    self.ask_step = None;
                }
            });
        }
        ui.add_space(14.0);
        // the foot: Previous, the place and Next for a song of a list; Cancel and Save
        self.step_rects = [None, None];
        let mut asked = None;
        ui.horizontal(|ui| {
            if self.list.len() > 1 {
                let prev = icons::button(ui, Icon::Previous, 34.0, false, editing && self.can_step(-1), tr!("Previous"));
                ui.label(RichText::new(tr!("{n} of {total}", n = self.at + 1, total = self.list.len())).size(13.0).color(pal.secondary));
                let next = icons::button(ui, Icon::Next, 34.0, false, editing && self.can_step(1), tr!("Next"));
                self.step_rects = [Some(prev.rect), Some(next.rect)];
                if prev.clicked() {
                    asked = Some(-1);
                }
                if next.clicked() {
                    asked = Some(1);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let save = foot_button(ui, pal, tr!("Save"), true, editing);
                self.sheet.save = Some(save.rect);
                self.ok_rect = Some(save.rect);
                if save.clicked() && !self.save(&ctx, cfg) {
                    close = true;
                }
                let cancel = foot_button(ui, pal, tr!("Cancel"), false, !saving);
                self.sheet.cancel = Some(cancel.rect);
                if cancel.clicked() {
                    close = true;
                }
            });
        });
        if let Some(dir) = asked {
            self.step(dir);
        }
        close
    }
}

impl Player {
    /// Under the phone's tag sheet: the song's cover across the top of the screen, fading into a
    /// dark tint (`phoneplayer::backdrop()`), over the page, which it keeps from being tapped.
    /// The player draws it only while no window the sheet opened (All Tags…, Acquire Metadata…,
    /// the cover search) is up, and puts the sheet back on top of it after each frame
    /// (`SHEET_LAYER`).
    pub fn tag_sheet_backdrop(&mut self, ctx: &egui::Context, pal: &Palette, paths: &[String]) {
        let screen = ctx.viewport_rect();
        let album = paths.first().and_then(|p| self.lib.album_of(p).cloned());
        let key = paths.first().and_then(|p| self.lib.track(p)).map(|t| t.song().album_key());
        let tex = key.as_ref().and_then(|k| {
            let paths: Vec<String> = album.as_ref().map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| paths.to_vec());
            self.covers.get_large(k, &paths)
        });
        let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let (top, bottom) = match key.as_deref().and_then(|k| self.covers.colour(k)) {
            Some(c) => {
                let (t, b) = realhires::jacketcolour::backdrop(c, true);
                (rgb(t), rgb(b))
            }
            None => (Color32::from_rgb(18, 18, 20), Color32::from_rgb(10, 10, 12)),
        };
        let _ = pal;
        egui::Area::new(egui::Id::new("phone-tag-sheet-backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                let fade_end = r.top() + r.width().min(r.height() * 0.62);
                crate::phoneplayer::backdrop(ui, top, bottom, tex.as_ref(), fade_end);
                ui.painter().rect_filled(Rect::from_min_max(pos2(r.left(), r.top()), r.max), 0.0, Color32::from_black_alpha(60));
            });
    }
}
