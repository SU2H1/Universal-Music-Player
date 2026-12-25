//! Updates in the egui player (2.8, issue #13 item 15; Rust app only; the check, the download
//! and the swap are `realhires::update`).
//!
//! * At the start, `updates_tick()` deletes what an earlier update left, shows how it went (a
//!   row at the foot of the sidebar, `jobs.rs`), and, while Settings → Updates → "Check for
//!   updates when the app starts" is on, asks GitHub once in a thread.  A newer version that
//!   was not skipped is told of in a pop-up over the dimmed app (2.51, the user's ask of
//!   2026-12-25; a row at the foot of the sidebar until then): the Updates window's content,
//!   where × and Esc are Later (until the next start).  It waits while a window, a menu, a text
//!   box, the full-screen player or an add-on's stage is in use (`update_alert_due()`).  The
//!   phone layout keeps the row, which opens its Updates page.
//! * **Check for Updates…** (on the Updates settings page; 2.9: no longer also under About) asks
//!   at once and opens the window, which says that this is the latest version, why the check
//!   failed, or shows the new version with its What's new and **Update now**, **Later** and
//!   **Skip this version**.
//! * 2.25 (issue #13 item 29): when several versions came out since this one, the notice says
//!   how many, and the window lists every missed version to choose the one to update to (the
//!   newest at first), with the What's new of each version that choice brings; **Update to X**
//!   installs it, and **Skip these versions** skips up to the newest.
//! * **Update now** downloads the package in a thread (shown in the window and at the foot of
//!   the sidebar, with a bar; × or Stop stops it), checks and unpacks it beside the running
//!   copy, starts the helper and closes the app, which the helper starts again.  2.37: a copy
//!   the Windows installer installed downloads the newer installer instead, starts it silently
//!   and closes; the installer starts the new version.
//! * The phone app (APK 1.1) checks its own releases (tags `android-vX.Y.Z`, `up::Line`) against
//!   its own version (`crate::APP_VERSION`), downloads the `.apk` into `update/` in its data
//!   folder, checks its size and SHA-256 the same way and hands it to Android's installer
//!   (`androidupdate`), which asks the user to confirm and installs it over this copy.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align2, RichText};
use realhires::i18n::tr_text;
use realhires::tr;
use realhires::update::{self as up, Asset, CheckError, Plan, Release};

use crate::look::Palette;
use crate::player::Player;

/// A step of Update now, from its thread.
enum Step {
    Progress(u64, u64),
    Ready(Plan),
    /// the phone app: the `.apk`, downloaded and checked, for Android's installer
    Apk(std::path::PathBuf),
    Failed(String),
}

/// The updates' state (`Player::updates`).
#[derive(Default)]
pub struct UpdatesUi {
    /// the releases newer than this version, newest first, once a check has answered
    pub missed: Vec<Release>,
    /// the version picked in the window's list (None: the newest)
    pub chosen: Option<String>,
    /// the version Update now is downloading
    installing: String,
    /// a newer version is to be told of, until Later or Skip: the pop-up (2.51), on a phone
    /// the row at the foot of the menu
    pub notice: bool,
    pub window: bool,
    /// what the window says instead of (or under) a release: the latest version, a failure
    pub message: Option<(String, bool)>,
    /// how the last update went (shown at the foot of the sidebar until ×)
    pub done: Option<String>,
    checking: Option<(Receiver<Result<Vec<Release>, CheckError>>, bool)>,
    started: bool,
    not_before: Option<Instant>,
    /// Update now's download: (bytes so far, size)
    pub progress: Option<(u64, u64)>,
    steps: Option<Receiver<Step>>,
    stop: Arc<AtomicBool>,
    /// the plan handed to the helper (the tests stop here instead of quitting)
    pub ready: Option<Plan>,
    /// the phone app: the version and the `.apk` handed to Android's installer (kept, so that
    /// Update now after allowing the app to install apps does not download it again)
    pub apk: Option<(String, std::path::PathBuf)>,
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

    /// The newest release, when it is newer than this version.
    pub fn newer(&self) -> Option<&Release> {
        self.missed.first()
    }

    /// The release Update now installs: the one picked in the list, else the newest.
    pub fn chosen(&self) -> Option<&Release> {
        self.chosen.as_ref().and_then(|v| self.missed.iter().find(|r| &r.version == v)).or_else(|| self.newer())
    }

    /// "Version X is out", or how many are when several are.
    fn out_text(&self) -> Option<String> {
        match self.missed.len() {
            0 => None,
            1 => Some(tr!("Version {version} is out", version = self.missed[0].version)),
            n => Some(tr!("{count} updates are out", count = n)),
        }
    }

    /// The row at the foot of the sidebar: (text, share done).  "Version X is out" is a row
    /// only on a phone (2.51: a pop-up on the desktop).
    pub fn row(&self, phone: bool) -> Option<(String, Option<f32>)> {
        if let Some((done, total)) = self.progress {
            return Some((downloading(&self.installing, done, total), Some(done as f32 / total.max(1) as f32)));
        }
        if phone && self.notice {
            if let Some(text) = self.out_text() {
                return Some((text, None));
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

/// The phone app (APK 1.1): where the new version's `.apk` is downloaded, in the data folder
/// (beside player.json); emptied at each start.
fn phone_update_dir() -> std::path::PathBuf {
    realhires::playerstate::default_path().with_file_name("update")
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
            if cfg!(target_os = "android") {
                // the phone app: the .apk of an update that was installed or given up
                let _ = std::fs::remove_dir_all(phone_update_dir());
            }
            if let Some((version, outcome)) = up::take_result(crate::APP_VERSION) {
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
        self.poll_phone_install();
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
            Ok(releases) => {
                // the phone app's own version line (APK 1.1); the desktop's is the same as the core's
                let missed = up::missed_since(&releases, crate::APP_VERSION);
                if let Some(newest) = missed.first() {
                    if !by_hand && up::skipped() == newest.version {
                        realhires::applog::info("update", &format!("Version {} is out (skipped).", newest.version));
                    } else {
                        self.updates.notice = true;
                    }
                    self.updates.message = None;
                } else if by_hand {
                    self.updates.message = Some((tr!("You have the latest version ({version}).", version = crate::APP_VERSION), false));
                }
                // the version picked before stays picked while it is still offered
                if self.updates.chosen.as_ref().is_some_and(|v| !missed.iter().any(|r| &r.version == v)) {
                    self.updates.chosen = None;
                }
                self.updates.missed = missed;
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

    /// Whether the pop-up that a newer version is out shows now (2.51; not on a phone).  It
    /// covers nothing the user is busy with: it waits until the windows, menus and questions
    /// are closed, no text box has the keyboard, and the full-screen player or an add-on's
    /// stage is left.
    fn update_alert_due(&self, ctx: &egui::Context) -> bool {
        let u = &self.updates;
        if !u.notice || u.newer().is_none() || u.downloading() || u.ready.is_some() || crate::phone::is_phone(ctx) {
            return false;
        }
        if self.full_screen.is_some() || self.addons.stage.is_some() || self.video_win.is_some() {
            return false;
        }
        if ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) {
            return false;
        }
        // egui's windows are the areas of the middle order; a question is a modal
        ctx.memory(|m| {
            m.top_modal_layer().is_none_or(|l| l.id == egui::Id::unique(ALERT_ID))
                && !m.areas().visible_layer_ids().iter().any(|l| l.order == egui::Order::Middle)
        })
    }

    /// Later: the notice goes until the next start.
    pub fn update_later(&mut self) {
        self.updates.notice = false;
        self.updates.window = false;
    }

    /// Skip this version (or these versions): no notice at the start until a newer one than
    /// the newest comes out.
    pub fn skip_update(&mut self) {
        if let Some(r) = self.updates.newer() {
            up::skip(&r.version);
        }
        self.update_later();
    }

    /// Update now: download, check and unpack the chosen version in a thread; then the helper
    /// and closing.
    pub fn update_now(&mut self) {
        if self.updates.downloading() {
            return;
        }
        let Some(release) = self.updates.chosen().cloned() else { return };
        let fail = |why: &str| Some((tr!("The update could not be installed: {why}.", why = tr_text(why)), true));
        if cfg!(target_os = "android") {
            let Some(asset) = release.package(realhires::addonindex::platform()).cloned() else {
                self.updates.message = fail(up::NO_PACKAGE);
                return;
            };
            return self.update_phone(release, asset);
        }
        let target = match up::target() {
            Ok(t) => t,
            Err(why) => {
                self.updates.message = fail(&why);
                return;
            }
        };
        // 2.37: an installed copy (Windows) is updated by the newer release's installer
        let Some(asset) = release.package_for(realhires::addonindex::platform(), target.kind).cloned() else {
            self.updates.message = fail(up::NO_PACKAGE);
            return;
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
        self.updates.installing = release.version.clone();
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
                let new = if target.kind == up::Kind::Installer {
                    // the installer itself, run by start_helper()
                    archive.clone()
                } else {
                    let top = up::unpack(&archive, &staging.join("unpacked")).map_err(failed)?;
                    let _ = std::fs::remove_file(&archive);
                    up::new_copy(&top, target.kind).map_err(failed)?
                };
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

    /// The phone app (APK 1.1): download the `.apk` of `release` and check it in a thread, then
    /// hand it to Android's installer (`install_apk()`).  An `.apk` downloaded before for the
    /// same version (the user was sent to allow the app to install apps) is handed over at once.
    fn update_phone(&mut self, release: Release, asset: Asset) {
        if let Some((version, path)) = &self.updates.apk {
            if *version == release.version && path.is_file() {
                let path = path.clone();
                return self.install_apk(&release.version, path);
            }
        }
        let dir = phone_update_dir();
        let _ = std::fs::remove_dir_all(&dir);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.updates.message = Some((tr!("The update could not be installed: {why}.", why = e.to_string()), true));
            return;
        }
        self.updates.message = None;
        self.updates.notice = false;
        self.updates.apk = None;
        self.updates.installing = release.version.clone();
        self.updates.stop = Arc::new(AtomicBool::new(false));
        self.updates.progress = Some((0, asset.size));
        let stop = self.updates.stop.clone();
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let apk = dir.join(&asset.name);
            let mut last = Instant::now() - Duration::from_secs(1);
            let got = up::download(&asset, &apk, &stop, &mut |done, total| {
                if last.elapsed() >= Duration::from_millis(100) || done == total {
                    last = Instant::now();
                    let _ = tx.send(Step::Progress(done, total));
                    ctx.request_repaint();
                }
            });
            let _ = tx.send(match got {
                Ok(()) => Step::Apk(apk),
                Err(why) => {
                    let _ = std::fs::remove_dir_all(&dir);
                    Step::Failed(tr!("Version {version} could not be downloaded: {why}.", version = release.version, why = tr_text(&why)))
                }
            });
            ctx.request_repaint();
        });
        self.updates.steps = Some(rx);
    }

    /// The phone app: hand the checked `.apk` to Android's installer, which asks the user to
    /// confirm (or first to allow this app to install apps).
    fn install_apk(&mut self, version: &str, path: std::path::PathBuf) {
        realhires::applog::info("update", &format!("Version {version} is downloaded; Android's installer gets it."));
        self.updates.window = true;
        self.updates.apk = Some((version.to_string(), path.clone()));
        #[cfg(target_os = "android")]
        {
            use crate::androidupdate::Started;
            self.updates.message = match crate::androidupdate::start(&path) {
                Started::Asked => Some((tr!("Android asks you to confirm the update.").to_string(), false)),
                Started::Allow => Some((
                    tr!("Allow this app to install apps on the page Android opened, then come back and press Update now again.").to_string(),
                    false,
                )),
                Started::Failed(why) => {
                    realhires::applog::warning("update", &format!("Android's installer refused the update: {why}"));
                    self.updates.apk = None;
                    Some((tr!("The update could not be installed: {why}.", why = why), true))
                }
            };
        }
    }

    /// The phone app: what Android said about the update it was given, when it did not install it.
    fn poll_phone_install(&mut self) {
        #[cfg(target_os = "android")]
        if self.updates.apk.is_some() {
            use crate::androidupdate::State;
            match crate::androidupdate::state() {
                State::Waiting => {}
                State::Cancelled => {
                    self.updates.apk = None;
                    self.updates.message = Some((tr!("The update was cancelled.").to_string(), false));
                }
                State::Failed(why) => {
                    realhires::applog::warning("update", &format!("Android did not install the update: {why}"));
                    self.updates.apk = None;
                    self.updates.message = Some((tr!("The update could not be installed: {why}.", why = why), true));
                }
            }
        }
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
            Step::Apk(path) => {
                let version = self.updates.installing.clone();
                self.install_apk(&version, path);
            }
            Step::Failed(text) => {
                let stopped = self.updates.stop.load(Ordering::Relaxed);
                if !stopped {
                    realhires::applog::warning("update", &text);
                }
                self.updates.message = (!stopped).then_some((text, true));
                // with the window closed, the pop-up says why it failed (2.51); a download the
                // user stopped is not told of again
                let phone = crate::phone::is_phone(&self.ctx);
                self.updates.notice = self.updates.newer().is_some() && (phone || !stopped);
            }
            Step::Progress(..) => {}
        }
    }
}

/// The pop-up that a newer version is out (an egui `Modal`).
const ALERT_ID: &str = "player-update-alert";

/// What was tapped in the Updates window.
#[derive(Default)]
struct Taps {
    now: bool,
    later: bool,
    skip: bool,
    stop: bool,
    again: bool,
    page: Option<String>,
    pick: Option<String>,
}

/// The Updates window's content, `width` points wide. On a phone's page (`phone`) the lists
/// are not boxes of their own that scroll (the page scrolls), and the buttons are as tall as a
/// finger needs.  The pop-up (`alert`) has "Version X is out" as its heading.
#[allow(clippy::too_many_arguments)]
fn update_body(ui: &mut egui::Ui, p: &Player, pal: &Palette, width: f32, phone: bool, alert: bool, screen: egui::Rect, t: &mut Taps) {
    let u = &p.updates;
    if u.checking() {
        ui.label(RichText::new(tr!("Checking for updates…")).color(pal.secondary));
    }
    let busy = u.downloading() || u.ready.is_some();
    let android = cfg!(target_os = "android");
    // (a list in a box of its own on the desktop, simply in the page on a phone)
    let list = |ui: &mut egui::Ui, id: &str, max: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
        if phone {
            add(ui);
        } else {
            egui::ScrollArea::vertical().id_salt(id).max_height(max).show(ui, |ui| add(ui));
        }
    };
    if let (Some(out), Some(r)) = (u.out_text(), u.chosen()) {
        let several = u.missed.len() > 1;
        if !alert {
            ui.label(RichText::new(out).font(crate::look::title(18.0)).color(pal.text));
        }
        ui.label(RichText::new(tr!("You have version {version}.", version = crate::APP_VERSION)).color(pal.secondary));
        if android {
            ui.label(
                RichText::new(tr!("Android installs it over this copy; your library, playlists, settings and other data are kept."))
                    .color(pal.secondary),
            );
        }
        ui.add_space(6.0);
        if several {
            // 2.25: every missed version, to choose the one to update to
            ui.label(RichText::new(tr!("Choose the version to update to:")).strong().color(pal.text));
            list(ui, "update-versions", 120.0, &mut |ui| {
                for (i, m) in u.missed.iter().enumerate() {
                    let text = if i == 0 { tr!("{version} (newest)", version = m.version) } else { m.version.clone() };
                    let on = m.version == r.version;
                    if ui.add_enabled(!busy, egui::RadioButton::new(on, text)).clicked() && !on {
                        t.pick = Some(m.version.clone());
                    }
                }
            });
            ui.add_space(6.0);
        }
        let brought = up::brought_by(&u.missed, &r.version);
        if brought.iter().any(|b| !b.whats_new.is_empty()) {
            ui.label(RichText::new(tr!("What's new")).strong().color(pal.text));
            let max = (screen.height() - 320.0 - if several { 150.0 } else { 0.0 }).clamp(80.0, 300.0);
            list(ui, "update-whats-new", max, &mut |ui| {
                for b in brought.iter().filter(|b| !b.whats_new.is_empty()) {
                    if several {
                        ui.label(RichText::new(tr!("Version {version}", version = b.version)).strong().color(pal.secondary));
                    }
                    ui.add(egui::Label::new(RichText::new(&b.whats_new).color(pal.text)).wrap());
                    if several {
                        ui.add_space(6.0);
                    }
                }
            });
            ui.add_space(6.0);
        }
        if let Some((done, total)) = u.progress {
            ui.add(egui::ProgressBar::new(done as f32 / total.max(1) as f32).desired_width(width).text(downloading(&u.installing, done, total)));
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
    let several = u.missed.len() > 1;
    let chosen = u.chosen().map(|r| (r.page.clone(), r.version.clone()));
    let tall = if phone { 40.0 } else { 0.0 };
    let button = |ui: &mut egui::Ui, text: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::new(text).min_size(egui::vec2(0.0, tall)));
    ui.horizontal_wrapped(|ui| {
        if let Some((url, version)) = &chosen {
            if u.downloading() {
                t.stop = button(ui, tr!("Stop"), true).clicked();
            } else {
                let install = if several { tr!("Update to {version}", version = version) } else { tr!("Update now").to_string() };
                t.now = crate::style::primary_button(ui, &install, !busy).clicked();
                t.later = button(ui, tr!("Later"), !busy).clicked();
                let skip_text = if several { tr!("Skip these versions") } else { tr!("Skip this version") };
                t.skip = button(ui, skip_text, !busy).clicked();
            }
            if button(ui, tr!("Release page"), true).on_hover_text(url).clicked() {
                t.page = Some(url.clone());
            }
        } else {
            t.again = button(ui, tr!("Check again"), !u.checking()).clicked();
        }
    });
}

/// The Updates window (Check for Updates…, a click on the download's row), or the pop-up that a
/// newer version is out (2.51); on a phone a page of its own over the whole screen (the user's
/// ask of 2026-12-14, issue #96: it opened as a sheet at the foot).  Returns whether it is open.
pub fn update_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let alert = !p.updates.window && p.update_alert_due(ctx);
    if !p.updates.window && !alert {
        return false;
    }
    let mut open = true;
    let screen = ctx.content_rect();
    let mut t = Taps::default();
    let phone = crate::phone::is_phone(ctx);
    let wide = 520.0f32.min(screen.width() - 80.0);
    if phone {
        let under = p.confirm.is_some();
        let page = crate::phone::full_page(ctx, pal, "updates", tr!("Updates"), under, |ui| {
            let width = ui.available_width();
            update_body(ui, p, pal, width, true, false, screen, &mut t);
        });
        p.phone.page_hits = vec![("back", page.back_rect), ("title", page.title_rect)];
        open = !page.back;
    } else if alert {
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(20);
        egui::Modal::new(egui::Id::unique(ALERT_ID)).frame(frame).show(ctx, |ui| {
            ui.set_width(wide);
            let heading = p.updates.out_text().unwrap_or_default();
            open = !crate::dialogs::modal_heading(ui, &heading, pal);
            ui.add_space(4.0);
            update_body(ui, p, pal, wide, false, true, screen, &mut t);
        });
    } else {
        egui::Window::new(tr!("Updates"))
            .id(egui::Id::unique("player-updates"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .max_height(screen.height() - 40.0)
            .show(ctx, |ui| {
                ui.set_width(wide);
                update_body(ui, p, pal, wide, false, false, screen, &mut t);
            });
    }
    let Taps { now, later, skip, stop, again, page, pick } = t;
    if let Some(v) = pick {
        p.updates.chosen = Some(v);
    }
    if now {
        p.updates.window = true; // from the pop-up: the download goes on in the window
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
        if phone {
            p.updates.window = false; // its row stays
        } else {
            p.update_later();
        }
    }
    true
}
