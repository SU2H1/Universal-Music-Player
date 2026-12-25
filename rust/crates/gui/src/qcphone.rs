//! APK 1.2 (issue #96, the user's report of 2026-12-14: "Quality check is a mess"): the
//! Quality Check page on a phone. The desktop page squeezed onto a phone cut its toolbar, the
//! sources' columns, the search field and the chips off at the right, and its table and
//! dashboard shared what was left. Here everything is one page that scrolls as a whole: the
//! title with More, the status line, Add Folder… and Add Files…, Scan with Refresh and
//! Settings…, the Quick scan switch with Clear, the sources as a card, the view switch, the
//! search field and the verdict chips, then the files as rows of three lines (verdict, name,
//! why) or the album and artist cards. A tap on a file opens its details as a page of their
//! own (`phone::full_page()`): verdict, why, facts, actions, graphs, lyrics and details.
//! Holding a file adds it to the files chosen (or leaves it out again), for More's entries
//! for the selected files. A child module of `app`, so it uses `App`'s own fields.

use super::*;

/// A file's row: three lines.
const ROW_H: f32 = 70.0;
/// A button's height on the page: big enough for a finger.
const BUTTON_H: f32 = 40.0;

impl App {
    /// The page on a phone, with the file's page over it while one is open.
    pub(super) fn page_phone(&mut self, ui: &mut Ui, pal: &Palette) {
        let scroll_to = self.scroll_to.take();
        let mut open: Option<String> = None;
        egui::ScrollArea::vertical().id_salt("qc-phone").auto_shrink([false, false]).show_viewport(ui, |ui, view| {
            // where the area shows, on the screen
            let origin = ui.max_rect().top();
            let shown = (origin + view.top(), origin + view.bottom());
            Frame::new().inner_margin(Margin { left: 12, right: 12, top: 0, bottom: 16 }).show(ui, |ui| {
                self.phone_head(ui, pal);
                ui.add_space(12.0);
                self.phone_buttons(ui, pal);
                ui.add_space(12.0);
                self.phone_sources(ui, pal);
                ui.add_space(14.0);
                self.phone_filters(ui, pal);
                if self.find_open {
                    ui.add_space(8.0);
                    self.find_bar(ui, pal);
                }
                ui.add_space(10.0);
                if self.view == View::Files {
                    open = self.phone_rows(ui, pal, shown, scroll_to);
                } else if !self.no_cards(ui, pal) {
                    let width = ui.available_width();
                    self.card_grid(ui, pal, width);
                }
            });
        });
        if let Some(p) = open {
            self.select_only(&p);
            self.phone_file = true;
        }
        if self.phone_file {
            let ctx = ui.ctx().clone();
            self.phone_file_page(&ctx, pal);
        }
    }

    /// More on a phone: the computer's More menu as the phone's rows of an icon and a label,
    /// without the keys and the entries a phone has no use for (`PHONE_LEAVES_OUT`).
    fn phone_more_menu(&mut self, ui: &mut Ui) {
        let mut act: Option<&'static str> = None;
        for (i, group) in MORE_MENU.iter().enumerate() {
            if i > 0 {
                crate::popmenu::sep(ui);
            }
            for (label, what) in group.iter() {
                if PHONE_LEAVES_OUT.contains(what) {
                    continue;
                }
                let icon = match *what {
                    "csv" | "json" => Icon::Folder,
                    "fix" | "fix-all" => Icon::Sparkle,
                    "lyrics" | "lyrics-all" => Icon::Lyrics,
                    "rescan" | "rescan-old" => Icon::Refresh,
                    "select-all" => Icon::Check,
                    "copy" => Icon::Note,
                    "find" => Icon::Search,
                    "summary" => Icon::Chart,
                    "problems" => Icon::Filter,
                    "all" => Icon::ListView,
                    _ => Icon::Trash,
                };
                if crate::popmenu::item(ui, icon, i18n::tr(label), true) {
                    act = Some(what);
                }
            }
        }
        if let Some(act) = act {
            ui.close();
            let ctx = ui.ctx().clone();
            self.more_action(act, &ctx);
        }
    }

    /// The title with More beside it, the status line, the note about outdated results and
    /// the scan's progress.
    fn phone_head(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Quality Check")).font(look::title(28.0)).color(pal.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = phone_icon_button(ui, Icon::More, tr!("More"), true);
                // (popping out as the phone's other menus do)
                crate::popmenu::menu(&more, false, |ui| self.phone_more_menu(ui));
            });
        });
        ui.add_space(2.0);
        self.status_line(ui, pal);
        let outdated = self.results.values().filter(|r| r.saved.as_ref().is_some_and(|s| s.outdated)).count();
        if outdated > 0 && !self.scanning {
            ui.add_space(4.0);
            let text = if outdated == 1 {
                tr!("1 saved result was made by older detection rules.").to_string()
            } else {
                tr!("{n} saved results were made by older detection rules.", n = outdated)
            };
            ui.add(egui::Label::new(RichText::new(text).color(warn_color(pal))).wrap());
            if small_button(ui, tr!("Re-scan them"), true, false).clicked() {
                self.rescan_outdated();
            }
        }
        if self.scanning && self.total > 0 {
            ui.add_space(6.0);
            progress(ui, self.done as f32 / self.total as f32, ui.available_width());
        }
    }

    /// Add Folder… and Add Files… side by side; Scan (Stop while a scan runs) across the rest
    /// of a row with Refresh and Settings…; the Quick scan switch with Clear at its right.
    fn phone_buttons(&mut self, ui: &mut Ui, _pal: &Palette) {
        let gap = 8.0;
        let w = ui.available_width();
        let half = ((w - gap) / 2.0).floor();
        let (mut folder, mut files) = (false, false);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            folder = wide_button(ui, Some(Icon::Folder), tr!("Add Folder…"), true, false, half, BUTTON_H).clicked();
            files = wide_button(ui, Some(Icon::Note), tr!("Add Files…"), true, false, half, BUTTON_H).clicked();
        });
        self.add_clicked(ui.ctx(), folder, files);
        ui.add_space(gap);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let scan_w = w - 2.0 * (ICON_W + gap);
            if self.scanning {
                if wide_button(ui, None, tr!("Stop"), true, true, scan_w, BUTTON_H).clicked() {
                    self.stop_scan();
                }
            } else if wide_button(ui, None, tr!("Scan"), true, true, scan_w, BUTTON_H).clicked() {
                self.start_scan(None, false);
            }
            let enabled = self.can_refresh();
            let refresh = phone_icon_button(ui, Icon::Refresh, tr!("Refresh: look for new, changed and removed files"), enabled);
            self.refresh_button = Some((refresh.rect, enabled));
            if refresh.clicked() {
                self.refresh_files();
            }
            if phone_icon_button(ui, Icon::Gear, tr!("Settings…"), true).clicked() {
                self.settings_win = Some(SettingsWindow::new(&self.cfg));
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let quick = tr!("Quick scan (first {seconds} s)", seconds = g(self.cfg.quick_scan_seconds));
            switch(ui, &mut self.quick, &quick);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if flat_button(ui, tr!("Clear"), !self.scanning).clicked() {
                    self.clear();
                }
            });
        });
    }

    /// Sources to scan as a card: each source's path, and under it its kind, its audio files
    /// and how many are fake or suspicious. A tap chooses a source (again: none), holding one
    /// adds it to the sources chosen, and Remove at the card's top removes them.
    fn phone_sources(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut remove = false;
        let mut tapped: Option<(String, bool)> = None;
        Frame::new().fill(pal.lcd).corner_radius(10).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Sources to scan")).font(look::title(13.5)).color(pal.text));
                if !self.sources.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        remove = small_button(ui, tr!("Remove"), !self.source_sel.is_empty(), true).clicked();
                    });
                }
            });
            if self.sources.is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(secondary(
                        tr!("Nothing added yet. Tap “Add Folder…” or “Add Files…”: the files found are listed below straight away, then tap Scan."),
                        pal,
                    ))
                    .wrap(),
                );
                return;
            }
            ui.add_space(4.0);
            let w = ui.available_width();
            for s in &self.sources {
                let files = self.source_files.get(&s.path).map(Vec::as_slice).unwrap_or(&[]);
                let listing = self.listing.contains_key(&s.path);
                let empty = files.is_empty() && !listing;
                let (count, color) = if listing {
                    (tr!("{n} so far…", n = files.len()), pal.secondary)
                } else if empty {
                    let why = if s.is_dir {
                        tr!("no audio files found")
                    } else {
                        tr!("not an audio file (check Settings → Scanning → File extensions)")
                    };
                    (why.to_string(), error_color(pal))
                } else {
                    (count(files.len(), n_!("1 file"), n_!("{n} files")), pal.secondary)
                };
                let done: Vec<&FileResult> = files.iter().filter_map(|f| self.results.get(f)).collect();
                let probs = done.iter().filter(|r| r.is_problem()).count();
                let mut line = format!("{}  ·  {count}", if s.is_dir { tr!("Folder") } else { tr!("File") });
                if !done.is_empty() && !listing {
                    line = format!("{line}  ·  {} {}", tr!("Fake / suspicious"), tr!("{n} of {total}", n = probs, total = done.len()));
                }
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let p = ui.painter();
                if self.source_sel.contains(&s.path) {
                    p.rect_filled(rect, CornerRadius::same(8), mix(pal.lcd, pal.text, 0.1));
                } else if resp.is_pointer_button_down_on() {
                    p.rect_filled(rect, CornerRadius::same(8), mix(pal.lcd, pal.text, 0.05));
                }
                let path_color = if empty { error_color(pal) } else { pal.text };
                let g = crate::pages::elided(ui, &s.path, look::text(14.0), path_color, w - 16.0);
                p.galley(pos2(rect.left() + 8.0, rect.top() + 5.0), g, path_color);
                let g = crate::pages::elided(ui, &line, look::text(12.5), color, w - 16.0);
                p.galley(pos2(rect.left() + 8.0, rect.top() + 26.0), g, color);
                if resp.long_touched() || resp.secondary_clicked() {
                    tapped = Some((s.path.clone(), true));
                } else if resp.clicked() {
                    tapped = Some((s.path.clone(), false));
                }
            }
        });
        if let Some((c, held)) = tapped {
            if held {
                if !self.source_sel.remove(&c) {
                    self.source_sel.insert(c);
                }
            } else if self.source_sel.len() == 1 && self.source_sel.contains(&c) {
                self.source_sel.clear();
            } else {
                self.source_sel = [c].into();
            }
        }
        if remove {
            self.remove_sources();
        }
    }

    /// The view switch, the card options (rings, sort) and the album or artist shown, the
    /// search field across the page, and the verdict chips, wrapped.
    fn phone_filters(&mut self, ui: &mut Ui, pal: &Palette) {
        let views = [View::Files, View::Album, View::Artist];
        let now = views.iter().position(|v| *v == self.view).unwrap_or(0);
        if let Some(i) = segmented(ui, "qc-view", &views.map(|v| i18n::tr(v.label())), now, false) {
            self.switch_view(views[i]);
        }
        if self.view != View::Files {
            ui.add_space(8.0);
            let before = (self.cfg.card_label.clone(), self.cfg.group_sort.clone());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                ui.label(secondary(tr!("Rings show"), pal));
                egui::ComboBox::from_id_salt("ring").selected_text(i18n::tr(&self.cfg.card_label)).show_ui(ui, |ui| {
                    for c in [n_!("Percentage"), n_!("Songs (x of n)")] {
                        ui.selectable_value(&mut self.cfg.card_label, c.to_string(), i18n::tr(c));
                    }
                });
                ui.label(secondary(tr!("Sort"), pal));
                egui::ComboBox::from_id_salt("gsort").selected_text(i18n::tr(&self.cfg.group_sort)).show_ui(ui, |ui| {
                    for c in [n_!("Most fake first"), n_!("Name")] {
                        ui.selectable_value(&mut self.cfg.group_sort, c.to_string(), i18n::tr(c));
                    }
                });
            });
            if before != (self.cfg.card_label.clone(), self.cfg.group_sort.clone()) {
                self.groups_dirty = true;
                self.save_settings();
            }
        }
        if let Some(gf) = &self.group_filter {
            ui.add_space(8.0);
            let label = if gf.mode == GroupMode::Album { tr!("Back to albums") } else { tr!("Back to artists") };
            let title = gf.label();
            let back = back_link(ui, label).clicked();
            ui.add(egui::Label::new(RichText::new(title).font(look::title(13.5)).color(pal.text)).wrap());
            if back {
                self.close_group(true);
            }
        }
        ui.add_space(10.0);
        let search = egui::TextEdit::singleline(&mut self.search)
            .id(egui::Id::unique("qc-search"))
            .hint_text(tr!("Search"))
            .desired_width(ui.available_width())
            .margin(Margin { left: 10, right: crate::phone::CLEAR_ROOM, top: 9, bottom: 9 });
        let r = ui.add(search);
        let cleared = crate::phone::clear_button(ui, &r, &mut self.search);
        if r.changed() || cleared {
            self.rows_dirty = true;
            self.groups_dirty = true;
        }
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let c = self.counts();
            for (i, v) in VERDICT_ORDER.iter().enumerate() {
                let color = pal.verdict(*v);
                let count = if self.results.is_empty() { None } else { Some(c[i]) };
                if chip(ui, verdict_label(*v), count, color, self.show[i]).clicked() {
                    self.show[i] = !self.show[i];
                    self.rows_dirty = true;
                }
            }
        });
    }

    /// The files: a row each, of three lines (the verdict in its colour with the claimed and
    /// the real resolution at the right, the file's name, why), drawn only where the page shows
    /// (`shown`: the screen's top and bottom of it). Returns the file tapped.
    fn phone_rows(&mut self, ui: &mut Ui, pal: &Palette, shown: (f32, f32), scroll_to: Option<usize>) -> Option<String> {
        let n = self.rows.len();
        if n == 0 {
            if !self.results.is_empty() || self.rows_hidden() > 0 {
                let text = tr!("No files match the current filters. Turn on more verdicts above, or clear the search.");
                ui.add(egui::Label::new(secondary(text, pal)).wrap());
            }
            return None;
        }
        let running = if self.scanning { self.mark_running() } else { HashSet::new() };
        let w = ui.available_width();
        let (all, _) = ui.allocate_exact_size(vec2(w, n as f32 * ROW_H), Sense::hover());
        if let Some(i) = scroll_to.filter(|i| *i < n) {
            let r = Rect::from_min_size(pos2(all.left(), all.top() + i as f32 * ROW_H), vec2(w, ROW_H));
            ui.scroll_to_rect(r, Some(Align::Center));
        }
        let first = (((shown.0 - all.top()) / ROW_H).floor().max(0.0) as usize).min(n);
        let last = (((shown.1 - all.top()) / ROW_H).ceil().max(0.0) as usize).min(n);
        let mut tapped: Option<String> = None;
        let mut held: Option<String> = None;
        for i in first..last {
            let rect = Rect::from_min_size(pos2(all.left(), all.top() + i as f32 * ROW_H), vec2(w, ROW_H));
            let resp = ui.interact(rect, ui.scope_id().with(("qc-row", i)), Sense::click());
            let path = &self.rows[i];
            let (texts, color) = self.row_texts(path, &running);
            let color = on_page(self.results.get(path).map(|r| pal.verdict(r.verdict)).unwrap_or(color), pal);
            let p = ui.painter();
            let face = rect.shrink2(vec2(0.0, 2.0));
            if self.selection.contains(path) {
                p.rect_filled(face, CornerRadius::same(10), pal.selection);
            } else if resp.is_pointer_button_down_on() {
                p.rect_filled(face, CornerRadius::same(10), pal.row_hover);
            } else if i + 1 < n {
                p.hline(rect.x_range().shrink(10.0), rect.bottom() - 0.5, Stroke::new(0.5, pal.separator));
            }
            let x = rect.left() + 10.0;
            let inner = w - 20.0;
            // the verdict, with the resolution claimed and the real one at the right
            let res = if texts[2].is_empty() { String::new() } else { format!("{} → {}", texts[2], texts[3]) };
            let res_g = crate::pages::elided(ui, &res, look::text(12.0), pal.secondary, inner * 0.55);
            let res_w = if res.is_empty() { 0.0 } else { res_g.size().x + 10.0 };
            let y = rect.top() + 9.0;
            p.circle_filled(pos2(x + 4.0, y + 8.0), 4.5, color);
            let g = crate::pages::elided(ui, &texts[0], look::title(12.5), color, inner - 14.0 - res_w);
            p.galley(pos2(x + 14.0, y), g, color);
            if !res.is_empty() {
                p.galley(pos2(rect.right() - 10.0 - res_g.size().x, y + 1.0), res_g, pal.secondary);
            }
            let g = crate::pages::elided(ui, &texts[6], look::text(14.5), pal.text, inner);
            p.galley(pos2(x, rect.top() + 28.0), g, pal.text);
            let g = crate::pages::elided(ui, &texts[1], look::text(12.5), pal.secondary, inner);
            p.galley(pos2(x, rect.top() + 49.0), g, pal.secondary);
            if resp.long_touched() || resp.secondary_clicked() {
                held = Some(path.clone());
            } else if resp.clicked() {
                tapped = Some(path.clone());
            }
        }
        if let Some(p) = held {
            // a file held is chosen too, or left out again (for More's entries for the files chosen)
            if !self.selection.remove(&p) {
                self.selection.insert(p.clone());
                self.current = Some(p.clone());
            }
            self.anchor = self.rows.iter().position(|r| *r == p);
        }
        tapped
    }

    /// How many listed files the verdict chips and the search hide.
    fn rows_hidden(&self) -> usize {
        self.all_files().len().saturating_sub(self.rows.len())
    }

    /// The chosen file's page: its verdict and name, why, the facts, its actions, the graphs
    /// and lyrics, and the details. Back (or the back gesture, or a swipe to the right) leaves.
    fn phone_file_page(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(cur) = self.current.clone() else {
            self.phone_file = false;
            return;
        };
        let r = self.results.get(&cur).cloned();
        // a window opened from the page (Fix, lyrics, a question) stands over it
        let under = self.fix_win.as_ref().is_some_and(|w| !w.hidden)
            || self.lyrics_win.is_some()
            || self.confirm.is_some()
            || self.info.is_some()
            || self.settings_win.is_some()
            || self.summary.is_some();
        let page = crate::phone::full_page(ctx, pal, "qc-file", tr!("Details"), under, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let (text, color) = match &r {
                Some(r) => (verdict_label(r.verdict).to_string(), pal.verdict(r.verdict)),
                None => (i18n::tr(PENDING_LABEL).to_string(), hex(PENDING_COLOR)),
            };
            badge(ui, &text, color);
            ui.add(egui::Label::new(RichText::new(file_name(&cur)).font(look::title(17.0)).color(pal.text)).wrap());
            ui.add(egui::Label::new(RichText::new(parent(&cur)).font(look::text(12.5)).color(pal.secondary)).wrap());
            let why = match &r {
                Some(r) if r.summary.is_empty() => tr_text(&r.reasons.first().cloned().unwrap_or_default()),
                Some(r) => tr_text(&r.summary),
                None if self.scanning => tr!("Waiting in the scan queue…").into(),
                None => tr!("This file will be analysed when you press Scan.").into(),
            };
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(why).font(look::text(15.0)).color(pal.text)).wrap());
            ui.add_space(8.0);
            // the facts, a name and its value a row
            let facts = self.facts(r.as_ref());
            Frame::new().fill(pal.lcd).corner_radius(10).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("qc-phone-facts").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                    for (k, v) in &facts {
                        ui.label(RichText::new(i18n::tr(k)).font(look::text(13.0)).color(pal.secondary));
                        ui.add(egui::Label::new(RichText::new(v).font(look::text(13.0)).color(pal.text)).wrap());
                        ui.end_row();
                    }
                });
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let fixable = r.as_ref().is_some_and(|r| FIXABLE_VERDICTS.contains(&r.verdict));
                if wide_button(ui, None, tr!("Fix to real resolution…"), fixable && !self.scanning, false, 0.0, BUTTON_H).clicked() {
                    self.fix_selected();
                }
                if wide_button(ui, None, tr!("Get lyrics…"), true, false, 0.0, BUTTON_H).clicked() {
                    self.lyrics_selected();
                }
                if wide_button(ui, None, tr!("Copy Path"), true, false, 0.0, BUTTON_H).clicked() {
                    let ctx = ui.ctx().clone();
                    self.copy_paths(&ctx);
                }
                if wide_button(ui, None, tr!("Re-scan"), !self.scanning, false, 0.0, BUTTON_H).clicked() {
                    self.rescan_selected();
                }
            });
            ui.add_space(12.0);
            // the graphs (or the lyrics) at a phone's size
            let w = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(vec2(w, 300.0), Sense::hover());
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)), |ui| {
                self.dashboard_plots(ui, pal, r.as_ref(), Some(&cur));
            });
            ui.add_space(14.0);
            ui.label(heading_text(tr!("Details"), pal));
            let text = self.details(r.as_ref(), Some(&cur));
            ui.add(egui::Label::new(RichText::new(text).font(look::text(13.0)).color(pal.text)).wrap());
            ui.add_space(20.0);
        });
        if page.back {
            self.phone_file = false;
        }
    }
}

/// An icon button of the page's rows: as tall as its other buttons.
const ICON_W: f32 = 44.0;

fn phone_icon_button(ui: &mut Ui, icon: Icon, tip: &str, enabled: bool) -> egui::Response {
    let pal = look::current(ui.ctx());
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(ICON_W, BUTTON_H), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    if ui.is_rect_visible(rect) {
        let fill = if enabled && resp.is_pointer_button_down_on() { mix(pal.lcd, pal.text, 0.14) } else { pal.lcd };
        ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
        let color = if enabled { pal.text } else { pal.disabled };
        icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(22.0, 22.0)), icon, color);
    }
    resp
}
