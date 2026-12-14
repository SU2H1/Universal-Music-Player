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
use crate::phone::PhoneSheet;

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
    /// The shown entries as one coloured text (made again when they change).
    job: Option<LayoutJob>,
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
        if let Some(j) = &self.job {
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
        self.job = Some(job.clone());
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

    /// Open Log Folder (made when it does not exist yet); returns the folder.
    pub fn open_log_folder(&mut self) -> std::path::PathBuf {
        let dir = self.log_win.as_ref().map(|w| w.follower.folder()).unwrap_or_else(applog::current_folder);
        match std::fs::create_dir_all(&dir) {
            Ok(()) => open_dir(&dir.to_string_lossy()),
            Err(e) => {
                let text = tr!("The log folder {folder} could not be opened: {error}", folder = dir.display(), error = e);
                if let Some(w) = self.log_win.as_mut() {
                    w.copied = Some((text, Instant::now() + Duration::from_secs(3600)));
                }
            }
        }
        dir
    }
}

/// The Show Log window, when it is open.
pub fn log_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) {
    let Some(mut w) = p.log_win.take() else { return };
    if w.polled.elapsed() >= POLL {
        w.poll();
    }
    ctx.request_repaint_after(POLL);
    let mut open = true;
    let mut open_folder = false;
    let screen = ctx.content_rect();
    let width = (screen.width() - 40.0).clamp(360.0, 900.0);
    let height = (screen.height() - 80.0).clamp(240.0, 640.0);
    w.buttons.clear();
    egui::Window::new(tr!("Log"))
        .id(egui::Id::unique("player-log-window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([width, height])
        .max_width(screen.width() - 20.0)
        .max_height(screen.height() - 20.0)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .phone_sheet(ctx)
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
