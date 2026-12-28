//! The windows on top of the main one: scan summary (donut chart), Settings,
//! Fix to real resolution, confirmations and messages, drawn in the theme's
//! colours and the player's fonts and buttons (2.1).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Pos2, RichText, Sense, Vec2};
use realhires::fix::{done_summary, plan_fix, skip_summary, Backup, FixGate, FixOutcome, FixPlan, FIXABLE_VERDICTS};
use realhires::i18n::{self, tr_text};
use realhires::paths::{abspath, file_name};
use realhires::pyfmt::{f, pct};
use realhires::settings::{Kind, SValue, Settings, GROUPS};
use realhires::verdict::{verdict_breakdown, FileResult, Verdict, PROBLEM_VERDICTS, VERDICT_ORDER};
use realhires::{n_, tr};

use crate::app::{arc, App};
use crate::look::{self, Palette};
use crate::style::{
    count, error_color, flat_button, heading_text, hex, ok_color, on_page, pal, panel_button, primary_button,
    progress, reveal_in_file_manager, secondary, verdict_label, verdict_style, verdict_text, warn_color, window_heading,
};
use crate::phone::PhonePage;

pub enum ConfirmAction {
    ForgetSaved,
    FixAfterScan(Vec<FileResult>),
    FixDeleteOriginals,
    CloseFix,
}

pub struct Confirm {
    pub title: String,
    pub text: String,
    pub action: ConfirmAction,
}

pub fn show_all(app: &mut App, ctx: &egui::Context) {
    if let Some(mut w) = app.summary.take() {
        if w.show(app, ctx) {
            app.summary = Some(w);
        }
    }
    if let Some(mut w) = app.settings_win.take() {
        if w.show(app, ctx) {
            app.settings_win = Some(w);
        }
    }
    if let Some(mut w) = app.fix_win.take() {
        let keep = w.show(app, ctx);
        if keep {
            app.fix_win = Some(w);
        }
    }
    if let Some(mut w) = app.lyrics_win.take() {
        if w.show(app, ctx) {
            app.lyrics_win = Some(w);
        }
    }
    if let Some(mut w) = app.fix_done.take() {
        if w.show(ctx, &mut app.log_request) {
            app.fix_done = Some(w);
        }
    }
    if let Some(c) = app.confirm.take() {
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("realhires-confirm")).show(ctx, |ui| {
            let pal = pal(ui);
            crate::phone::max_width(ui, 460.0);
            if modal_heading(ui, &c.title, &pal) {
                answer = Some(false); // 2.5: the X is No
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(&c.text).color(pal.text)).wrap());
            ui.add_space(12.0);
            crate::style::buttons_right(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if primary_button(ui, tr!("Yes"), true).clicked() {
                    answer = Some(true);
                }
                if flat_button(ui, tr!("No"), true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(false);
                }
            });
        });
        match answer {
            None => app.confirm = Some(c),
            Some(false) => {}
            Some(true) => match c.action {
                ConfirmAction::ForgetSaved => app.forget_saved(),
                ConfirmAction::FixAfterScan(results) => app.open_fix(results, true),
                ConfirmAction::FixDeleteOriginals => {
                    if let Some(mut w) = app.fix_win.take() {
                        w.start(app);
                        app.fix_win = Some(w);
                    }
                }
                // keep it working while hidden, so the list is updated and the pop-up appears
                ConfirmAction::CloseFix => {
                    if let Some(w) = app.fix_win.as_mut() {
                        w.hidden = true;
                    }
                }
            },
        }
    }
    if let Some((title, text)) = app.info.take() {
        let mut close = false;
        egui::Modal::new(egui::Id::unique("realhires-info")).show(ctx, |ui| {
            let pal = pal(ui);
            crate::phone::max_width(ui, 460.0);
            if modal_heading(ui, &title, &pal) {
                close = true; // 2.5: the X is OK
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(&text).color(pal.text)).wrap());
            ui.add_space(12.0);
            crate::style::buttons_right(ui, |ui| {
                if primary_button(ui, tr!("OK"), true).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape))
                {
                    close = true;
                }
            });
        });
        if !close {
            app.info = Some((title, text));
        }
    }
}

/// A question's or message's heading with the X at its right end, drawn as egui draws a
/// window's (2.5: every window of the app has one); true when the X was clicked.
pub(crate) fn modal_heading(ui: &mut egui::Ui, title: &str, pal: &Palette) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(window_heading(title, pal));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let side = ui.spacing().icon_width;
            let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
            let visuals = ui.style().interact(&resp);
            let r = rect.shrink(2.0).expand(visuals.expansion);
            ui.painter().line_segment([r.left_top(), r.right_bottom()], visuals.fg_stroke);
            ui.painter().line_segment([r.right_top(), r.left_bottom()], visuals.fg_stroke);
            clicked = resp.clicked();
        });
    });
    clicked
}

// ----------------------------------------------------------------- summary ---

pub struct SummaryWindow {
    breakdown: Vec<(Verdict, usize, f64)>,
    total: usize,
    problems: usize,
    elapsed: Option<f64>,
    again: bool,
}

impl SummaryWindow {
    pub fn new(app: &App) -> SummaryWindow {
        let results: Vec<&FileResult> = app.results.values().collect();
        SummaryWindow {
            breakdown: verdict_breakdown(results.iter().copied()),
            total: results.len(),
            problems: results.iter().filter(|r| r.is_problem()).count(),
            elapsed: app.last_elapsed,
            again: app.cfg.show_summary_popup,
        }
    }

    fn show(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        let mut open = true;
        let mut close: Option<Option<Vec<Verdict>>> = None;
        egui::Window::new(tr!("Scan summary"))
            .id(egui::Id::unique("scan-summary"))
            
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .phone_page(ctx, &mut open, tr!("Scan summary"))
            .show(ctx, |ui| {
                let pal = pal(ui);
                let n = self.total;
                let head = match (self.elapsed, n == 1) {
                    (Some(e), true) => tr!("Scanned 1 file in {seconds} s", seconds = f(e, 1)),
                    (Some(e), false) => tr!("Scanned {n} files in {seconds} s", n = n, seconds = f(e, 1)),
                    (None, true) => tr!("Scanned 1 file").to_string(),
                    (None, false) => tr!("Scanned {n} files", n = n),
                };
                ui.label(window_heading(&head, &pal));
                let pct_problems = if n > 0 { 100.0 * self.problems as f64 / n as f64 } else { 0.0 };
                if self.problems > 0 {
                    ui.label(
                        RichText::new(if self.problems == 1 {
                            tr!("1 file ({pct} %) is fake or suspicious.", pct = f(pct_problems, 1))
                        } else {
                            tr!(
                                "{n} files ({pct} %) are fake or suspicious.",
                                n = self.problems,
                                pct = f(pct_problems, 1)
                            )
                        })
                        .color(on_page(hex(0xa3122a), &pal)),
                    );
                } else {
                    ui.label(RichText::new(tr!("No fake or suspicious files found.")).color(ok_color(&pal)));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(v) = self.donut(ui, pct_problems, &pal) {
                        close = Some(Some(vec![v]));
                    }
                    ui.add_space(14.0);
                    egui::Grid::new("legend").num_columns(4).spacing([8.0, 2.0]).show(ui, |ui| {
                        for (v, files, p) in &self.breakdown {
                            let (_, _, desc) = verdict_style(*v);
                            let color = pal.verdict(*v);
                            let (label, desc) = (verdict_label(*v), i18n::tr(desc));
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                            ui.painter().circle_filled(r.center(), 5.5, color);
                            let name = ui.add(
                                egui::Label::new(
                                    RichText::new(label).font(look::title(13.0)).color(verdict_text(*v, &pal)),
                                )
                                .sense(Sense::click()),
                            );
                            if name.clicked() {
                                close = Some(Some(vec![*v]));
                            }
                            name.on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.label(
                                RichText::new(format!("{:>5} %", f(*p, 1))).font(look::title(13.0)).color(pal.text),
                            );
                            ui.label(secondary(count(*files, n_!("1 file"), n_!("{n} files")), &pal));
                            ui.end_row();
                            ui.label("");
                            ui.label(RichText::new(desc).font(look::text(11.5)).color(pal.secondary));
                            ui.end_row();
                        }
                    });
                });
                ui.label(
                    RichText::new(tr!("Click a slice or a name to list only those files."))
                        .font(look::text(11.5))
                        .color(pal.secondary),
                );
                ui.checkbox(&mut self.again, tr!("Show this summary after every scan"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if flat_button(ui, tr!("Show problem files"), true).clicked() {
                        close = Some(Some(PROBLEM_VERDICTS.to_vec()));
                    }
                    if flat_button(ui, tr!("Show all files"), true).clicked() {
                        close = Some(Some(VERDICT_ORDER.to_vec()));
                    }
                    if flat_button(ui, tr!("Export CSV…"), true).clicked() {
                        app.export(false, true);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, tr!("Close"), true).clicked() {
                            close = Some(None);
                        }
                    });
                });
            });
        if !open && close.is_none() {
            close = Some(None);
        }
        match close {
            None => true,
            Some(filters) => {
                if self.again != app.cfg.show_summary_popup {
                    app.cfg.show_summary_popup = self.again;
                    app.save_settings();
                }
                if let Some(vs) = filters {
                    app.set_filters(&vs);
                }
                false
            }
        }
    }

    /// The donut chart; returns the verdict of a clicked slice.
    fn donut(&self, ui: &mut egui::Ui, pct_problems: f64, pal: &Palette) -> Option<Verdict> {
        let size = 260.0f32;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
        let p = ui.painter_at(rect);
        let c = rect.center();
        let (outer, hole) = (size / 2.0 - 8.0, size * 0.27);
        let total = self.total.max(1) as f32;
        let mut start = 0.0f32;
        let mut spans = vec![];
        for (v, count, pc) in &self.breakdown {
            let ext = *count as f32 / total * std::f32::consts::TAU;
            arc(&p, c, (outer + hole) / 2.0, start, start + ext, outer - hole, pal.verdict(*v));
            if *pc >= 7.0 {
                let mid = start + ext / 2.0;
                let r = outer * 0.78;
                p.text(
                    Pos2::new(c.x + r * mid.sin(), c.y - r * mid.cos()),
                    Align2::CENTER_CENTER,
                    format!("{}%", f(*pc, 0)),
                    look::title(12.0),
                    Color32::WHITE,
                );
            }
            spans.push((*v, start, start + ext));
            start += ext;
        }
        let color = if pct_problems > 0.0 { on_page(hex(0xa3122a), pal) } else { ok_color(pal) };
        p.text(
            c - Vec2::new(0.0, 12.0),
            Align2::CENTER_CENTER,
            format!("{}%", f(pct_problems, 0)),
            look::title(26.0),
            color,
        );
        p.text(c + Vec2::new(0.0, 16.0), Align2::CENTER_CENTER, tr!("fake or suspicious"), look::text(11.0), pal.secondary);
        let hit = |pos: Pos2| -> Option<Verdict> {
            let d = pos - c;
            let r = d.length();
            if r < hole || r > outer {
                return None;
            }
            let a = d.x.atan2(-d.y).rem_euclid(std::f32::consts::TAU);
            spans.iter().find(|(_, a0, a1)| a >= *a0 && a < *a1).map(|(v, _, _)| *v)
        };
        if let Some(pos) = resp.hover_pos() {
            if hit(pos).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        if resp.clicked() {
            return resp.interact_pointer_pos().and_then(hit);
        }
        None
    }
}

// ---------------------------------------------------------------- settings ---

pub struct SettingsWindow {
    draft: Settings,
    /// the shown group, an index into `settings::GROUPS`
    pub tab: usize,
    error: Option<String>,
}

impl SettingsWindow {
    pub fn new(cfg: &Settings) -> SettingsWindow {
        SettingsWindow { draft: cfg.clone(), tab: 0, error: None }
    }

    fn show(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        let mut open = true;
        let mut result: Option<bool> = None;
        // never wider or taller than the screen (the Windows runner's fonts made a row of it wider,
        // and the window grew to 1,065 px of a 1,024 px screen, its title bar off the screen)
        let screen = ctx.content_rect();
        egui::Window::new(tr!("Settings"))
            .id(egui::Id::unique("scanner-settings"))
            
            .collapsible(false)
            .default_width(780.0_f32.min(screen.width() - 32.0))
            .max_width(screen.width() - 32.0)
            .max_height(screen.height() - 32.0)
            .resizable(true)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .phone_page(ctx, &mut open, tr!("Settings"))
            .show(ctx, |ui| {
                let pal = pal(ui);
                ui.horizontal_top(|ui| {
                    // the groups on the left, as on the player's Settings page
                    ui.vertical(|ui| {
                        ui.set_width(170.0);
                        for (i, g) in GROUPS.iter().enumerate() {
                            let (rect, resp) = ui.allocate_exact_size(vec2(170.0, 30.0), Sense::click());
                            let sel = self.tab == i;
                            if sel {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), pal.accent);
                            } else if resp.hovered() {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
                            }
                            let color = if sel { pal.on_accent } else { pal.text };
                            ui.painter().text(
                                pos2(rect.left() + 10.0, rect.center().y),
                                Align2::LEFT_CENTER,
                                i18n::tr(g),
                                look::text(13.0),
                                color,
                            );
                            if resp.clicked() {
                                self.tab = i;
                            }
                        }
                    });
                    ui.add_space(14.0);
                    ui.vertical(|ui| {
                        let group = GROUPS[self.tab];
                        ui.label(RichText::new(i18n::tr(group)).font(look::title(18.0)).color(pal.text));
                        ui.add_space(6.0);
                        // both ways: a row wider than the window (the Windows runner's fonts made one
                        // so) scrolls instead of widening the window past the screen
                        egui::ScrollArea::both().max_height(430.0).show(ui, |ui| {
                            egui::Grid::new("settings").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                                // (Download from the internet is a phone's, `netpolicy.rs`)
                                for info in Settings::field_info().into_iter().filter(|i| i.group == group && !realhires::settings::PHONE_ONLY.contains(&i.name)) {
                                    if let Some(e) = setting_row(ui, &info, &mut self.draft, &app.choices) {
                                        self.error = Some(e);
                                    }
                                }
                            });
                            if group == "Saved results" {
                                ui.add_space(8.0);
                                let text = match &app.store {
                                    Some(st) => {
                                        let s = st.stats();
                                        tr!(
                                            "{results} saved for {files} in {path} ({mb} MB, of which graphs {graphs} MB).",
                                            results = count(s.results as usize, n_!("1 result"), n_!("{n} results")),
                                            files = count(s.files as usize, n_!("1 file"), n_!("{n} files")),
                                            path = s.path.display(),
                                            mb = f(s.disk_bytes as f64 / 1e6, 1),
                                            graphs = f(s.graph_bytes as f64 / 1e6, 1)
                                        )
                                    }
                                    None => {
                                        tr!("Saving results is turned off, or the saved results cannot be opened.").into()
                                    }
                                };
                                ui.add(egui::Label::new(secondary(text, &pal)).wrap());
                                ui.add_space(4.0);
                                if flat_button(ui, tr!("Delete all saved results…"), true).clicked() {
                                    app.forget_saved_ask();
                                }
                            }
                        });
                    });
                });
                if let Some(e) = &self.error {
                    ui.label(RichText::new(e).color(error_color(&pal)));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if flat_button(ui, tr!("Restore defaults"), true).clicked() {
                        self.draft = Settings::default();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, tr!("Save"), true).clicked() {
                            result = Some(true);
                        }
                        if flat_button(ui, tr!("Cancel"), true).clicked() {
                            result = Some(false);
                        }
                    });
                });
            });
        match (open, result) {
            (false, _) | (_, Some(false)) => false,
            (_, Some(true)) => {
                app.apply_settings(self.draft.clone());
                false
            }
            _ => true,
        }
    }
}

/// The label and widget of one setting in a two-column grid, shared by the
/// Settings window and the player's Settings page (2.0).  `choices` holds the
/// menus that depend on the computer (installed fonts, output devices), each
/// with "" (the default) first.  Returns an error message for a bad value.
/// Labels, help texts and choices are shown in the language in use; the
/// values stored stay English (the `language` choices show their own names).
pub fn setting_row(
    ui: &mut egui::Ui,
    info: &realhires::settings::FieldInfo,
    draft: &mut Settings,
    choices: &std::collections::HashMap<&'static str, Vec<String>>,
) -> Option<String> {
    let help = i18n::tr_text(&info.help);
    if crate::phone::is_phone(ui.ctx()) {
        // APK 1.2: on a phone a setting that is on or off is a row with a switch at its right
        if let Some(SValue::Bool(was)) = draft.get(info.name) {
            let mut on = was;
            crate::style::switch_row(ui, i18n::tr(info.label), &mut on);
            let mut error = None;
            if on != was {
                if let Err(e) = draft.set(info.name, SValue::Bool(on)) {
                    error = Some(tr_text(&e));
                }
            }
            ui.end_row();
            return error;
        }
    }
    ui.label(i18n::tr(info.label)).on_hover_text(help.clone());
    // a choice as shown: translated, except the languages and the user's own names
    let shown = |c: &str| -> String {
        if info.name == "language" {
            c.to_string()
        } else {
            i18n::tr(c).to_string()
        }
    };
    let cur = draft.get(info.name).unwrap();
    let mut new = cur.clone();
    let resp = match &mut new {
        SValue::Float(x) => {
            let (lo, hi) = (info.min.unwrap_or(f64::MIN), info.max.unwrap_or(f64::MAX));
            let speed = ((hi - lo) / 500.0).clamp(0.001, 10.0);
            ui.add(egui::DragValue::new(x).range(lo..=hi).speed(speed).max_decimals(3))
        }
        SValue::Int(x) => {
            let (lo, hi) = (info.min.unwrap_or(0.0) as i64, info.max.unwrap_or(1e9) as i64);
            ui.add(egui::DragValue::new(x).range(lo..=hi))
        }
        SValue::Bool(b) => ui.checkbox(b, ""),
        SValue::Str(s) if info.kind == Kind::Choice => {
            let shown_choices: Vec<String> = info.choices.iter().map(|c| shown(c)).collect();
            let width = choice_width(ui, shown_choices.iter().map(String::as_str));
            egui::ComboBox::from_id_salt(info.name)
                .selected_text(shown(s))
                .width(width)
                .show_ui(ui, |ui| {
                    for (c, label) in info.choices.iter().zip(&shown_choices) {
                        ui.selectable_value(s, c.to_string(), label.as_str());
                    }
                })
                .response
        }
        SValue::Str(s) if choices.contains_key(info.name) => {
            let list = &choices[info.name];
            let label = |v: &str| -> String {
                if !v.is_empty() {
                    // the built-in themes have English names; the user's own themes keep theirs
                    let builtin = info.name == "theme"
                        && (v == realhires::themes::SYSTEM || realhires::themes::builtin(v).is_some());
                    if builtin {
                        i18n::tr(v).to_string()
                    } else {
                        v.to_string()
                    }
                } else if info.name == "font_family" {
                    "SF Pro (macOS) / Inter".to_string()
                } else {
                    tr!("System default").to_string()
                }
            };
            let labels: Vec<String> = list.iter().map(|v| label(v)).collect();
            let width =
                choice_width(ui, labels.iter().map(|v| v.as_str()).chain(["SF Pro (macOS) / Inter"])).min(360.0);
            egui::ComboBox::from_id_salt(info.name)
                .selected_text(label(s))
                .width(width)
                .height(360.0)
                .show_ui(ui, |ui| {
                    let mut listed = list.clone();
                    if !s.is_empty() && !listed.iter().any(|v| v == s) {
                        listed.push(s.clone()); // a saved choice that is not there now
                    }
                    for v in &listed {
                        ui.selectable_value(s, v.clone(), label(v));
                    }
                })
                .response
        }
        SValue::Str(s) => ui.add(egui::TextEdit::singleline(s).desired_width(360.0)),
        SValue::List(l) if info.kind == Kind::Paths => {
            ui.vertical(|ui| {
                let mut remove = None;
                for (i, folder) in l.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button(tr!("Remove")).clicked() {
                            remove = Some(i);
                        }
                        ui.scope(|ui| {
                            // at most 460 wide, and no wider than the page shows (a phone, a
                            // narrow window), as the never-split names below; a long path
                            // ran past a phone's screen (issue #13 item 9)
                            let shown = ui.clip_rect().right() - ui.cursor().left() - 12.0;
                            ui.set_max_width(shown.clamp(80.0, 460.0));
                            ui.add(egui::Label::new(folder.as_str()).truncate()).on_hover_text(folder.as_str());
                        });
                    });
                }
                if l.is_empty() {
                    ui.weak(tr!("No folder yet."));
                }
                if let Some(i) = remove {
                    l.remove(i);
                }
                let clicked = ui.button(tr!("Add folder…")).clicked();
                if let Some(dir) = crate::folderbrowse::folder(ui.ctx(), clicked, info.name, "") {
                    let d = dir.to_string_lossy().into_owned();
                    if !l.contains(&d) {
                        l.push(d);
                    }
                }
            })
            .response
        }
        SValue::List(l) if info.kind == Kind::Names => {
            // 2.6 (1ae): the names, and a field to type a new one.  2.28 (the user's ask: "a
            // list where user can click", not rows that pushed the label up): a list box of
            // a fixed height that scrolls, a click chooses a name, and Remove (or Delete)
            // takes the chosen one out
            ui.vertical(|ui| {
                let chosen_id = ui.make_persistent_id(("names-chosen", info.name));
                let mut chosen: Option<String> = ui.ctx().data(|d| d.get_temp(chosen_id));
                if chosen.as_ref().is_some_and(|c| !l.contains(c)) {
                    chosen = None;
                }
                let mut remove = false;
                // as wide as the column allows and the page shows (a narrow window: other rows
                // can make the column wider than the page), at most `NAMES_W`
                let shown = ui.clip_rect().right() - ui.cursor().left() - 12.0;
                let width = ui.available_width().min(shown).clamp(160.0, NAMES_W);
                let rows = egui::Frame::group(ui.style())
                    .show(ui, |ui| {
                        ui.set_width(width - 14.0); // the frame's margins and stroke
                        egui::ScrollArea::vertical()
                            .id_salt(("names-list", info.name))
                            .min_scrolled_height(NAMES_H)
                            .max_height(NAMES_H)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if l.is_empty() {
                                    ui.weak(tr!("No name yet."));
                                }
                                for name in l.iter() {
                                    let on = chosen.as_deref() == Some(name.as_str());
                                    let row = egui::Button::selectable(on, (name.as_str(), egui::Atom::grow()))
                                        .truncate()
                                        .min_size(egui::vec2(ui.available_width(), 0.0));
                                    let r = ui.add(row).on_hover_text(name.as_str());
                                    if r.clicked() {
                                        chosen = if on { None } else { Some(name.clone()) };
                                        r.request_focus();
                                    }
                                    if on && r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                                        remove = true;
                                    }
                                }
                            });
                    })
                    .response;
                let id = ui.scope_id().with(("new-name", info.name));
                let mut typed: String = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
                let mut add = false;
                // 2.6.1 (1bc): the genre names' field says so
                let hint = if info.name == "genre_whole_names" { tr!("Genre name") } else { tr!("Artist name") };
                let (add_text, remove_text) = (tr!("Add"), tr!("Remove"));
                let buttons = button_width(ui, add_text) + button_width(ui, remove_text) + 2.0 * ui.spacing().item_spacing.x;
                // (in a narrow column Remove goes to the next line)
                ui.horizontal_wrapped(|ui| {
                    let field_w = (width - buttons - 8.0).max(80.0);
                    let field = ui.add(egui::TextEdit::singleline(&mut typed).desired_width(field_w).hint_text(hint));
                    add = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    add |= ui.add_enabled(!typed.trim().is_empty(), egui::Button::new(add_text)).clicked();
                    remove |= ui
                        .add_enabled(chosen.is_some(), egui::Button::new(remove_text))
                        .on_hover_text(tr!("Takes the chosen name out of the list."))
                        .on_disabled_hover_text(tr!("Click a name in the list first."))
                        .clicked();
                });
                if remove {
                    if let Some(c) = chosen.take() {
                        l.retain(|n| *n != c);
                    }
                }
                let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
                if add && !name.is_empty() {
                    let key = realhires::pyunicode::casefold(&name);
                    if !l.iter().any(|n| realhires::pyunicode::casefold(n) == key) {
                        l.push(name);
                    }
                    typed.clear();
                }
                ui.ctx().data_mut(|d| {
                    d.insert_temp(id, typed);
                    match &chosen {
                        Some(c) => {
                            d.insert_temp(chosen_id, c.clone());
                        }
                        None => {
                            d.remove::<String>(chosen_id);
                        }
                    }
                });
                rows
            })
            .inner
        }
        SValue::List(l) => {
            ui.vertical(|ui| {
                for c in info.choices {
                    let mut on = l.iter().any(|x| x == c);
                    if ui.checkbox(&mut on, shown(c)).changed() {
                        if on {
                            l.push(c.to_string());
                        } else {
                            l.retain(|x| x != c);
                        }
                    }
                }
            })
            .response
        }
    };
    resp.on_hover_text(help);
    let mut error = None;
    if new != cur {
        if let Err(e) = draft.set(info.name, new) {
            error = Some(tr_text(&e));
        }
    }
    ui.end_row();
    error
}

/// The size of the list box of names that are never split (2.28): about five names, the
/// rest scrolled, so the row of the setting keeps its height.
const NAMES_W: f32 = 420.0;
const NAMES_H: f32 = 112.0;

/// The width of a button showing `text`.
fn button_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, egui::Color32::WHITE).size().x);
    w + 2.0 * ui.spacing().button_padding.x
}

/// A drop-down as wide as its longest choice.
fn choice_width<'a>(ui: &egui::Ui, items: impl Iterator<Item = &'a str>) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let widest = items
        .map(|c| ui.ctx().fonts_mut(|f| f.layout_no_wrap(c.to_string(), font.clone(), egui::Color32::WHITE).size().x))
        .fold(120.0f32, f32::max);
    widest + 40.0
}

// --------------------------------------------------------------------- fix ---

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Ready,
    Skip,
    Ok,
    Fail,
}

struct FixRow {
    path: String,
    name: String,
    change: String,
    status: String,
    output: String,
    kind: RowKind,
}

pub struct FixWindow {
    results: Vec<FileResult>,
    output: String,
    backup: String,
    backup_dir: String,
    folder: String,
    format: String,
    bits: String,
    /// what is done with songs made from AAC (2.63)
    aac: String,
    verify: bool,
    plans: Vec<FixPlan>,
    rows: Vec<FixRow>,
    head: String,
    note: String,
    running: bool,
    started: bool,
    done: usize,
    pub status: String,
    autostart: Option<Instant>,
    done_paths: Vec<String>,
    /// FixOutcome of every file of the last run
    pub outcomes: Vec<FixOutcome>,
    /// fake files left alone on purpose
    pub skipped: usize,
    /// closed while fixing: finishes in the background
    pub hidden: bool,
    /// 2.50.4: begun by the automatic check, so it ends with a note in the sidebar, not a pop-up
    pub quiet: bool,
    /// stops the run (the sidebar's ×, closing the app)
    pub gate: Arc<FixGate>,
    /// 2.6 (12): when each failed file's failure was received (`applog::stamp()`), for
    /// Show in Log; and where the links were drawn (tests)
    pub failed_at: std::collections::HashMap<String, String>,
    pub log_links: Vec<(String, egui::Rect)>,
}

fn choices(name: &str) -> &'static [&'static str] {
    Settings::field(name).map(|f| f.choices).unwrap_or(&[])
}

impl FixWindow {
    pub fn new(cfg: &Settings, results: Vec<FileResult>, autostart: bool) -> FixWindow {
        let mut w = FixWindow {
            results,
            output: cfg.fix_output.clone(),
            backup: cfg.fix_backup.clone(),
            backup_dir: cfg.fix_backup_folder.clone(),
            folder: cfg.fix_folder.clone(),
            format: cfg.fix_format.clone(),
            bits: cfg.fix_bits.clone(),
            aac: cfg.fix_aac.clone(),
            verify: cfg.fix_verify,
            plans: vec![],
            rows: vec![],
            head: String::new(),
            note: String::new(),
            running: false,
            started: false,
            done: 0,
            status: String::new(),
            autostart: None,
            done_paths: vec![],
            outcomes: vec![],
            skipped: 0,
            hidden: false,
            quiet: false,
            gate: Default::default(),
            failed_at: Default::default(),
            log_links: vec![],
        };
        w.replan(cfg);
        if autostart && !w.plans.is_empty() {
            w.autostart = Some(Instant::now());
        }
        w
    }

    fn cfg(&self, base: &Settings) -> Settings {
        let mut c = base.clone();
        c.fix_output = self.output.clone();
        c.fix_folder = self.folder.clone();
        c.fix_backup = self.backup.clone();
        c.fix_backup_folder = self.backup_dir.clone();
        c.fix_format = self.format.clone();
        c.fix_bits = self.bits.clone();
        c.fix_aac = self.aac.clone();
        c.fix_verify = self.verify;
        c
    }

    fn replan(&mut self, base: &Settings) {
        if self.running || self.started {
            return;
        }
        let cfg = self.cfg(base);
        let into = cfg.fix_output.ends_with("into a folder");
        let replace = cfg.fix_output.starts_with("Replace");
        self.plans.clear();
        self.rows.clear();
        let mut notes: Vec<String> = vec![];
        let mut skipped = vec![];
        for r in &self.results {
            match plan_fix(r, &cfg) {
                Ok(plan) => {
                    for n in &plan.notes {
                        if !notes.contains(n) {
                            notes.push(n.clone());
                        }
                    }
                    let out = if plan.replace_original {
                        let same = abspath(&plan.output) == abspath(&plan.source);
                        let o = if same {
                            tr!("Same file").to_string()
                        } else {
                            tr!("Replaced by {name}", name = file_name(&plan.output))
                        };
                        match plan.backup {
                            Backup::Folder => tr!("{result} (original → backup folder)", result = o),
                            Backup::Bak => tr!("{result} (original → .bak)", result = o),
                            Backup::None => tr!("{result} (original deleted)", result = o),
                        }
                    } else if into {
                        plan.output.clone()
                    } else {
                        tr!("Copy: {name}", name = file_name(&plan.output))
                    };
                    self.rows.push(FixRow {
                        path: r.path.clone(),
                        name: file_name(&r.path),
                        change: tr_text(&plan.description),
                        status: tr!("Ready").into(),
                        output: out,
                        kind: RowKind::Ready,
                    });
                    self.plans.push(plan);
                }
                Err(why) => skipped.push((r.clone(), why)),
            }
        }
        for (r, why) in &skipped {
            self.rows.push(FixRow {
                path: r.path.clone(),
                name: file_name(&r.path),
                change: r.claimed(),
                status: tr_text(why),
                output: String::new(),
                kind: RowKind::Skip,
            });
        }
        notes.sort();
        self.skipped = skipped.len();
        let n = self.plans.len();
        self.head = match (n, replace) {
            (0, _) => tr!("Nothing to fix").into(),
            (1, true) => tr!("Fix 1 file: real resolution").into(),
            (_, true) => tr!("Fix {n} files: real resolution", n = n),
            (1, false) => tr!("Save corrected copies of 1 file: real resolution").into(),
            (_, false) => tr!("Save corrected copies of {n} files: real resolution", n = n),
        };
        let mut why_not = tr_text(&skip_summary(&skipped));
        if !skipped.is_empty() {
            why_not = tr!("{summary} They are listed last, in grey.", summary = why_not);
        }
        let mut lines = vec![];
        if !why_not.is_empty() {
            lines.push(why_not);
        }
        lines.extend(notes.iter().map(|n| tr_text(n)));
        self.note = lines.join("\n");
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    /// How many files are done, of how many.
    pub fn progress(&self) -> (usize, usize) {
        (self.done, self.plans.len())
    }

    pub fn set_status(&mut self, path: &str, text: String, kind: Option<RowKind>) {
        if let Some(r) = self.rows.iter_mut().find(|r| r.path == path) {
            r.status = text;
            if let Some(k) = kind {
                r.kind = k;
            }
        }
    }

    pub fn done(&mut self, o: FixOutcome) {
        self.done += 1;
        self.outcomes.push(o.clone());
        let src = o.plan.source.clone();
        if o.ok {
            let size = pct(o.bytes_after as f64 / o.bytes_before.max(1) as f64, 0);
            let txt = match (&o.new_result, o.plan.replace_original) {
                (Some(n), true) => tr!(
                    "Fixed: now {claimed} ({verdict}), {size} of the size",
                    claimed = n.claimed(),
                    verdict = verdict_label(n.verdict),
                    size = size
                ),
                (Some(n), false) => tr!(
                    "Copy saved: now {claimed} ({verdict}), {size} of the size",
                    claimed = n.claimed(),
                    verdict = verdict_label(n.verdict),
                    size = size
                ),
                (None, true) => tr!("Fixed, {size} of the size", size = size),
                (None, false) => tr!("Copy saved, {size} of the size", size = size),
            };
            if let (false, Some(out)) = (o.plan.replace_original, &o.output) {
                if let Some(r) = self.rows.iter_mut().find(|r| r.path == src) {
                    r.output = out.clone();
                }
            }
            if let Some(out) = &o.output {
                self.done_paths.push(out.clone());
            }
            self.set_status(&src, txt, Some(RowKind::Ok));
        } else {
            self.failed_at.insert(src.clone(), realhires::applog::stamp(&chrono::Local::now().naive_local()));
            self.set_status(&src, tr_text(&o.message), Some(RowKind::Fail));
        }
    }

    pub fn finished(&mut self) {
        self.running = false;
        if self.gate.stopped() {
            // 2.50.4: stopped in the sidebar; the files not begun are as they were
            let left = |r: &&mut FixRow| matches!(r.kind, RowKind::Ready);
            self.rows.iter_mut().filter(left).for_each(|r| r.status = tr!("Stopped").into());
        }
        let ok = self.rows.iter().filter(|r| r.kind == RowKind::Ok).count();
        let bad = self.rows.iter().filter(|r| r.kind == RowKind::Fail).count();
        self.status = if bad > 0 {
            tr!("{ok} fixed, {bad} failed.", ok = ok, bad = bad)
        } else {
            tr!("{ok} fixed.", ok = ok)
        };
    }

    fn ask_start(&mut self, app: &mut App) {
        if self.plans.is_empty() || self.running || self.started {
            return;
        }
        if self.output.starts_with("Replace") && self.backup.starts_with("Delete") {
            let mut text = tr!(
                "Replace {n} file(s) and delete the originals?\n\nThere will be no backup. The converted files contain everything the originals really had, but the originals cannot be restored.",
                n = self.plans.len()
            );
            if self.plans.iter().any(|p| p.aac.is_some()) {
                text = format!(
                    "{text}\n\n{}",
                    tr!("A song turned back into AAC sounds the same, but a small part of its samples differ by an inaudible amount (each file is compared with its original first).")
                );
            }
            app.confirm = Some(Confirm {
                title: tr!("Delete originals?").into(),
                text,
                action: ConfirmAction::FixDeleteOriginals,
            });
            return;
        }
        self.start(app);
    }

    pub fn start(&mut self, app: &mut App) {
        if self.plans.is_empty() || self.running || self.started {
            return;
        }
        let cfg = self.cfg(&app.cfg);
        app.cfg.fix_output = cfg.fix_output.clone();
        app.cfg.fix_folder = cfg.fix_folder.clone();
        app.cfg.fix_backup = cfg.fix_backup.clone();
        app.cfg.fix_backup_folder = cfg.fix_backup_folder.clone();
        app.cfg.fix_format = cfg.fix_format.clone();
        app.cfg.fix_bits = cfg.fix_bits.clone();
        app.cfg.fix_aac = cfg.fix_aac.clone();
        app.cfg.fix_verify = cfg.fix_verify;
        app.save_settings();
        self.running = true;
        self.started = true;
        self.outcomes.clear();
        self.status = tr!("Fixing…").into();
        let paths: Vec<String> = self.plans.iter().map(|p| p.source.clone()).collect();
        for p in paths {
            self.set_status(&p, tr!("Waiting…").into(), None);
        }
        let mut seen = HashSet::new();
        let mut everything: Vec<FileResult> = vec![];
        for r in app.results.values().chain(&self.results) {
            if seen.insert(r.path.clone()) {
                everything.push(r.clone());
            }
        }
        crate::work::start_fix(
            self.plans.clone(),
            everything,
            cfg.clone(),
            realhires::effective_jobs(cfg.jobs),
            app.post.clone(),
            self.gate.clone(),
        );
    }

    fn show(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        if self.hidden {
            return true;
        }
        if self.autostart.is_some_and(|t| t.elapsed().as_millis() >= 400) {
            self.autostart = None;
            self.ask_start(app);
        } else if self.autostart.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let mut open = true;
        let mut close = false;
        let before = (
            self.output.clone(),
            self.backup.clone(),
            self.backup_dir.clone(),
            self.folder.clone(),
            self.format.clone(),
            self.bits.clone(),
            self.aac.clone(),
        );
        egui::Window::new(tr!("Fix to real resolution")).id(egui::Id::unique("fix-window")).collapsible(false).default_width(900.0).resizable(true).pivot(Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).phone_page(ctx, &mut open, tr!("Fix to real resolution")).show(ctx, |ui| {
            let pal = pal(ui);
            ui.label(window_heading(&self.head, &pal));
            ui.add_space(2.0);
            ui.add(egui::Label::new(secondary(
                tr!("Each file is rewritten at the sample rate and bit depth it really contains, so its properties show the actual values (e.g. a fake 24/96 upsampled from a CD becomes a genuine 16/44.1 file). It keeps its name, tags and cover art, nothing audible is lost and it gets smaller. A song that was made from AAC becomes an AAC file again. (Only editing the numbers in the file would make it play at the wrong speed, so the audio itself is converted.)"),
                &pal,
            )).wrap());
            ui.add_space(8.0);
            self.log_links.clear();
            egui::ScrollArea::vertical().max_height(220.0).id_salt("fixrows").show(ui, |ui| {
                egui::Grid::new("fixgrid").num_columns(4).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
                    for h in [tr!("File"), tr!("Claimed → real"), tr!("Status"), tr!("Result")] {
                        ui.label(heading_text(h, &pal));
                    }
                    ui.end_row();
                    for r in &self.rows {
                        let color = match r.kind {
                            RowKind::Skip => pal.secondary,
                            RowKind::Ok => ok_color(&pal),
                            RowKind::Fail => error_color(&pal),
                            RowKind::Ready => pal.text,
                        };
                        ui.label(RichText::new(&r.name).color(color));
                        ui.label(RichText::new(&r.change).color(color));
                        ui.allocate_ui_with_layout(Vec2::new(300.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_width(300.0);
                            ui.add(egui::Label::new(RichText::new(&r.status).color(color)).truncate()).on_hover_text(&r.status);
                        });
                        match self.failed_at.get(&r.path).filter(|_| r.kind == RowKind::Fail) {
                            // 2.6 (12): the failure's entry in the log
                            Some(at) => {
                                let link = ui.link(RichText::new(tr!("Show in Log")).font(look::text(11.5)));
                                self.log_links.push((r.path.clone(), link.rect));
                                if link.clicked() {
                                    app.log_request = Some((at.clone(), "fix"));
                                }
                            }
                            None => {
                                ui.label(RichText::new(&r.output).color(color));
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            ui.add_space(8.0);
            let editable = !self.started;
            ui.add_enabled_ui(editable, |ui| {
                egui::Frame::new().fill(pal.lcd).corner_radius(10).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::Grid::new("fixopts").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                        let combo = |ui: &mut egui::Ui, label: &str, id: &str, v: &mut String| {
                            ui.label(label);
                            // the values stay English; the menu shows them translated
                            egui::ComboBox::from_id_salt(id).selected_text(i18n::tr(v)).width(330.0).show_ui(ui, |ui| {
                                for c in choices(id) {
                                    ui.selectable_value(v, c.to_string(), i18n::tr(c));
                                }
                            });
                            ui.end_row();
                        };
                        combo(ui, tr!("Fix files by:"), "fix_output", &mut self.output);
                        combo(ui, tr!("Original file:"), "fix_backup", &mut self.backup);
                        let backup_folder = self.output.starts_with("Replace") && self.backup.starts_with("Move");
                        ui.label(tr!("Backup folder:"));
                        ui.add_enabled_ui(backup_folder, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.backup_dir).desired_width(300.0));
                                let clicked = panel_button(ui, tr!("Browse…"), backup_folder).clicked();
                                if let Some(d) = crate::folderbrowse::folder(ui.ctx(), clicked, "fix-backup-folder", tr!("Folder for backups of originals")) {
                                    self.backup_dir = d.to_string_lossy().into_owned();
                                }
                            });
                        });
                        ui.end_row();
                        let into = self.output.ends_with("into a folder");
                        ui.label(tr!("Copies folder:"));
                        ui.add_enabled_ui(into, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(300.0));
                                let clicked = panel_button(ui, tr!("Browse…"), into).clicked();
                                if let Some(d) = crate::folderbrowse::folder(ui.ctx(), clicked, "fix-copies-folder", tr!("Folder for corrected copies")) {
                                    self.folder = d.to_string_lossy().into_owned();
                                }
                            });
                        });
                        ui.end_row();
                        combo(ui, tr!("Output format:"), "fix_format", &mut self.format);
                        combo(ui, tr!("Target bit depth:"), "fix_bits", &mut self.bits);
                        combo(ui, tr!("Songs made from AAC:"), "fix_aac", &mut self.aac);
                        ui.label("");
                        ui.checkbox(&mut self.verify, tr!("Re-check each fixed file"));
                        ui.end_row();
                        ui.label("");
                        ui.label(RichText::new(tr!("Empty backup folder = a 'Real-Hi-Res backups' folder next to each file (never scanned).")).font(look::text(11.5)).color(pal.secondary));
                        ui.end_row();
                    });
                });
            });
            if !self.note.is_empty() {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&self.note).color(warn_color(&pal))).wrap());
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let n = self.plans.len().max(1);
                progress(ui, self.done as f32 / n as f32, 200.0);
                ui.label(RichText::new(&self.status).color(pal.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if flat_button(ui, tr!("Close"), true).clicked() {
                        close = true;
                    }
                    if primary_button(ui, tr!("Fix files"), !self.plans.is_empty() && !self.started).clicked() {
                        self.ask_start(app);
                    }
                    // (a phone has no file manager to show it in, APK 1.2)
                    if !crate::phone::is_phone(ui.ctx()) && flat_button(ui, tr!("Show in folder"), !self.done_paths.is_empty()).clicked() {
                        reveal_in_file_manager(&self.done_paths[0]);
                    }
                });
            });
        });
        let after = (
            self.output.clone(),
            self.backup.clone(),
            self.backup_dir.clone(),
            self.folder.clone(),
            self.format.clone(),
            self.bits.clone(),
            self.aac.clone(),
        );
        if before != after {
            let base = app.cfg.clone();
            self.replan(&base);
        }
        if !open || close {
            if self.running {
                app.confirm = Some(Confirm {
                    title: tr!("Conversion running").into(),
                    text: tr!(
                        "Conversions are still running. Close anyway? The files are finished in the background, and a \
                         pop-up tells you when they are done."
                    )
                    .into(),
                    action: ConfirmAction::CloseFix,
                });
                return true;
            }
            return false;
        }
        let _ = FIXABLE_VERDICTS;
        true
    }
}

// ---------------------------------------------------------- fixing finished ---

/// Pop-up shown when "Fix to real resolution" has finished: how many files
/// were fixed, how much smaller they are, where the originals went, what the
/// re-check found, and what failed.  It is not modal and stays when the Fix
/// window is closed.
pub struct FixDoneWindow {
    pub headline: String,
    pub lines: Vec<String>,
    failed: bool,
    outputs: Vec<String>,
    /// 2.6 (12): when the first failure was received (`applog::stamp()`), for Show in Log,
    /// and where that link was drawn (tests)
    pub log_at: Option<String>,
    pub log_link: Option<egui::Rect>,
}

impl FixDoneWindow {
    pub fn new(outcomes: &[FixOutcome], skipped: usize) -> FixDoneWindow {
        // English, as the core's sentence needs; the sentences are translated when shown
        let label = |v: Verdict| {
            let name = verdict_style(v).0;
            let mut c = name.chars();
            match (c.next(), c.next()) {
                (Some(a), Some(b)) if b.is_lowercase() => format!("{}{}", a.to_lowercase(), &name[a.len_utf8()..]),
                _ => name.to_string(),
            }
        };
        let (headline, lines) = done_summary(outcomes, skipped, &label);
        FixDoneWindow {
            headline,
            lines,
            failed: outcomes.iter().any(|o| !o.ok),
            outputs: outcomes.iter().filter(|o| o.ok).filter_map(|o| o.output.clone()).collect(),
            log_at: None,
            log_link: None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, log_request: &mut Option<(String, &'static str)>) -> bool {
        let mut open = true;
        let mut close = false;
        egui::Window::new(tr!("Fixing finished"))
            .id(egui::Id::unique("fixing-finished"))
            
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::new(0.0, -60.0))
            .phone_page(ctx, &mut open, tr!("Fixing finished"))
            .show(ctx, |ui| {
                let pal = pal(ui);
                crate::phone::max_width(ui, 460.0);
                let color =
                    if self.failed || self.outputs.is_empty() { on_page(hex(0xa3122a), &pal) } else { ok_color(&pal) };
                // fix::done_summary()'s texts in the language in use
                ui.label(RichText::new(tr_text(&self.headline)).font(look::title(16.0)).color(color));
                for (i, line) in self.lines.iter().enumerate() {
                    ui.add_space(if i == 0 { 8.0 } else { 4.0 });
                    ui.add(egui::Label::new(RichText::new(tr_text(line)).color(pal.text)).wrap());
                }
                self.log_link = None;
                if let Some(at) = self.log_at.as_ref().filter(|_| self.failed) {
                    // 2.6 (12): the failure's entry in the log
                    ui.add_space(4.0);
                    let link = ui.link(tr!("Show in Log"));
                    self.log_link = Some(link.rect);
                    if link.clicked() {
                        *log_request = Some((at.clone(), "fix"));
                    }
                }
                ui.add_space(14.0);
                crate::style::buttons_right(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if primary_button(ui, tr!("Close"), true).clicked() {
                        close = true;
                    }
                    if !crate::phone::is_phone(ui.ctx()) && flat_button(ui, tr!("Show in folder"), !self.outputs.is_empty()).clicked() {
                        reveal_in_file_manager(&self.outputs[0]);
                    }
                });
            });
        open && !close
    }
}
