//! 2.50.4 (the user's report: "It's been automatically scanned and after scan fix is selected
//! but still shows high res"): "After a scan" (Settings → Fixing) also holds for the automatic
//! check of the library (Settings → Library → Check new songs automatically), which used to leave
//! every fake song as it was, those it had found before included.
//!
//! * "Fix them automatically": the fakes that can be fixed are fixed in the background, with a
//!   row in the sidebar ("Fixing fake songs: 3 of 12", × stops) and a note when it is done.
//! * "Ask whether to fix them", copies instead of replaced files, or originals that would be
//!   deleted: the user is asked, once for each file as it is (`ResultStore::fix_offered()`), so
//!   the check at every start does not ask again.
//!
//! After any fix the player reads the changed songs again (`Player::fixes_tick()`); the badges'
//! verdicts are in `checked.rs`.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use realhires::fix::{plan_fix, plan_fixes, skip_summary, FixOutcome, FIXABLE_VERDICTS};
use realhires::store::{settings_key, FakeFile};
use realhires::tr;
use realhires::verdict::{FileResult, Verdict};

use crate::app::App;
use crate::dialogs::{Confirm, ConfirmAction, FixDoneWindow, FixWindow};
use crate::jobs::{Job, JobKind};
use crate::player::Player;
use crate::work::{self, Stamp};

/// How long closing the app waits for the songs being converted.
const CLOSE_WAIT: Duration = Duration::from_secs(8);
/// While a run goes on, the player reads the songs replaced so far again this often (2.63:
/// hundreds of songs turned back into AAC take hours).
const READ_AGAIN: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct AutoFix {
    /// the scan that ended was the automatic check
    pub quiet: bool,
    /// why a scan that found fakes fixed none of them (English), for the status line
    pub unfixed: String,
    /// the files offered in this session, each as it was (saved results may be off)
    offered: HashSet<(String, Option<Stamp>)>,
    /// the files a fix has replaced since the player last looked: (path before, path now)
    pub replaced: Vec<(String, String)>,
    /// when the first of them was replaced
    since: Option<Instant>,
    /// a run of fixes has ended since the player last looked
    pub ended: bool,
    /// what the last run in the background did: the sidebar's text and the pop-up it opens
    pub note: Option<(String, FixDoneWindow)>,
    /// the reading of the saved fakes that counts (an older one is out of date)
    fakes: u64,
}

fn inside(folder: &str, path: &str) -> bool {
    !folder.is_empty() && realhires::librarydata::rel_of(folder, path).is_some()
}

impl App {
    /// The saved or shown Quality Check of a file, however much of it was analysed; the badges
    /// learn it too (a file moved since the last check is found by its contents).
    pub fn known_result(&self, path: &str) -> Option<FileResult> {
        if let Some(r) = self.results.get(path) {
            return Some(r.clone());
        }
        let r = self.store.as_ref()?.lookup(path, &settings_key(&self.cfg), Some(f64::MIN_POSITIVE))?;
        self.note_fake(&r);
        Some(r)
    }

    /// Read the fakes among the saved results again, for the badges.
    pub fn load_fakes(&mut self) {
        let Some(st) = &self.store else { return };
        self.autofix.fakes += 1;
        crate::checked::loading();
        let graphs_mb = self.cfg.saved_graphs_mb as f64;
        work::start_fakes(self.autofix.fakes, st.path.clone(), graphs_mb, settings_key(&self.cfg), self.post.clone());
    }

    pub(crate) fn fakes_loaded(&mut self, id: u64, fakes: Vec<FakeFile>) {
        if id == self.autofix.fakes {
            crate::checked::loaded(fakes);
        }
    }

    /// A result for the badges: every one made now, and of the saved ones the fakes (the others
    /// are what the badges say anyway, and asking for the time of every file takes long).
    pub(crate) fn note_fake(&self, r: &FileResult) {
        if r.saved.is_none() || FIXABLE_VERDICTS.contains(&r.verdict) {
            if let Some(stamp) = work::stamp_of(&r.path).filter(|_| r.verdict != Verdict::Error) {
                crate::checked::note(&r.path, stamp, r.verdict);
            }
        }
    }

    /// "After a scan", for the scan that has just ended.
    pub(crate) fn fix_after_scan(&mut self) {
        let mode = self.cfg.fix_after_scan.clone();
        if mode == "Do nothing" || self.scanning {
            return;
        }
        if self.autofix.quiet && (self.fix_win.is_some() || self.confirm.is_some()) {
            self.fix_due = Some(Instant::now()); // what the user has open comes first
            return;
        }
        let scanned: Vec<FileResult> = self.last_scan_files.iter().filter_map(|f| self.results.get(f).cloned()).collect();
        if self.autofix.quiet {
            return self.fix_after_check(&mode, scanned);
        }
        let (plans, skipped) = plan_fixes(&scanned, &self.cfg);
        if plans.is_empty() {
            self.autofix.unfixed = skip_summary(&skipped);
            self.update_status(true, false);
            return;
        }
        let fakes: Vec<FileResult> = scanned.into_iter().filter(|r| FIXABLE_VERDICTS.contains(&r.verdict)).collect();
        if mode.starts_with("Ask") {
            self.ask_to_fix(plans.len(), skipped.len(), fakes);
        } else {
            self.open_fix(fakes, true);
        }
    }

    fn ask_to_fix(&mut self, fixable: usize, skipped: usize, fakes: Vec<FileResult>) {
        let extra = if skipped == 0 {
            String::new()
        } else {
            format!("\n\n{}", tr!("{n} other fake file(s) cannot be changed; the Fix window says why.", n = skipped))
        };
        self.confirm = Some(Confirm {
            title: tr!("Fix to real resolution").into(),
            text: format!(
                "{}{extra}\n\n{}",
                tr!("{n} fake file(s) can be fixed to the resolution they really have. Fix them now?", n = fixable),
                tr!("(Settings → Fixing → After a scan)")
            ),
            action: ConfirmAction::FixAfterScan(fakes),
        });
    }

    /// "After a scan" for the automatic check: only the library's songs that can be fixed.
    fn fix_after_check(&mut self, mode: &str, scanned: Vec<FileResult>) {
        let cfg = &self.cfg;
        // (originals kept in a folder of the library are songs of it too, and must stay)
        let ours = |p: &str| {
            cfg.library_folders.iter().any(|f| inside(f, p)) && !inside(&cfg.fix_backup_folder, p) && !inside(&cfg.fix_folder, p)
        };
        let mut todo: Vec<FileResult> =
            scanned.into_iter().filter(|r| ours(&r.path) && plan_fix(r, cfg).is_ok()).collect();
        let ask = mode.starts_with("Ask");
        // (2.63: a song that could not go back to AAC is not tried again at every start)
        todo.retain(|r| r.aac.is_none() || !self.fix_offered(&r.path));
        let replace = cfg.fix_output.starts_with("Replace");
        let delete = replace && cfg.fix_backup.starts_with("Delete");
        if ask || delete || !replace {
            todo.retain(|r| !self.fix_offered(&r.path));
            self.mark_fix_offered(&todo.iter().map(|r| r.path.clone()).collect::<Vec<_>>());
        }
        if todo.is_empty() {
            return;
        }
        realhires::applog::info("fix", &format!("The automatic check found {} fake song(s) that can be fixed.", todo.len()));
        if ask {
            self.ask_to_fix(todo.len(), 0, todo);
        } else if delete {
            self.open_fix(todo, true); // the window asks before originals are deleted
        } else {
            let mut w = FixWindow::new(&self.cfg, todo, false);
            (w.hidden, w.quiet) = (true, true);
            w.start(self);
            self.fix_win = Some(w);
        }
    }

    fn fix_offered(&self, path: &str) -> bool {
        self.autofix.offered.contains(&(path.to_string(), work::stamp_of(path)))
            || self.store.as_ref().is_some_and(|s| s.fix_offered(path))
    }

    fn mark_fix_offered(&mut self, paths: &[String]) {
        if let Some(st) = &self.store {
            st.mark_fix_offered(paths);
        }
        self.autofix.offered.extend(paths.iter().map(|p| (p.clone(), work::stamp_of(p))));
    }

    /// The Fix window of a run in the background comes up (a click on its row, or the user
    /// wants to fix more meanwhile). False when none runs.
    pub(crate) fn show_running_fix(&mut self) -> bool {
        let Some(w) = self.fix_win.as_mut().filter(|w| w.is_running()) else { return false };
        (w.hidden, w.quiet) = (false, false);
        true
    }

    /// A file was fixed: the badges and the player are told.
    pub(crate) fn fixed(&mut self, o: &FixOutcome) {
        let Some(out) = &o.output else { return };
        if o.plan.replace_original {
            self.autofix.replaced.push((o.plan.source.clone(), out.clone()));
            self.autofix.since.get_or_insert_with(Instant::now);
        }
        if let Some(new) = &o.new_result {
            self.note_fake(new);
        }
    }

    /// A file was not fixed: one whose AAC values cannot be read back is left alone by the
    /// automatic check from now on, as it is (2.63).
    pub(crate) fn not_fixed(&mut self, o: &FixOutcome) {
        if o.how == "aac" {
            self.mark_fix_offered(std::slice::from_ref(&o.plan.source));
        }
    }

    /// A run begun by the automatic check has ended.
    pub(crate) fn fixed_quietly(&mut self, done: FixDoneWindow, ok: usize, failed: usize) {
        realhires::applog::info("fix", &format!("Fixed {ok} fake song(s) after the automatic check; {failed} failed."));
        let text = match (ok, failed) {
            (0, 0) => return, // stopped before the first
            (_, 0) => tr!("Fake songs fixed: {n}", n = ok),
            _ => tr!("Fake songs fixed: {n}, failed: {failed}", n = ok, failed = failed),
        };
        self.autofix.note = Some((text, done));
    }

    /// The app closes: no song is left half replaced.
    pub fn close_fixes(&mut self) {
        if let Some(w) = self.fix_win.as_ref().filter(|w| w.is_running()) {
            w.gate.close(CLOSE_WAIT);
        }
    }
}

impl Player {
    /// The app closes: likes and playlists follow the songs whose names a fix has changed since
    /// the player last looked, also of the one finished last.
    pub(crate) fn close_fixes(&mut self) {
        self.scanner.close_fixes();
        let moved = realhires::embed::renamed();
        for (old, new) in &moved {
            self.state.rename_path(old, new);
        }
        if !moved.is_empty() {
            realhires::profiles::songs_renamed(&moved, Some(&realhires::profiles::active()));
        }
    }

    /// Each frame: when a run of fixes has ended, and now and then while it goes on, the songs it
    /// replaced are read again, so that their quality, size and length are the new file's.
    pub(crate) fn fixes_tick(&mut self) {
        let fixes = &mut self.scanner.autofix;
        let due = fixes.since.is_some_and(|t| t.elapsed() >= READ_AGAIN) && self.lib_progress.is_none();
        if !std::mem::take(&mut fixes.ended) && !due {
            return;
        }
        fixes.since = None;
        let pairs = std::mem::take(&mut fixes.replaced);
        if pairs.is_empty() {
            return;
        }
        self.details_song.clear(); // Now Playing's Details and Playback info ask for the verdict again
        if self.info.as_ref().is_some_and(|i| pairs.iter().any(|(old, _)| *old == i.path)) {
            self.open_info();
        }
        // another format was chosen: the likes, playlists and plays follow the song to its new name
        let moved: Vec<(String, String)> = pairs.into_iter().filter(|(old, new)| old != new).collect();
        if moved.is_empty() {
            self.update_library();
            return;
        }
        if let Some(h) = &self.history {
            for (old, new) in &moved {
                h.rename_path(old, new);
            }
        }
        crate::tagtools::paths_renamed(self, &moved);
    }

    /// The sidebar's row: songs being fixed in the background, then what was done.
    pub(crate) fn fix_job(&self) -> Option<Job> {
        if let Some(w) = self.scanner.fix_win.as_ref().filter(|w| w.hidden && w.is_running()) {
            let (done, total) = w.progress();
            return Some(Job {
                kind: JobKind::Fix,
                text: tr!("Fixing fake songs: {done} of {total}", done = done, total = total),
                fraction: Some(done as f32 / total.max(1) as f32),
                stop: !w.gate.stopped(),
            });
        }
        let (text, _) = self.scanner.autofix.note.as_ref()?;
        Some(Job { kind: JobKind::Fix, text: text.clone(), fraction: None, stop: true })
    }

    /// × on the row: no further song is begun, or the note goes.
    pub(crate) fn fix_job_stop(&mut self) {
        match self.scanner.fix_win.as_ref().filter(|w| w.is_running()) {
            Some(w) => w.gate.stop(),
            None => self.scanner.autofix.note = None,
        }
    }

    /// A click on the row: the Fix window at work, or what it did.
    pub(crate) fn fix_job_open(&mut self) {
        if !self.scanner.show_running_fix() {
            if let Some((_, done)) = self.scanner.autofix.note.take() {
                self.scanner.fix_done = Some(done);
            }
        }
    }
}
