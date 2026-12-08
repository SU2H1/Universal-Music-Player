//! Updates in the egui player (2.8, issue #13 item 15; Rust app only; the check, the download
//! and the swap are `realhires::update`).
//!
//! * At the start, `updates_tick()` deletes what an earlier update left, shows how it went (a
//!   row at the foot of the sidebar, `jobs.rs`), and, while Settings → Updates → "Check for
//!   updates when the app starts" is on, asks GitHub once in a thread.  A newer version that
//!   was not skipped shows "Version X is out" there: a click opens the Updates window, × is
//!   Later (until the next start).
//! * **Check for Updates…** (on the Updates settings page; 2.9: no longer also under About) asks
//!   at once and opens the window, which says that this is the latest version, why the check
//!   failed, or shows the new version with its What's new and **Update now**, **Later** and
//!   **Skip this version**.
//! * **Update now** downloads the package in a thread (shown in the window and at the foot of
//!   the sidebar, with a bar; × or Stop stops it), checks and unpacks it beside the running
//!   copy, starts the helper and closes the app, which the helper starts again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align2, RichText};
use realhires::i18n::tr_text;
use realhires::tr;
use realhires::update::{self as up, CheckError, Plan, Release};

use crate::look::Palette;
use crate::player::Player;

/// A step of Update now, from its thread.
enum Step {
    Progress(u64, u64),
    Ready(Plan),
    Failed(String),
}

/// The updates' state (`Player::updates`).
#[derive(Default)]
pub struct UpdatesUi {
    /// the latest release, once a check has answered
    pub release: Option<Release>,
    /// "Version X is out" at the foot of the sidebar (until Later or Skip)
    pub notice: bool,
    pub window: bool,
    /// what the window says instead of (or under) a release: the latest version, a failure
    pub message: Option<(String, bool)>,
    /// how the last update went (shown at the foot of the sidebar until ×)
    pub done: Option<String>,
    checking: Option<(Receiver<Result<Release, CheckError>>, bool)>,
    started: bool,
    not_before: Option<Instant>,
    /// Update now's download: (bytes so far, size)
    pub progress: Option<(u64, u64)>,
    steps: Option<Receiver<Step>>,
    stop: Arc<AtomicBool>,
    /// the plan handed to the helper (the tests stop here instead of quitting)
    pub ready: Option<Plan>,
    /// how many checks were started (the tests count them)
    pub checks: usize,
}

impl UpdatesUi {
    pub fn checking(&self) -> bool {
        self.checking.is_some()
    }

    pub fn downloading(&self) -> bool {
        self.steps.is_some()
    }

    /// The release to offer: a newer one than this version.
    pub fn newer(&self) -> Option<&Release> {
        self.release.as_ref().filter(|r| r.is_newer())
    }

    /// The row at the foot of the sidebar: (text, share done).
    pub fn row(&self) -> Option<(String, Option<f32>)> {
        if let Some((done, total)) = self.progress {
            let v = self.newer().map(|r| r.version.clone()).unwrap_or_default();
            return Some((downloading(&v, done, total), Some(done as f32 / total.max(1) as f32)));
        }
        if self.notice {
            if let Some(r) = self.newer() {
                return Some((tr!("Version {version} is out", version = r.version), None));
            }
        }
        self.done.clone().map(|t| (t, None))
    }
}

fn downloading(version: &str, done: u64, total: u64) -> String {
    let pct = (done as f64 * 100.0 / total.max(1) as f64).floor() as u64;
    tr!("Downloading version {version}: {pct} %", version = version, pct = pct)
}

/// Where the release is asked for.  The tests never ask GitHub: without
/// `$REALHIRES_UPDATE_URL` nothing is asked.
fn source() -> Option<String> {
    #[cfg(test)]
    if std::env::var_os(up::URL_ENV).is_none() {
        return None;
    }
    Some(up::source())
}

fn check_failed(why: &str) -> String {
    tr!("Could not check for updates: {why}.", why = tr_text(why))
}

fn wait_text(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60).max(1);
    tr!("GitHub asks to wait about {minutes} min before the next check.", minutes = minutes)
}

impl Player {
    /// Every frame: the first start's work, the check's answer and Update now's steps.
    pub fn updates_tick(&mut self) {
        if !self.updates.started {
            self.updates.started = true;
            up::clean_up();
            if let Some((version, outcome)) = up::take_result() {
                self.updates.done = Some(match outcome {
                    Ok(()) => tr!("Updated to version {version}.", version = version),
                    Err(why) => tr!(
                        "The update to version {version} failed, so the app was left as it was: {why}.",
                        version = version,
                        why = tr_text(&why)
                    ),
                });
            }
            if self.scanner.cfg.check_updates {
                self.start_update_check(false);
            }
        }
        self.poll_update_check();
        self.poll_update_steps();
    }

    /// Asks for the latest release in a thread (`by_hand`: Check for Updates…, which shows
    /// the answer in the window).
    fn start_update_check(&mut self, by_hand: bool) {
        if self.updates.checking() {
            if by_hand {
                if let Some((_, hand)) = &mut self.updates.checking {
                    *hand = true;
                }
            }
            return;
        }
        if let Some(t) = self.updates.not_before.filter(|t| *t > Instant::now()) {
            if by_hand {
                self.updates.message = Some((wait_text(t.duration_since(Instant::now()).as_secs()), true));
            }
            return;
        }
        if source().is_none() {
            return;
        }
        self.updates.checks += 1;
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mut transport = realhires::lyrics::http_transport_limited(up::MAX_RELEASE_BYTES + 1);
            let _ = tx.send(up::check(&mut transport));
            ctx.request_repaint();
        });
        self.updates.checking = Some((rx, by_hand));
    }

    /// Check for Updates…: the window, with the answer when it comes.
    pub fn check_updates_now(&mut self) {
        self.updates.window = true;
        self.updates.message = None;
        self.start_update_check(true);
    }

    fn poll_update_check(&mut self) {
        let Some((rx, by_hand)) = &self.updates.checking else { return };
        let by_hand = *by_hand;
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(CheckError::Failed("the check stopped".into())),
        };
        self.updates.checking = None;
        match answer {
            Ok(release) => {
                if release.is_newer() {
                    if !by_hand && up::skipped() == release.version {
                        realhires::applog::info("update", &format!("Version {} is out (skipped).", release.version));
                    } else {
                        self.updates.notice = true;
                    }
                    self.updates.message = None;
                } else if by_hand {
                    self.updates.message = Some((tr!("You have the latest version ({version}).", version = realhires::VERSION), false));
                }
                self.updates.release = Some(release);
            }
            Err(CheckError::Wait(seconds)) => {
                self.updates.not_before = Some(Instant::now() + Duration::from_secs(seconds));
                if by_hand {
                    self.updates.message = Some((wait_text(seconds), true));
                } else {
                    realhires::applog::warning("update", &format!("GitHub asked to wait {seconds} s before checking for updates."));
                }
            }
            Err(CheckError::Failed(why)) => {
                if by_hand {
                    self.updates.message = Some((check_failed(&why), true));
                } else {
                    realhires::applog::warning("update", &format!("Could not check for updates: {why}."));
                }
            }
        }
    }

    /// Later: the notice goes until the next start.
    pub fn update_later(&mut self) {
        self.updates.notice = false;
        self.updates.window = false;
    }

    /// Skip this version: no notice at the start until a newer one comes out.
    pub fn skip_update(&mut self) {
        if let Some(r) = self.updates.newer() {
            up::skip(&r.version);
        }
        self.update_later();
    }

    /// Update now: download, check and unpack in a thread; then the helper and closing.
    pub fn update_now(&mut self) {
        if self.updates.downloading() {
            return;
        }
        let Some(release) = self.updates.newer().cloned() else { return };
        let fail = |why: &str| Some((tr!("The update could not be installed: {why}.", why = tr_text(why)), true));
        let Some(asset) = release.package(realhires::addonindex::platform()).cloned() else {
            self.updates.message = fail(up::NO_PACKAGE);
            return;
        };
        let target = match up::target() {
            Ok(t) => t,
            Err(why) => {
                self.updates.message = fail(&why);
                return;
            }
        };
        let staging = match up::prepare_staging(&target) {
            Ok(s) => s,
            Err(why) => {
                let folder = target.path.parent().filter(|_| target.kind == up::Kind::Bundle).unwrap_or(&target.path);
                self.updates.message = Some((
                    tr!(
                        "The update could not be installed: the folder the app runs from ({folder}) cannot be changed ({why}). Download the new version from its release page instead.",
                        folder = folder.display(),
                        why = why
                    ),
                    true,
                ));
                return;
            }
        };
        self.updates.message = None;
        self.updates.notice = false;
        self.updates.stop = Arc::new(AtomicBool::new(false));
        self.updates.progress = Some((0, asset.size));
        let stop = self.updates.stop.clone();
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let result = realhires::playerstate::default_path().with_file_name(up::RESULT_FILE);
        std::thread::spawn(move || {
            let archive = staging.join(&asset.name);
            let mut last = Instant::now() - Duration::from_secs(1);
            let step = (|| {
                up::download(&asset, &archive, &stop, &mut |done, total| {
                    if last.elapsed() >= Duration::from_millis(100) || done == total {
                        last = Instant::now();
                        let _ = tx.send(Step::Progress(done, total));
                        ctx.request_repaint();
                    }
                })
                .map_err(|why| tr!("Version {version} could not be downloaded: {why}.", version = release.version, why = tr_text(&why)))?;
                let failed = |why: String| tr!("The update could not be installed: {why}.", why = tr_text(&why));
                let top = up::unpack(&archive, &staging.join("unpacked")).map_err(failed)?;
                let _ = std::fs::remove_file(&archive);
                let new = up::new_copy(&top, target.kind).map_err(failed)?;
                Ok(Plan {
                    target: target.path.clone(),
                    kind: target.kind,
                    new,
                    staging: staging.clone(),
                    version: release.version.clone(),
                    lock: staging.join("app.lock"),
                    result,
                    start: true,
                })
            })();
            if step.is_err() {
                let _ = std::fs::remove_dir_all(&staging);
            }
            let _ = tx.send(match step {
                Ok(plan) => Step::Ready(plan),
                Err(text) => Step::Failed(text),
            });
            ctx.request_repaint();
        });
        self.updates.steps = Some(rx);
    }

    /// Stop on the download (× at the foot of the sidebar, or Stop in the window).
    pub fn stop_update(&mut self) {
        self.updates.stop.store(true, Ordering::Relaxed);
    }

    fn poll_update_steps(&mut self) {
        let Some(rx) = &self.updates.steps else { return };
        let finished = loop {
            match rx.try_recv() {
                Ok(Step::Progress(done, total)) => self.updates.progress = Some((done, total)),
                Ok(step) => break step,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    break Step::Failed(tr!("The update could not be installed: {why}.", why = tr_text(up::STOPPED)))
                }
            }
        };
        self.updates.steps = None;
        self.updates.progress = None;
        match finished {
            Step::Ready(plan) => {
                realhires::applog::info("update", &format!("Version {} is ready; the app closes to install it.", plan.version));
                self.updates.window = true;
                #[cfg(not(test))]
                {
                    match up::start_helper(&plan) {
                        Ok(()) => self.scanner.quit = true,
                        Err(why) => {
                            let _ = std::fs::remove_dir_all(&plan.staging);
                            self.updates.message = Some((tr!("The update could not be installed: {why}.", why = why), true));
                            return;
                        }
                    }
                }
                self.updates.ready = Some(plan);
            }
            Step::Failed(text) => {
                let stopped = self.updates.stop.load(Ordering::Relaxed);
                if !stopped {
                    realhires::applog::warning("update", &text);
                }
                self.updates.message = (!stopped).then_some((text, true));
                self.updates.notice = self.updates.newer().is_some();
            }
            Step::Progress(..) => {}
        }
    }
}

/// The Updates window (Check for Updates…, a click on the notice).  Returns whether it is open.
pub fn update_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    if !p.updates.window {
        return false;
    }
    let mut open = true;
    let screen = ctx.content_rect();
    let (mut now, mut later, mut skip, mut stop, mut again, mut page) = (false, false, false, false, false, None);
    egui::Window::new(tr!("Updates"))
        .id(egui::Id::unique("player-updates"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .show(ctx, |ui| {
            let width = 520.0f32.min(screen.width() - 80.0);
            ui.set_width(width);
            let u = &p.updates;
            if u.checking() {
                ui.label(RichText::new(tr!("Checking for updates…")).color(pal.secondary));
            }
            if let Some(r) = u.newer() {
                ui.label(RichText::new(tr!("Version {version} is out", version = r.version)).font(crate::look::title(18.0)).color(pal.text));
                ui.label(RichText::new(tr!("You have version {version}.", version = realhires::VERSION)).color(pal.secondary));
                ui.add_space(6.0);
                if !r.whats_new.is_empty() {
                    ui.label(RichText::new(tr!("What's new")).strong().color(pal.text));
                    egui::ScrollArea::vertical().id_salt("update-whats-new").max_height((screen.height() - 320.0).clamp(80.0, 300.0)).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(&r.whats_new).color(pal.text)).wrap());
                    });
                    ui.add_space(6.0);
                }
                if let Some((done, total)) = u.progress {
                    ui.add(egui::ProgressBar::new(done as f32 / total.max(1) as f32).desired_width(width).text(downloading(&r.version, done, total)));
                    ui.add_space(4.0);
                }
                if u.ready.is_some() {
                    ui.label(RichText::new(tr!("Installing the update: the app closes and starts again.")).color(pal.secondary));
                }
            }
            if let Some((text, bad)) = &u.message {
                let color = if *bad { crate::style::error_color(pal) } else { pal.text };
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            }
            ui.add_space(8.0);
            let busy = u.downloading() || u.ready.is_some();
            let newer = u.newer().map(|r| r.page.clone());
            ui.horizontal_wrapped(|ui| {
                if let Some(url) = &newer {
                    if u.downloading() {
                        stop = ui.button(tr!("Stop")).clicked();
                    } else {
                        now = crate::style::primary_button(ui, tr!("Update now"), !busy).clicked();
                        later = ui.add_enabled(!busy, egui::Button::new(tr!("Later"))).clicked();
                        skip = ui.add_enabled(!busy, egui::Button::new(tr!("Skip this version"))).clicked();
                    }
                    if ui.button(tr!("Release page")).on_hover_text(url).clicked() {
                        page = Some(url.clone());
                    }
                } else {
                    again = ui.add_enabled(!u.checking(), egui::Button::new(tr!("Check again"))).clicked();
                }
            });
        });
    if now {
        p.update_now();
    }
    if later {
        p.update_later();
    }
    if skip {
        p.skip_update();
    }
    if stop {
        p.stop_update();
    }
    if again {
        p.check_updates_now();
    }
    if let Some(url) = page {
        let _ = crate::web::open_url(&url);
    }
    let esc = p.confirm.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if !open || esc {
        p.updates.window = false;
    }
    true
}
