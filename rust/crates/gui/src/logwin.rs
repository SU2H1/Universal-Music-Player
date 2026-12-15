//! Show Log… and Copy Diagnostic Information (2.6, item 12 of docs/player-spec.md), in
//! Settings under About; the Tk app's `realhires/player_log.py`.
//!
//! The log itself is `realhires::applog` (shared with the Python app, which writes the
//! same files).  `LogWindow` shows it as it grows, like a terminal: the last entries when
//! it opens, then every half second what either app wrote since (`applog::Follower`),
//! following the end while the view is there.  Its level filter (Errors, Warnings,
//! Everything) chooses the entries shown, Copy puts them on the clipboard, and Open Log
//! Folder opens the folder.  Copy Diagnostic Information puts the version, the system,
//! FFmpeg, the sound output and the last errors on the clipboard, for an issue.
//!
//! 2.6, 1z: a click on a playback error in the LCD opens the window at that error's entry
//! (`Player::show_playback_error()`, `LogWindow::show_entry()`): the entry is marked and
//! scrolled into view.

use std::time::{Duration, Instant};

use eframe::egui::{self, text::CCursor, text::LayoutJob, Align, Align2, FontId, RichText, TextFormat};
use realhires::applog::{self, Entry};
use realhires::{n_, tr};

use crate::look::Palette;
use crate::player::Player;
use crate::phone::PhonePage;

/// How often the window looks for new entries.
pub const POLL: Duration = Duration::from_millis(500);
/// For how many frames the view scrolls to a marked entry (1z).
const JUMP_FRAMES: u8 = 3;
/// How long a Copy button says "Copied".
pub const COPIED: Duration = Duration::from_millis(1500);
/// The filter's choices (`applog::FILTERS`), translated when shown.
pub const FILTER_LABELS: [&str; 3] = [n_!("Errors"), n_!("Warnings"), n_!("Everything")];

/// The Show Log window.
pub struct LogWindow {
    pub follower: applog::Follower,
    pub entries: Vec<Entry>,
    /// The filter: an index of `applog::FILTERS` (Everything when it opens).
    pub choice: usize,
    polled: Instant,
    /// What Copy put on the clipboard last, and when (it says "Copied" for a moment).
    pub copied: Option<(String, Instant)>,
    /// The shown entries as one coloured text (made again when they change), and whether it is
    /// the phone's (wrapped, each entry a line of its time and source over its message).
    job: Option<(bool, LayoutJob)>,
    /// Where the marked entry (1z) lies in the phone's text: its first and last character.
    mark_span: Option<(usize, usize)>,
    /// Where Copy, Open Log Folder and the filter's segments were drawn (tests).
    pub buttons: Vec<(&'static str, egui::Rect)>,
    /// 1z: (time, source) of the entry shown marked, its index among the entries shown
    /// (None: not among them), whether the view still has to scroll to it, and where it was
    /// drawn last (tests)
    pub mark: Option<(String, String)>,
    pub marked: Option<usize>,
    jump: u8,
    pub marked_rect: Option<egui::Rect>,
}

impl LogWindow {
    pub fn new(dir: Option<std::path::PathBuf>) -> Self {
        let mut follower = applog::Follower::new(dir);
        let entries = follower.start();
        LogWindow {
            follower,
            entries,
            choice: 2,
            polled: Instant::now(),
            copied: None,
            job: None,
            mark_span: None,
            buttons: Vec::new(),
            mark: None,
            marked: None,
            jump: 0,
            marked_rect: None,
        }
    }

    /// Mark the entry written at `time` by `source` and scroll to it (2.6, 1z); returns its
    /// index among the entries shown (None when it is not among them).
    pub fn show_entry(&mut self, time: &str, source: &str) -> Option<usize> {
        self.poll(); // (it may have been written since the last look)
        self.mark = Some((time.to_string(), source.to_string()));
        self.job = None;
        self.jump = JUMP_FRAMES;
        self.find_mark()
    }

    fn find_mark(&mut self) -> Option<usize> {
        self.marked = self.mark.as_ref().and_then(|(t, s)| applog::find_entry(&self.shown(), t, s));
        self.marked
    }

    pub fn filter(&self) -> &'static str {
        applog::FILTERS[self.choice.min(applog::FILTERS.len() - 1)]
    }

    pub fn set_filter(&mut self, choice: usize) {
        self.choice = choice.min(applog::FILTERS.len() - 1);
        self.job = None;
        self.jump = if self.mark.is_some() { JUMP_FRAMES } else { 0 };
    }

    pub fn shown(&self) -> Vec<Entry> {
        applog::shown(&self.entries, self.filter())
    }

    /// Take what was written since; returns how many entries came.
    pub fn poll(&mut self) -> usize {
        self.polled = Instant::now();
        let new = self.follower.poll();
        if new.is_empty() {
            return 0;
        }
        let n = new.len();
        self.entries.extend(new);
        let over = self.entries.len().saturating_sub(applog::MAX_SHOWN);
        self.entries.drain(..over);
        self.job = None;
        n
    }

    /// The entries shown, as the log holds them (Copy).
    pub fn copy_text(&self) -> String {
        applog::entries_text(&self.shown())
    }

    fn job(&mut self, pal: &Palette) -> LayoutJob {
        if let Some((false, j)) = &self.job {
            return j.clone();
        }
        let font = FontId::monospace(12.0);
        let mut job = LayoutJob::default();
        let marked = self.find_mark();
        for (i, e) in self.shown().into_iter().enumerate() {
            let text = e.text() + "\n";
            let color = match e.level.as_str() {
                applog::ERROR => pal.verdict_error,
                applog::WARNING => pal.verdict_suspicious,
                _ => pal.text,
            };
            // 1z: the entry a playback error links to has the selection's colour behind it
            let background = if marked == Some(i) { pal.selection } else { egui::Color32::TRANSPARENT };
            let format = |color| TextFormat { font_id: font.clone(), color, background, ..Default::default() };
            let (time, rest) = text.split_at(23.min(text.len()));
            job.append(time, 0.0, format(pal.secondary));
            job.append(rest, 0.0, format(color));
        }
        self.job = Some((false, job.clone()));
        job
    }

    /// The phone's text of the entries shown (the user's report on 1.0 of 2026-12-14, "Why is
    /// log this ugly thing": the desktop's lines, one per entry, ran off both edges of a phone):
    /// each entry its day, time and source in small grey letters over its message in its
    /// level's colour, wrapped to the sheet, a small gap between entries.
    fn phone_job(&mut self, pal: &Palette) -> LayoutJob {
        if let Some((true, j)) = &self.job {
            return j.clone();
        }
        let (small, text) = (FontId::proportional(11.5), FontId::proportional(13.5));
        let mut job = LayoutJob::default();
        let marked = self.find_mark();
        self.mark_span = None;
        let mut chars = 0usize;
        for (i, e) in self.shown().into_iter().enumerate() {
            // (errors in red: the desktop's grey of an ERROR verdict read as greyed out here)
            let color = match e.level.as_str() {
                applog::ERROR => crate::style::on_page(pal.verdict_fake_lossless, pal),
                applog::WARNING => pal.verdict_suspicious,
                _ => pal.text,
            };
            let background = if marked == Some(i) { pal.selection } else { egui::Color32::TRANSPARENT };
            // "2026-12-14 16:40:24.123" → "12-14 16:40:24"
            let when = e.time.get(5..19).unwrap_or(&e.time);
            let head = format!("{when}  {}\n", e.source);
            let body = format!("{}\n", e.message);
            let start = chars;
            chars += head.chars().count() + body.chars().count();
            if marked == Some(i) {
                self.mark_span = Some((start, chars));
            }
            job.append(&head, 0.0, TextFormat { font_id: small.clone(), color: pal.secondary, background, ..Default::default() });
            job.append(&body, 0.0, TextFormat { font_id: text.clone(), color, background, ..Default::default() });
            job.append("\n", 0.0, TextFormat { font_id: FontId::proportional(5.0), ..Default::default() });
            chars += 1;
        }
        self.job = Some((true, job.clone()));
        job
    }
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Open a folder in the file manager (in the tests only recorded: `OPENED`).
fn open_dir(dir: &str) {
    #[cfg(test)]
    OPENED.with(|o| o.borrow_mut().push(dir.to_string()));
    #[cfg(not(test))]
    crate::style::open_with_default_app(dir);
}

#[cfg(test)]
thread_local! {
    /// The folders Open Log Folder opened on this thread (tests).
    pub static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The note under the entries on a phone: without the folder, which lies in the app's own
/// storage there (Share Log… hands the files out).
fn phone_note(w: &LogWindow) -> String {
    if w.entries.is_empty() {
        tr!("Nothing has been written to the log yet.").to_string()
    } else {
        tr!(
            "{shown} of the last {total} entries are shown. The log is kept for {days} days.",
            shown = thousands(w.shown().len()),
            total = thousands(w.entries.len()),
            days = applog::KEEP_DAYS
        )
    }
}

/// The note under the entries.
fn note(w: &LogWindow) -> String {
    let folder = w.follower.folder().to_string_lossy().into_owned();
    if w.entries.is_empty() {
        tr!("Nothing has been written to the log yet. It is kept in {folder}.", folder = folder)
    } else {
        tr!(
            "{shown} of the last {total} entries are shown. The log is kept in {folder} for {days} days.",
            shown = thousands(w.shown().len()),
            total = thousands(w.entries.len()),
            folder = folder,
            days = applog::KEEP_DAYS
        )
    }
}

impl Player {
    /// Settings → Show Log…: the log window (it stays as it is when it is open already).
    pub fn show_log(&mut self) {
        if self.log_win.is_none() {
            self.log_win = Some(LogWindow::new(None));
        }
    }

    /// The log window at the entry written at `time` by `source` (2.6, 1z).
    pub fn show_log_at(&mut self, time: &str, source: &str) -> Option<usize> {
        self.show_log();
        self.log_win.as_mut().and_then(|w| w.show_entry(time, source))
    }

    /// Show in Log beside a song that failed in Download synced lyrics or Fix (2.6, 12): the
    /// log window at the newest entry of `source` written at or before `moment` (an
    /// `applog::stamp()`), at its end when there is none.
    pub fn show_log_before(&mut self, moment: &str, source: &str) -> Option<usize> {
        self.show_log();
        let w = self.log_win.as_mut()?;
        w.poll();
        let time = w.entries.iter().rev().find(|e| e.source == source && e.time.as_str() <= moment)?.time.clone();
        w.show_entry(&time, source)
    }

    /// A click on the playback error in the LCD (2.6, 1z): the log at its entry (at the end
    /// when it was not logged).
    pub fn show_playback_error(&mut self) {
        let entry = self.message_entry.clone();
        if entry.is_empty() {
            self.show_log();
        } else {
            self.show_log_at(&entry, "playback");
        }
    }

    /// The text of Copy Diagnostic Information.
    pub fn diagnostic_text(&self) -> String {
        applog::diagnostic_text(Some(&self.scanner.cfg.output_device))
    }

    /// Settings → Copy Diagnostic Information: the text on the clipboard.
    pub fn copy_diagnostics(&mut self, ctx: &egui::Context) -> String {
        let text = self.diagnostic_text();
        ctx.copy_text(text.clone());
        self.diag_copied = Some(Instant::now());
        text
    }

    /// Open Log Folder (made when it does not exist yet); returns the folder. On Android, Share
    /// Log…: Android's share sheet with the log's files (`android::share_logs()`), since the
    /// folder lies in the app's own storage, which no file manager opens.
    pub fn open_log_folder(&mut self) -> std::path::PathBuf {
        let dir = self.log_win.as_ref().map(|w| w.follower.folder()).unwrap_or_else(applog::current_folder);
        #[cfg(target_os = "android")]
        let failed = crate::android::share_logs(&dir).err().map(|e| tr!("The log could not be shared: {error}", error = e));
        #[cfg(not(target_os = "android"))]
        let failed = match std::fs::create_dir_all(&dir) {
            Ok(()) => {
                open_dir(&dir.to_string_lossy());
                None
            }
            Err(e) => Some(tr!("The log folder {folder} could not be opened: {error}", folder = dir.display(), error = e)),
        };
        if let Some(text) = failed {
            if let Some(w) = self.log_win.as_mut() {
                w.copied = Some((text, Instant::now() + Duration::from_secs(3600)));
            }
        }
        dir
    }
}

/// Save to Downloads on the phone: the log in one text file in the Downloads folder, and the
/// sentence that says where it went (or why it could not be saved).
fn save_to_downloads(dir: &std::path::Path) -> String {
    let name = format!("Universal Music Player log {}.txt", chrono::Local::now().format("%Y-%m-%d %H-%M"));
    #[cfg(target_os = "android")]
    let saved = crate::android::save_logs(dir, &name);
    #[cfg(not(target_os = "android"))]
    let saved: Result<String, String> = {
        let _ = (dir, &name);
        Err("only the phone saves to Downloads".into())
    };
    match saved {
        Ok(place) => tr!("Saved to {place}", place = place),
        Err(e) => tr!("The log could not be saved: {error}", error = e),
    }
}

/// The Show Log window, when it is open.
pub fn log_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) {
    let Some(mut w) = p.log_win.take() else { return };
    if w.polled.elapsed() >= POLL {
        w.poll();
    }
    ctx.request_repaint_after(POLL);
    if crate::phone::is_phone(ctx) {
        return phone_log_window(p, ctx, pal, w);
    }
    let mut open = true;
    let mut open_folder = false;
    let screen = ctx.content_rect();
    let width = (screen.width() - 40.0).clamp(360.0, 900.0);
    let height = (screen.height() - 80.0).clamp(240.0, 640.0);
    w.buttons.clear();
    egui::Window::new(tr!("Log"))
        .id(egui::Id::unique("player-log-window"))
        
        .collapsible(false)
        .resizable(true)
        .default_size([width, height])
        .max_width(screen.width() - 20.0)
        .max_height(screen.height() - 20.0)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .phone_page(ctx, &mut open, tr!("Log"))
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let labels: Vec<&str> = FILTER_LABELS.iter().map(|l| realhires::i18n::tr(l)).collect();
                let before = ui.cursor().min;
                if let Some(i) = crate::style::segmented(ui, "log-filter", &labels, w.choice, false) {
                    w.set_filter(i);
                }
                w.buttons.push(("filter", egui::Rect::from_min_max(before, ui.min_rect().max)));
                ui.add_space(12.0);
                let copied = w.copied.as_ref().is_some_and(|(t, at)| at.elapsed() < COPIED && !t.is_empty());
                let r = crate::style::flat_button(ui, if copied { tr!("Copied") } else { tr!("Copy") }, true);
                w.buttons.push(("Copy", r.rect));
                if r.clicked() {
                    let text = w.copy_text();
                    ui.ctx().copy_text(text.clone());
                    w.copied = Some((text, Instant::now()));
                }
                let r = crate::style::flat_button(ui, tr!("Open Log Folder"), true);
                w.buttons.push(("Open Log Folder", r.rect));
                open_folder = r.clicked();
            });
            ui.add_space(8.0);
            let job = w.job(pal);
            let list_h = (ui.available_height() - 40.0).max(120.0);
            let marked = w.marked;
            let start: usize = marked.map(|m| w.shown()[..m].iter().map(|e| e.text().chars().count() + 1).sum()).unwrap_or(0);
            let mut marked_rect = None;
            egui::Frame::new().fill(pal.field).corner_radius(6).inner_margin(8).show(ui, |ui| {
                egui::ScrollArea::both()
                    .id_salt("log-entries")
                    // (1z: not while an entry is marked, so the view stays at it)
                    .stick_to_bottom(marked.is_none())
                    .auto_shrink([false, false])
                    .max_height(list_h)
                    .show(ui, |ui| {
                        let galley = marked.map(|_| ui.fonts_mut(|f| f.layout_job(job.clone())));
                        let r = ui.add(egui::Label::new(job).selectable(true).extend());
                        if let (Some(g), Some(m)) = (galley, marked) {
                            // the marked entry's first and last lines, in the window's coordinates
                            let lines = w.shown()[m].text().chars().count();
                            let a = g.pos_from_cursor(CCursor::new(start));
                            let b = g.pos_from_cursor(CCursor::new(start + lines));
                            let rect = egui::Rect::from_min_max(r.rect.min + a.min.to_vec2(), r.rect.min + b.max.to_vec2());
                            if w.jump > 0 {
                                // (a few frames: a window that has just opened is laid out first)
                                ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
                                w.jump -= 1;
                            }
                            marked_rect = Some(rect);
                        }
                    });
            });
            w.marked_rect = marked_rect;
            if w.jump > 0 {
                ui.ctx().request_repaint();
            }
            ui.add_space(6.0);
            let text = match &w.copied {
                // an Open Log Folder error stays (its time lies ahead)
                Some((t, at)) if *at > Instant::now() => t.clone(),
                _ => note(&w),
            };
            ui.add(egui::Label::new(RichText::new(text).small().color(pal.secondary)).wrap());
        });
    if open_folder {
        p.log_win = Some(w);
        p.open_log_folder();
        return;
    }
    if open {
        p.log_win = Some(w);
    }
}

/// The Log on a phone, a page of its own over the whole screen (the user's report on 1.0 of
/// 2026-12-14, "Why is log this ugly thing": the desktop window squeezed into a sheet cut every
/// line off at both edges and scrolled its filter under its title; then, of the sheet that
/// followed, "Make it like full screen not pop up please"): Back and the title as a page has
/// them, the filter, Copy and Share Log… (Open Log Folder where there is a file manager), the
/// entries wrapped to the screen (`LogWindow::phone_job()`), newest at the foot, and the note.
/// Back, Android's back gesture (`Player::phone_back()`) and Esc close it.
fn phone_log_window(p: &mut Player, ctx: &egui::Context, pal: &Palette, mut w: LogWindow) {
    let mut open = true;
    let mut open_folder = false;
    let mut save = false;
    let screen = ctx.viewport_rect();
    let safe = ctx.content_rect();
    w.buttons.clear();
    egui::Area::new(egui::Id::unique("phone-log-page"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .constrain(false)
        .show(ctx, |ui| {
            // (the page under it is neither seen nor tapped)
            let (all, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter().rect_filled(all, 0.0, pal.bg);
            // (the other pages' places: Back 8 points in, in a bar TOP_BAR tall, the rest 12 in)
            let bar = egui::Rect::from_min_size(egui::pos2(safe.left() + 8.0, safe.top()), egui::vec2(40.0, crate::phone::TOP_BAR));
            ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(Align::Center)), |ui| {
                let r = crate::icons::button(ui, crate::icons::Icon::Back, 40.0, false, true, tr!("Back"));
                w.buttons.push(("back", r.rect));
                if r.clicked() {
                    open = false;
                }
            });
            let inner = egui::Rect::from_min_max(egui::pos2(safe.left() + 12.0, bar.bottom()), egui::pos2(safe.right() - 12.0, safe.bottom() - 10.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(Align::Min)), |ui| {
                let title = ui.label(RichText::new(tr!("Log")).font(crate::look::title(28.0)).color(pal.text));
                w.buttons.push(("title", title.rect));
                ui.add_space(10.0);
                let labels: Vec<&str> = FILTER_LABELS.iter().map(|l| realhires::i18n::tr(l)).collect();
                ui.horizontal_wrapped(|ui| {
                    let before = ui.cursor().min;
                    if let Some(i) = crate::style::segmented(ui, "log-filter", &labels, w.choice, false) {
                        w.set_filter(i);
                    }
                    w.buttons.push(("filter", egui::Rect::from_min_max(before, ui.min_rect().max)));
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let copied = w.copied.as_ref().is_some_and(|(t, at)| at.elapsed() < COPIED && !t.is_empty());
                    let r = crate::style::flat_button(ui, if copied { tr!("Copied") } else { tr!("Copy") }, true);
                    w.buttons.push(("Copy", r.rect));
                    if r.clicked() {
                        let text = w.copy_text();
                        ui.ctx().copy_text(text.clone());
                        w.copied = Some((text, Instant::now()));
                    }
                    let label = if cfg!(target_os = "android") { tr!("Share Log…") } else { tr!("Open Log Folder") };
                    let r = crate::style::flat_button(ui, label, true);
                    w.buttons.push(("Open Log Folder", r.rect));
                    open_folder = r.clicked();
                    if cfg!(target_os = "android") {
                        let r = crate::style::flat_button(ui, tr!("Save to Downloads"), true);
                        w.buttons.push(("Save", r.rect));
                        save = r.clicked();
                    }
                });
                ui.add_space(10.0);
                let text = match &w.copied {
                    // an error of Share Log… and the answer of Save to Downloads stay (their time
                    // lies ahead)
                    Some((t, at)) if *at > Instant::now() => t.clone(),
                    _ => phone_note(&w),
                };
                let note = ui.painter().layout(text.clone(), FontId::proportional(12.0), pal.secondary, ui.available_width());
                let list_h = (ui.available_height() - note.size().y - 28.0).max(120.0);
                let mut job = w.phone_job(pal);
                let marked = w.marked;
                let span = w.mark_span;
                let mut marked_rect = None;
                egui::Frame::new().fill(pal.field).corner_radius(10).inner_margin(10).show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("log-entries")
                        .stick_to_bottom(marked.is_none())
                        .auto_shrink([false, false])
                        .max_height(list_h)
                        .min_scrolled_height(list_h)
                        .show(ui, |ui| {
                            job.wrap.max_width = ui.available_width();
                            let galley = span.map(|_| ui.fonts_mut(|f| f.layout_job(job.clone())));
                            let r = ui.add(egui::Label::new(job).selectable(true).wrap());
                            if let (Some(g), Some((a, b))) = (galley, span) {
                                let a = g.pos_from_cursor(CCursor::new(a));
                                let b = g.pos_from_cursor(CCursor::new(b.saturating_sub(1)));
                                let rect = egui::Rect::from_min_max(r.rect.min + a.min.to_vec2(), r.rect.min + egui::vec2(r.rect.width(), b.max.y));
                                if w.jump > 0 {
                                    ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
                                    w.jump -= 1;
                                }
                                marked_rect = Some(rect);
                            }
                        });
                });
                w.marked_rect = marked_rect;
                if w.jump > 0 {
                    ui.ctx().request_repaint();
                }
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(text).size(12.0).color(pal.secondary)).wrap());
            });
        });
    if save {
        w.copied = Some((save_to_downloads(&w.follower.folder()), Instant::now() + Duration::from_secs(3600)));
    }
    if open_folder {
        p.log_win = Some(w);
        p.open_log_folder();
        return;
    }
    if open {
        p.log_win = Some(w);
    }
}
