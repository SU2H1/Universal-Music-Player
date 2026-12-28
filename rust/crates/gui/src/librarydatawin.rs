//! The library data kept with each library folder, in the egui player (2.8, issue #13 item 13;
//! Rust app only; the format, the matching and the merge are `realhires::librarydata`).
//!
//! * While Settings → Library → "Keep likes, playlists and history with the library" is on,
//!   `libdata_tick()` writes each library folder's `.universal-music-player/library.json` in a
//!   thread WRITE_DELAY after a change (a like, a playlist, a label, a play...), and its
//!   `analysis.json` when the Quality Check results, moods or loudness of its songs changed
//!   (looked at every ANALYSIS_EVERY); `libdata_exit()` writes what is left at the end.  A
//!   folder that cannot be written to is only read until the next start.
//! * After each library update, `libdata_check()` reads the folders' files in a thread: another
//!   computer's analysis is taken in at once; another computer's data that adds anything shows
//!   "Data from another computer" at the foot of the sidebar, whose click opens the Library Data
//!   window (Bring Them In / Not Now; until then that folder's file is not written over); this
//!   computer's own data found in another folder (another drive letter) moves the paths there.
//! * Settings → Library → Export My Data… and Import My Data… write and read one file with the
//!   data of every library folder and the user's own files; an import opens the same window.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, RichText};
use realhires::i18n::tr_text;
use realhires::json::{self, Value};
use realhires::librarydata::{self as ld, Keep, Local, Plan, PlaylistChoice};
use realhires::musiclib::Library;
use realhires::store::ResultStore;
use realhires::{n_, tr};

use crate::look::Palette;
use crate::player::Player;
use crate::style::count;
use crate::phone::PhonePage;

/// How long after a change the library folders' files are written (a burst of changes
/// writes once).
pub const WRITE_DELAY: Duration = Duration::from_secs(20);
/// How often the analysis tables are looked at (the file is written only when they changed).
pub const ANALYSIS_EVERY: Duration = Duration::from_secs(120);
/// How often a read-only library folder's app looks whether it may write to files now.
const ACCESS_EVERY: Duration = Duration::from_secs(3);

/// (path, size, modification time) -> fingerprint, for the session.
type Fps = Arc<Mutex<HashMap<(String, i64, i64), String>>>;

/// A folder's analysis as this computer last wrote it or found it written: its signature, and the
/// file's size and time.
type Known = (String, Option<(i64, i64)>);

/// What the threads report.
enum Msg {
    /// a library folder's file was written, or why it could not be
    Wrote(String, Option<String>),
    /// the analysis of a folder as last written
    Signature(String, Known),
    /// another computer's data in a folder, and what it adds here
    Found(String, Plan),
    /// this computer's data in a folder that was elsewhere before
    Moved(String, String),
    /// rows of another computer's analysis taken in
    Analysis(String, usize),
    /// another computer's analysis is in a folder and must be taken in before this one's is
    /// written there
    Unread,
    Done,
}

/// An export or an import being prepared in its thread.
enum Work {
    Exported(PathBuf),
    Import(PathBuf, Box<ld::Export>, Plan),
}

/// Where the data shown in the window comes from.
pub enum Origin {
    /// a library folder
    Library(String),
    /// a file of Export My Data
    File(PathBuf, Box<ld::Export>),
}

/// The Library Data window.
pub struct MergeWindow {
    pub origin: Origin,
    pub plan: Plan,
    pub keep: Keep,
    /// one per `plan.changed_playlists`
    pub choices: Vec<PlaylistChoice>,
    /// an import: bring in its EQ presets, themes, tabs and DSP components too
    pub extras: bool,
    /// an import: use its layout and settings
    pub replace: bool,
    /// an import: how many of its EQ and DSP chain presets, themes, tabs and components are new here
    pub new_extras: usize,
}

/// The library data's state (`Player::libdata`).
#[derive(Default)]
pub struct LibDataUi {
    local: Option<Arc<Mutex<Local>>>,
    fps: Fps,
    /// something to write changed
    pub dirty: bool,
    gen: Option<u64>,
    started: bool,
    last_write: Option<Instant>,
    last_analysis: Option<Instant>,
    signatures: HashMap<String, Known>,
    writing: Option<Receiver<Msg>>,
    checking: Option<Receiver<Msg>>,
    check_again: bool,
    /// 2.30 (issue #13 1bs): the library was read again: its analyses (Quality Check, moods,
    /// loudness, MusicBrainz) start once the check has taken in another computer's analysis,
    /// so the songs it holds are not analysed again (`Player::after_library_update()`)
    pub(crate) analyses_wait: bool,
    /// other computers' data waiting for the user: (library folder, what it adds)
    pub found: Vec<(String, Plan)>,
    /// × on the row at the foot of the sidebar (until the next start or new data)
    pub hidden: bool,
    pub window: Option<MergeWindow>,
    /// folders that could not be written to, with why (only read until the next start, or until
    /// the phone app is given "All files access": `write_access`)
    pub read_only: HashMap<String, String>,
    /// whether the app could write to files when it last looked, and when that was (APK 1.2: a
    /// folder that refused the data before "All files access" was turned on stayed read-only
    /// until the app started again, with its red line in Settings → Library)
    write_access: Option<(bool, Instant)>,
    /// how the last export, import or merge went (an error?), at the foot of the sidebar until ×
    pub message: Option<(String, bool)>,
    busy: Option<(Receiver<Result<Work, String>>, bool)>,
    /// how many files were written (the tests count them)
    pub writes: usize,
    /// the folders whose data was moved from another place this session
    moved: HashSet<String>,
}

impl LibDataUi {
    pub fn exporting(&self) -> bool {
        self.busy.as_ref().is_some_and(|(_, export)| *export)
    }

    pub fn importing(&self) -> bool {
        self.busy.as_ref().is_some_and(|(_, export)| !*export)
    }

    pub fn checking(&self) -> bool {
        self.checking.is_some()
    }

    pub fn writing(&self) -> bool {
        self.writing.is_some()
    }

    /// The row at the foot of the sidebar.
    pub fn row(&self) -> Option<String> {
        if self.exporting() {
            return Some(tr!("Exporting your data…").into());
        }
        if self.importing() {
            return Some(tr!("Reading the file of your data…").into());
        }
        if !self.hidden && self.window.is_none() {
            if let Some((root, _)) = self.found.first() {
                return Some(tr!("Data from another computer in {folder}", folder = folder_name(root)));
            }
        }
        self.message.as_ref().map(|(t, _)| t.clone())
    }
}

/// A folder's own name (its path when it has none).
fn folder_name(root: &str) -> String {
    Path::new(root).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.to_string())
}

/// A song's size and fingerprint (from the saved results when they hold it, else read now and
/// kept for the session; "" when `read` is false and it is not known).
fn song_info(p: &str, fps: &Fps, results: Option<&ResultStore>, read: bool) -> Option<(i64, String)> {
    let (size, mtime) = realhires::store::stat(p).ok()?;
    let key = (p.to_string(), size, mtime);
    if let Some(f) = fps.lock().unwrap().get(&key) {
        return Some((size, f.clone()));
    }
    let saved = results.and_then(|r| r.saved_fingerprint(p, size, mtime));
    let f = match saved {
        Some(f) => f,
        None if read => realhires::store::fingerprint(p, size).ok()?,
        None => return Some((size, String::new())),
    };
    fps.lock().unwrap().insert(key, f.clone());
    Some((size, f))
}

/// What a write needs, taken from the player.
struct WriteJob {
    roots: Vec<String>,
    /// the state to write (None: only the analysis)
    state: Option<realhires::playerstate::PlayerState>,
    analysis: bool,
    local: Arc<Mutex<Local>>,
    fps: Fps,
    signatures: HashMap<String, Known>,
    read_only: HashSet<String>,
    /// fingerprints may be read now (not at the end, which must be quick)
    read: bool,
}

fn write_job(job: &WriteJob) -> Vec<Msg> {
    let mut out = vec![];
    let computer = job.local.lock().unwrap().computer.clone();
    let lib = Library::open(None).ok();
    let results = ResultStore::open_to_look_up(None).ok();
    let plays = match (&job.state, &lib) {
        (Some(_), Some(l)) => l.plays(0.0, None),
        _ => vec![],
    };
    for root in &job.roots {
        if !Path::new(root).is_dir() || job.read_only.contains(root) {
            continue; // a drive that is not plugged in
        }
        let existing = match ld::read(root) {
            Some(Ok(d)) => Some(d),
            Some(Err(_)) => continue, // a newer version's file, or not ours: left alone
            None => None,
        };
        let mut library = existing.as_ref().map(|e| e.library.clone()).filter(|l| !l.is_empty());
        if let Some(state) = &job.state {
            let waiting = existing.as_ref().is_some_and(|e| job.local.lock().unwrap().waiting(e));
            if !waiting {
                let mut info = |p: &str| song_info(p, &job.fps, results.as_ref(), job.read);
                let mut data = ld::collect(root, &[], &ld::Source { state, plays: &plays }, &mut info, false);
                if existing.is_some() || !data.is_empty() {
                    data.library = library.clone().unwrap_or_else(ld::new_id);
                    library = Some(data.library.clone());
                    data.computer = computer.clone();
                    data.written = realhires::store::now();
                    data.app = realhires::VERSION.to_string();
                    if !existing.as_ref().is_some_and(|e| e.same_content(&data)) {
                        let err = ld::write(root, &data).err().map(|e| e.to_string());
                        let failed = err.is_some();
                        out.push(Msg::Wrote(root.clone(), err));
                        if failed {
                            continue;
                        }
                    }
                }
            }
        }
        if job.analysis {
            let (rc, lc) = (results.as_ref().map(ResultStore::connection), lib.as_ref().map(Library::connection));
            let sig = ld::signature(rc, lc, root);
            let stamp = ld::analysis_stamp(root);
            let known = job.signatures.get(root);
            // 2.50.3: the file is looked at too.  While the app stayed open the drive may have been
            // at another computer, which wrote its own analysis over this one's
            if known.is_some_and(|(s, at)| *s == sig && *at == stamp) {
                continue;
            }
            // looked at before every write, not only the first: the drive may have been at
            // another computer meanwhile, whose analysis is never written over unread
            let there = ld::read_analysis(root);
            if there.as_ref().is_some_and(|a| job.local.lock().unwrap().analysis_waiting(a)) {
                out.push(Msg::Unread);
                continue;
            }
            if there.as_ref().is_some_and(|a| a.computer == computer && a.signature == sig) {
                out.push(Msg::Signature(root.clone(), (sig, stamp)));
                continue;
            }
            let mut a = ld::collect_analysis(rc, lc, root);
            if known.is_none() && there.is_none() && a.tables.iter().all(|(_, rows)| rows.is_empty()) {
                continue;
            }
            // nothing changed here since the last write, and another computer's file holds it all:
            // it stays (two computers that share a network folder would write in turns for ever)
            if known.is_some_and(|(s, _)| *s == sig) && there.as_ref().is_some_and(|t| !ld::adds(&a, t, root)) {
                out.push(Msg::Signature(root.clone(), (sig, stamp)));
                continue;
            }
            if there.as_ref().is_some_and(|t| t.computer != computer) {
                realhires::applog::info("library", &format!("{root}: this computer's analysis goes to the folder in place of another computer's, whose results it holds."));
            }
            a.library = library.or(there.map(|t| t.library)).filter(|l| !l.is_empty()).unwrap_or_else(ld::new_id);
            a.computer = computer.clone();
            a.written = realhires::store::now();
            match ld::write_analysis(root, &a) {
                Ok(()) => out.push(Msg::Signature(root.clone(), (sig, ld::analysis_stamp(root)))),
                Err(e) => out.push(Msg::Wrote(root.clone(), Some(e.to_string()))),
            }
        }
    }
    out
}

/// What a check needs, taken from the player.
struct CheckJob {
    roots: Vec<String>,
    state: realhires::playerstate::PlayerState,
    tracks: Vec<(String, i64)>,
    local: Arc<Mutex<Local>>,
    fps: Fps,
}

fn check_job(job: CheckJob, tx: &Sender<Msg>) {
    let computer = job.local.lock().unwrap().computer.clone();
    // the analysis tables exist once their stores were opened
    let _ = realhires::moods::MoodStore::open(None);
    let _ = realhires::replaygain::LoudnessStore::open(None);
    let lib = Library::open(None).ok();
    let results = ResultStore::open_to_look_up(None).ok();
    let mut plays: Option<Vec<realhires::stats::Play>> = None;
    for root in &job.roots {
        if !Path::new(root).is_dir() {
            continue;
        }
        match ld::read(root) {
            Some(Ok(data)) if data.computer == computer => {
                if !data.root.is_empty() && !ld::same_root(&data.root, root) && !Path::new(&data.root).exists() {
                    let _ = tx.send(Msg::Moved(root.clone(), data.root.clone()));
                }
            }
            Some(Ok(data)) => {
                if job.local.lock().unwrap().waiting(&data) {
                    let plays = plays.get_or_insert_with(|| lib.as_ref().map(|l| l.plays(0.0, None)).unwrap_or_default());
                    let mut fp = |p: &str| song_info(p, &job.fps, results.as_ref(), true).map(|(_, f)| f).filter(|f| !f.is_empty());
                    let mut m = ld::Matcher::new(vec![root.clone()], &job.tracks, &mut fp);
                    let plan = ld::plan(&data, &job.state, plays, &mut m);
                    let _ = tx.send(Msg::Found(root.clone(), plan));
                }
            }
            Some(Err(e)) => {
                realhires::applog::warning("library", &format!("{}: {e}", ld::data_path(root).display()));
            }
            None => {}
        }
        if let Some(a) = ld::read_analysis(root) {
            let waiting = job.local.lock().unwrap().analysis_waiting(&a);
            if waiting {
                let mut none = |_: &str| None;
                let mut m = ld::Matcher::new(vec![root.clone()], &job.tracks, &mut none);
                let n = match ld::import_analysis(&a, results.as_ref().map(ResultStore::connection), lib.as_ref().map(Library::connection), &mut m) {
                    Ok(n) => n,
                    Err(e) => {
                        // it stays waiting, so it is tried again (and not written over)
                        realhires::applog::warning("library", &format!("{root}: another computer's analysis could not be taken in now ({e})."));
                        continue;
                    }
                };
                let mut l = job.local.lock().unwrap();
                l.analysis.insert(a.library.clone(), a.written);
                let _ = l.save(&ld::local_path());
                let _ = tx.send(Msg::Analysis(root.clone(), n));
            }
        }
    }
}

/// The lines saying what a plan adds.
fn plan_lines(plan: &Plan) -> Vec<String> {
    let mut v = vec![];
    let mut add = |n: usize, one: &'static str, many: &'static str| {
        if n > 0 {
            v.push(count(n, one, many));
        }
    };
    add(plan.like.len(), n_!("1 liked song"), n_!("{n} liked songs"));
    add(plan.dislike.len(), n_!("1 disliked song"), n_!("{n} disliked songs"));
    add(plan.new_playlists.len() + plan.changed_playlists.len(), n_!("1 playlist"), n_!("{n} playlists"));
    add(plan.plays.len(), n_!("1 play"), n_!("{n} plays"));
    add(plan.labels.len(), n_!("1 colour label"), n_!("{n} colour labels"));
    add(plan.song_eq.len(), n_!("the equalizer of 1 song"), n_!("the equalizers of {n} songs"));
    add(plan.song_moods.len(), n_!("the mood choices of 1 song"), n_!("the mood choices of {n} songs"));
    if plan.layout.is_some() {
        v.push(tr!("the layout of the sidebar and pages").to_string());
    }
    v
}

/// The files of the user's own an export carries, in the folders they come from.
fn own_files() -> Vec<(String, String)> {
    let mut files = vec![];
    let mut add = |name: String, path: &Path| {
        if let Ok(text) = std::fs::read_to_string(path) {
            files.push((name, text));
        }
    };
    add("settings.json".into(), &realhires::settings::default_path());
    add("themes.json".into(), &realhires::themes::default_path());
    let folders = [
        ("themes", realhires::themes::folder(None)),
        ("tabs", realhires::smarttabs::tabs_folder()),
        ("components", realhires::dspchain::components_folder()),
    ];
    for (name, dir) in folders {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut names: Vec<String> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for f in names {
            let key = format!("{name}/{f}");
            if ld::export_file_ok(&key) {
                add(key, &dir.join(&f));
            }
        }
    }
    files
}

/// Where a file of an export goes here (None for settings.json and themes.json, which are
/// merged, and for a name that may not be written).
fn own_file_path(name: &str) -> Option<PathBuf> {
    if !ld::export_file_ok(name) {
        return None;
    }
    let (folder, file) = name.split_once('/')?;
    let dir = match folder {
        "themes" => realhires::themes::folder(None),
        "tabs" => realhires::smarttabs::tabs_folder(),
        "components" => realhires::dspchain::components_folder(),
        _ => return None,
    };
    Some(dir.join(file))
}

/// The parts of player.json an export carries, read back as a state.
fn export_state(e: &ld::Export) -> realhires::playerstate::PlayerState {
    realhires::playerstate::PlayerState::from_json(&Value::Object(e.player.clone()))
}

impl Player {
    fn libdata_local(&mut self) -> Arc<Mutex<Local>> {
        self.libdata.local.get_or_insert_with(|| Arc::new(Mutex::new(Local::load(&ld::local_path())))).clone()
    }

    /// While a folder is read-only: once the app may write to files again (the phone app was
    /// given "All files access" after a write failed), the folders are tried again.
    fn libdata_access_changed(&mut self) {
        if self.libdata.read_only.is_empty() {
            self.libdata.write_access = None;
            return;
        }
        let now = Instant::now();
        if self.libdata.write_access.is_some_and(|(_, at)| now.duration_since(at) < ACCESS_EVERY) {
            return;
        }
        let write = crate::phone::access::access().is_ok_and(|a| a.write);
        let gained = write && self.libdata.write_access.is_some_and(|(had, _)| !had);
        self.libdata.write_access = Some((write, now));
        if gained {
            realhires::applog::info("library", "The app may write to files now; the library data is written into its folders again.");
            self.libdata.read_only.clear();
            self.libdata.write_access = None;
            self.libdata.dirty = true;
        } else {
            self.ctx.request_repaint_after(ACCESS_EVERY);
        }
    }

    fn library_roots(&self) -> Vec<String> {
        self.scanner.cfg.library_folders.iter().filter(|f| !f.trim().is_empty()).map(|f| ld::clean_root(f)).collect()
    }

    /// Every frame: the threads' answers, and the files written when due.
    pub fn libdata_tick(&mut self) {
        self.poll_libdata();
        self.libdata_access_changed();
        if realhires::profiles::other_dir().is_some() {
            return; // 2.24 (item 8): a library folder carries the first profile's data only
        }
        if !self.scanner.cfg.library_data || self.scanner.cfg.library_folders.is_empty() {
            return;
        }
        if self.libdata.gen != Some(self.history_gen) {
            if self.libdata.gen.is_some() {
                self.libdata.dirty = true; // a play, or paths that changed
            }
            self.libdata.gen = Some(self.history_gen);
        }
        if !self.libdata.started && !self.reading_library() {
            self.libdata.started = true;
            self.libdata_check();
        }
        if self.libdata.writing.is_some() || self.libdata.checking.is_some() || self.reading_library() || !self.libdata.started {
            return;
        }
        let now = Instant::now();
        let data = self.libdata.dirty && self.libdata.last_write.is_none_or(|t| now.duration_since(t) >= WRITE_DELAY);
        let analysis = self.libdata.last_analysis.is_some_and(|t| now.duration_since(t) >= ANALYSIS_EVERY);
        if data || analysis {
            self.start_libdata_write(data, analysis);
        } else if self.libdata.dirty {
            self.ctx.request_repaint_after(WRITE_DELAY);
        } else {
            self.ctx.request_repaint_after(ANALYSIS_EVERY); // 2.50.3: also while nobody touches the app
        }
    }

    fn write_job(&mut self, data: bool, analysis: bool, read: bool) -> WriteJob {
        WriteJob {
            roots: self.library_roots(),
            state: data.then(|| self.state.clone()),
            analysis,
            local: self.libdata_local(),
            fps: self.libdata.fps.clone(),
            signatures: self.libdata.signatures.clone(),
            read_only: self.libdata.read_only.keys().cloned().collect(),
            read,
        }
    }

    fn start_libdata_write(&mut self, data: bool, analysis: bool) {
        let job = self.write_job(data, analysis, true);
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("library-data".into()).spawn(move || {
            for m in write_job(&job) {
                let _ = tx.send(m);
            }
            let _ = tx.send(Msg::Done);
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.libdata.writing = Some(rx);
            let now = Instant::now();
            if data {
                self.libdata.dirty = false;
                self.libdata.last_write = Some(now);
            }
            if analysis {
                self.libdata.last_analysis = Some(now);
            }
        }
    }

    /// Write the library folders' files now if anything changed (at the end; no fingerprint
    /// is read, so it is quick).
    pub fn libdata_exit(&mut self) {
        if !self.scanner.cfg.library_data || !self.libdata.started {
            return;
        }
        if let Some(rx) = self.libdata.writing.take() {
            // the write under way ends first (it may hold the same files)
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(5) {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Msg::Done) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    _ => {}
                }
            }
        }
        if self.libdata.dirty || self.libdata.gen != Some(self.history_gen) {
            let job = self.write_job(true, false, false);
            for m in write_job(&job) {
                self.libdata_msg(m);
            }
            self.libdata.dirty = false;
        }
    }

    /// The tests: write the library folders' files and analysis now, in this thread.
    #[cfg(test)]
    pub fn libdata_flush(&mut self) {
        let job = self.write_job(true, true, true);
        for m in write_job(&job) {
            self.libdata_msg(m);
        }
        self.libdata.dirty = false;
    }

    /// Read the library folders' files (after each library update), in a thread.  True when a
    /// check runs (or will run again after the one running).
    pub fn libdata_check(&mut self) -> bool {
        if !self.scanner.cfg.library_data {
            return false;
        }
        if self.libdata.checking.is_some() {
            self.libdata.check_again = true;
            return true;
        }
        let roots = self.library_roots();
        if roots.is_empty() {
            return false;
        }
        let job = CheckJob {
            roots,
            state: self.state.clone(),
            tracks: self.lib.tracks.iter().map(|t| (t.path.clone(), t.size)).collect(),
            local: self.libdata_local(),
            fps: self.libdata.fps.clone(),
        };
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("library-data-check".into()).spawn(move || {
            check_job(job, &tx);
            let _ = tx.send(Msg::Done);
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.libdata.checking = Some(rx);
        }
        spawned.is_ok()
    }

    fn poll_libdata(&mut self) {
        let mut msgs = vec![];
        let mut checked = false;
        for (rx, check) in [(&mut self.libdata.writing, false), (&mut self.libdata.checking, true)] {
            let Some(r) = rx else { continue };
            let mut done = false;
            while let Ok(m) = r.try_recv() {
                match m {
                    Msg::Done => done = true,
                    m => msgs.push(m),
                }
            }
            if done || matches!(r.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)) {
                *rx = None;
                checked |= check;
            }
        }
        for m in msgs {
            self.libdata_msg(m);
        }
        if checked {
            // write what this computer has once the folders were read (nothing of another computer is waiting)
            self.libdata.dirty = true;
            if self.libdata.last_analysis.is_none() {
                self.libdata.last_analysis = Some(Instant::now() - ANALYSIS_EVERY);
            }
            // 2.30 (1bs): another computer's analysis is in: the analyses of this update start
            if std::mem::take(&mut self.libdata.analyses_wait) {
                self.after_library_update();
            }
            if std::mem::take(&mut self.libdata.check_again) {
                self.libdata_check();
            }
        }
        if let Some((rx, _)) = &self.libdata.busy {
            if let Ok(res) = rx.try_recv() {
                self.libdata.busy = None;
                match res {
                    Ok(Work::Exported(path)) => {
                        self.libdata.message = Some((tr!("Your data was exported to {path}.", path = path.display()), false));
                    }
                    Ok(Work::Import(path, export, plan)) => self.open_import(path, export, plan),
                    Err(e) => self.libdata.message = Some((tr_text(&e), true)),
                }
            }
        }
    }

    fn libdata_msg(&mut self, m: Msg) {
        match m {
            Msg::Wrote(root, None) => {
                self.libdata.writes += 1;
                self.libdata.read_only.remove(&root);
            }
            Msg::Wrote(root, Some(e)) => {
                realhires::applog::warning(
                    "library",
                    &format!("{}: the library data cannot be written there ({e}); it is only read until the next start.", root),
                );
                self.libdata.read_only.insert(root, e);
            }
            Msg::Signature(root, known) => {
                self.libdata.signatures.insert(root, known);
            }
            Msg::Found(root, mut plan) => {
                let local = self.libdata_local();
                let mut l = local.lock().unwrap();
                if let Some(kept) = l.kept.get(&plan.library) {
                    plan.conflicts.retain(|(p, _)| !kept.contains(p)); // the user kept this computer's choice
                }
                self.libdata.found.retain(|(r, _)| *r != root);
                if plan.is_empty() {
                    l.seen.insert(plan.library.clone(), plan.written);
                    let _ = l.save(&ld::local_path());
                    self.libdata.dirty = true;
                } else {
                    realhires::applog::info("library", &format!("{root}: data from another computer was found ({}).", plan_lines(&plan).join(", ")));
                    self.libdata.found.push((root.clone(), plan));
                    self.libdata.hidden = false;
                    drop(l);
                    // 2.30 (issue #13 1bs, the user's ask: "make it so that's the default"): brought
                    // in at once, keeping this computer's choice where both changed the same thing
                    if self.scanner.cfg.library_data_auto && self.libdata.window.is_none() {
                        self.bring_in_found(&root);
                    }
                }
            }
            Msg::Moved(root, old) => self.library_moved(&old, &root),
            Msg::Analysis(root, n) => {
                if n > 0 {
                    realhires::applog::info("library", &format!("{root}: {n} rows of analysis from another computer were taken in."));
                    // 2.30 (1bs): the moods and loudness taken in are shown and used at once
                    self.load_moods();
                    self.reload_loudness();
                    self.scanner.load_fakes(); // 2.50.4: and what its Quality Check found, on the badges
                    if !self.libdata.analyses_wait {
                        self.analyse_moods(false);
                        self.measure_loudness(false);
                    }
                } else {
                    realhires::applog::info("library", &format!("{root}: the analysis from another computer has nothing this computer lacks."));
                }
            }
            Msg::Unread => {
                self.libdata_check();
            }
            Msg::Done => {}
        }
    }

    /// This computer's library folder is now at `new` (another drive letter or mount point):
    /// its likes, playlists, history and analysis follow.
    fn library_moved(&mut self, old: &str, new: &str) {
        let (old, new) = (ld::clean_root(old), ld::clean_root(new));
        if !self.libdata.moved.insert(new.clone()) {
            return; // once a session: the file says where the folder is now as soon as it is written
        }
        let rows = self.history.as_ref().map(|h| h.rename_root(&old, &new)).unwrap_or(0);
        let results = self.scanner.store.as_ref().map(|s| s.rename_root(&old, &new)).unwrap_or(0);
        let mut pairs = ld::moved_pairs(&self.state, &old, &new);
        // the songs read under the new folder, for the moods and loudness kept in memory
        let have: HashSet<String> = pairs.iter().map(|(_, n)| n.clone()).collect();
        for t in &self.lib.tracks {
            if let Some(o) = ld::rel_of(&new, &t.path).and_then(|r| ld::join(&old, &r)) {
                if !have.contains(&t.path) {
                    pairs.push((o, t.path.clone()));
                }
            }
        }
        crate::tagtools::paths_renamed(self, &pairs);
        // the folder's file says where it is now at once (no fingerprint is read for it)
        let job = self.write_job(true, false, false);
        for m in write_job(&job) {
            self.libdata_msg(m);
        }
        realhires::applog::info(
            "library",
            &format!("The library folder {old} is now {new}: its likes, playlists and history moved with it ({rows} rows of the library and {results} saved results)."),
        );
        self.libdata.message = Some((tr!("The library at {old} is now at {new}; its likes, playlists and history came along.", old = old, new = new), false));
    }

    /// The Library Data window for the first waiting library folder.
    pub fn open_library_data(&mut self) {
        let Some((root, plan)) = self.libdata.found.first().cloned() else { return };
        let n = plan.changed_playlists.len();
        self.libdata.window = Some(MergeWindow {
            origin: Origin::Library(root),
            plan,
            keep: Keep::Mine,
            choices: vec![PlaylistChoice::Merge; n],
            extras: false,
            replace: false,
            new_extras: 0,
        });
    }

    /// 2.30 (issue #13 1bs): another computer's data found in the library folder `root`,
    /// brought in without asking ("Bring in another computer's data by itself"): as Bring Them
    /// In does with the window's first choices (this computer's choice kept where both changed
    /// the same thing, playlists merged).  The sidebar's foot then says what came in.
    pub fn bring_in_found(&mut self, root: &str) {
        let Some(i) = self.libdata.found.iter().position(|(r, _)| r == root) else { return };
        let first = self.libdata.found.remove(i);
        self.libdata.found.insert(0, first);
        self.open_library_data();
        self.bring_in();
    }

    /// Bring Them In (or Import): the plan goes into this computer's data.
    pub fn bring_in(&mut self) {
        let Some(w) = self.libdata.window.take() else { return };
        let layout_before = self.state.layout.clone();
        let changed = ld::apply(&w.plan, &mut self.state, w.keep, &w.choices, realhires::store::now());
        if self.state.layout != layout_before {
            // 2.30 (issue #13 1bn): the other computer's layout, drawn at its sidebar width
            self.layout_ui.force_width = true;
        }
        let plays = self.history.as_ref().map(|h| h.add_plays(&w.plan.plays)).unwrap_or(0);
        if plays > 0 {
            self.history_gen += 1;
            self.shuffle_ranks = None;
            self.learned.forget(); // 2.40
        }
        if changed {
            self.likes_gen += 1;
            self.save_state();
            if !w.plan.song_moods.is_empty() {
                self.moods_changed();
            }
        }
        let lines = plan_lines(&w.plan);
        match w.origin {
            Origin::Library(root) => {
                let local = self.libdata_local();
                let mut l = local.lock().unwrap();
                l.seen.insert(w.plan.library.clone(), w.plan.written);
                if w.keep == Keep::Mine && !w.plan.conflicts.is_empty() {
                    let kept = l.kept.entry(w.plan.library.clone()).or_default();
                    kept.extend(w.plan.conflicts.iter().map(|(p, _)| p.clone()).filter(|p| !kept.contains(p)).collect::<Vec<_>>());
                }
                let _ = l.save(&ld::local_path());
                drop(l);
                self.libdata.found.retain(|(r, _)| *r != root);
            }
            Origin::File(_, export) => {
                if w.extras {
                    self.import_extras(&export);
                }
                if w.replace {
                    self.import_layout_and_settings(&export);
                }
            }
        }
        self.libdata.dirty = true;
        let text = if lines.is_empty() {
            tr!("Your data was brought in.").to_string()
        } else {
            tr!("Brought in: {what}.", what = lines.join(", "))
        };
        self.libdata.message = Some((text, false));
    }

    /// Not Now: the window closes; the row stays until × (and the data waits until the next start).
    pub fn not_now(&mut self) {
        if let Some(w) = self.libdata.window.take() {
            if matches!(w.origin, Origin::Library(_)) {
                self.libdata.hidden = true;
            }
        }
    }

    // ----------------------------------------------------------- export, import ---

    /// Export My Data… (the system's file dialog; tests call `export_my_data_to()`).
    pub fn export_my_data(&mut self) {
        #[cfg(not(test))]
        {
            let name = format!("{} data {}.json", realhires::APP_NAME, chrono::Local::now().format("%Y-%m-%d"));
            let file = crate::filepick::FileDialog::new()
                .set_title(tr!("Export My Data"))
                .add_filter(tr!("{app} data", app = realhires::APP_NAME), &["json"])
                .set_file_name(name)
                .save_file();
            if let Some(path) = file {
                self.export_my_data_to(path);
            }
        }
    }

    /// Import My Data… (the system's file dialog; tests call `import_my_data_from()`).
    pub fn import_my_data(&mut self) {
        if crate::folderbrowse::in_app() {
            self.open_file_browser(crate::folderbrowse::Import::MyData, tr!("Import My Data"), &["json"]);
            return;
        }
        #[cfg(not(test))]
        {
            let file = crate::filepick::FileDialog::new()
                .set_title(tr!("Import My Data"))
                .add_filter(tr!("{app} data", app = realhires::APP_NAME), &["json"])
                .add_filter(tr!("All files"), &["*"])
                .pick_file();
            if let Some(path) = file {
                self.import_my_data_from(path);
            }
        }
    }

    pub fn export_my_data_to(&mut self, path: PathBuf) {
        if self.libdata.busy.is_some() {
            return;
        }
        let roots = self.library_roots();
        let state = self.state.clone();
        let fps = self.libdata.fps.clone();
        let computer = self.libdata_local().lock().unwrap().computer.clone();
        let player: Vec<(String, Value)> = match self.state.to_json() {
            Value::Object(o) => o.into_iter().filter(|(k, _)| ld::PLAYER_KEYS.contains(&k.as_str())).collect(),
            _ => vec![],
        };
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("export-my-data".into()).spawn(move || {
            let lib = Library::open(None).ok();
            let results = ResultStore::open_to_look_up(None).ok();
            let plays = lib.as_ref().map(|l| l.plays(0.0, None)).unwrap_or_default();
            let src = ld::Source { state: &state, plays: &plays };
            let mut info = |p: &str| song_info(p, &fps, results.as_ref(), true);
            let mut libraries = vec![];
            for root in &roots {
                let mut d = ld::collect(root, &[], &src, &mut info, true);
                d.library = ld::read(root).and_then(Result::ok).map(|e| e.library).unwrap_or_default();
                libraries.push(d);
            }
            let elsewhere = ld::collect("", &roots, &src, &mut info, true);
            if !elsewhere.is_empty() {
                libraries.push(elsewhere);
            }
            let now = realhires::store::now();
            for l in libraries.iter_mut() {
                l.computer = computer.clone();
                l.written = now;
                l.app = realhires::VERSION.to_string();
            }
            let export = ld::Export {
                computer,
                written: now,
                app: realhires::VERSION.to_string(),
                libraries,
                player,
                files: own_files(),
            };
            let res = ld::write_file(&path, &export.text()).map(|_| Work::Exported(path)).map_err(|e| e.to_string());
            let _ = tx.send(res);
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.libdata.busy = Some((rx, true));
            self.libdata.message = None;
        }
    }

    pub fn import_my_data_from(&mut self, path: PathBuf) {
        if self.libdata.busy.is_some() {
            return;
        }
        let roots = self.library_roots();
        let state = self.state.clone();
        let fps = self.libdata.fps.clone();
        let tracks: Vec<(String, i64)> = self.lib.tracks.iter().map(|t| (t.path.clone(), t.size)).collect();
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("import-my-data".into()).spawn(move || {
            let res = ld::read_export(&path).map(|export| {
                let lib = Library::open(None).ok();
                let results = ResultStore::open_to_look_up(None).ok();
                let plays = lib.as_ref().map(|l| l.plays(0.0, None)).unwrap_or_default();
                let mut fp = |p: &str| song_info(p, &fps, results.as_ref(), true).map(|(_, f)| f).filter(|f| !f.is_empty());
                let mut plan = Plan::default();
                for data in &export.libraries {
                    // its own folder when it is here, then every library folder of this computer
                    let mut try_roots = vec![];
                    if data.root.is_empty() || Path::new(&data.root).is_dir() {
                        try_roots.push(data.root.clone());
                    }
                    try_roots.extend(roots.iter().filter(|r| data.root.is_empty() || !ld::same_root(r, &data.root)).cloned());
                    let mut m = ld::Matcher::new(try_roots, &tracks, &mut fp);
                    plan.extend(ld::plan(data, &state, &plays, &mut m));
                }
                plan.join_playlists();
                Work::Import(path, Box::new(export), plan)
            });
            let _ = tx.send(res);
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.libdata.busy = Some((rx, false));
            self.libdata.message = None;
        }
    }

    fn open_import(&mut self, path: PathBuf, export: Box<ld::Export>, plan: Plan) {
        let n = plan.changed_playlists.len();
        let new_extras = self.count_new_extras(&export);
        self.libdata.window = Some(MergeWindow {
            origin: Origin::File(path, export),
            plan,
            keep: Keep::Mine,
            choices: vec![PlaylistChoice::Merge; n],
            extras: true,
            replace: false,
            new_extras,
        });
    }

    /// How many of an export's presets, themes, tabs and components this computer has not.
    fn count_new_extras(&self, e: &ld::Export) -> usize {
        let st = export_state(e);
        let eq = st.eq_presets.iter().filter(|p| self.state.eq_preset(&p.name).is_none()).count();
        let dsp = st.dsp.presets.iter().filter(|p| !self.state.dsp.presets.iter().any(|h| h.name == p.name)).count();
        let files = e.files.iter().filter(|(n, _)| own_file_path(n).is_some_and(|p| !p.exists())).count();
        let themes = self.export_themes(e).len();
        eq + dsp + files + themes
    }

    /// The themes of an export's themes.json whose names are not taken here.
    fn export_themes(&self, e: &ld::Export) -> Vec<realhires::themes::Theme> {
        let Some((_, text)) = e.files.iter().find(|(n, _)| n == "themes.json") else { return vec![] };
        let Ok(v) = json::parse(text) else { return vec![] };
        let all = self.all_themes();
        let mut out: Vec<realhires::themes::Theme> = vec![];
        for t in v.get("themes").and_then(Value::as_array).into_iter().flatten() {
            if let Some(t) = realhires::themes::normalize(t) {
                let taken = all.iter().chain(&out).any(|h| h.name.to_lowercase() == t.name.to_lowercase())
                    || realhires::themes::builtin(&t.name).is_some();
                if !taken {
                    out.push(t);
                }
            }
        }
        out
    }

    /// An import's EQ and DSP chain presets, themes, tabs and components whose names are not
    /// taken here (nothing of this computer's is replaced).
    fn import_extras(&mut self, e: &ld::Export) {
        let st = export_state(e);
        let mut state_changed = false;
        for p in st.eq_presets {
            if self.state.eq_preset(&p.name).is_none() {
                self.state.eq_presets.push(p);
                state_changed = true;
            }
        }
        for p in st.dsp.presets {
            if !self.state.dsp.presets.iter().any(|h| h.name == p.name) {
                self.state.dsp.presets.push(p);
                state_changed = true;
            }
        }
        if state_changed {
            self.save_state();
        }
        let themes = self.export_themes(e);
        if !themes.is_empty() {
            self.custom_themes.extend(themes);
        }
        for (name, text) in &e.files {
            if let Some(path) = own_file_path(name) {
                if !path.exists() {
                    if let Err(err) = ld::write_file(&path, text) {
                        realhires::applog::warning("library", &format!("{}: {err}", path.display()));
                    }
                }
            }
        }
        self.themes_changed();
        self.reload_tabs();
        self.reload_components();
    }

    /// Use its layout and settings: the library folders, the sound device and the Fix
    /// folders stay this computer's.
    fn import_layout_and_settings(&mut self, e: &ld::Export) {
        if e.player.iter().any(|(k, _)| k == "layout") {
            self.set_layout(export_state(e).layout);
        }
        let Some((_, text)) = e.files.iter().find(|(n, _)| n == "settings.json") else { return };
        let Ok(v) = json::parse(text) else { return };
        let mut new = realhires::settings::Settings::from_json(&v);
        let here = self.scanner.cfg.clone();
        new.library_folders = here.library_folders;
        new.output_device = here.output_device;
        new.fix_backup_folder = here.fix_backup_folder;
        new.fix_folder = here.fix_folder;
        *self.settings_draft() = new;
        self.settings_changed();
    }

    /// Settings → Library's part: the buttons and what waits.
    pub(crate) fn library_data_settings(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        use crate::pages::{setting_actions, setting_button};
        let phone = crate::phone::is_phone(ui.ctx());
        if phone {
            ui.add_space(12.0);
        }
        setting_actions(ui, |ui| {
            let busy = self.libdata.busy.is_some();
            if setting_button(ui, tr!("Export My Data…"), !busy)
                .on_hover_text(tr!("Save your likes, playlists, play history, colour labels, EQ presets, themes, tabs, DSP components, layout and settings in one file, as a backup or for another computer"))
                .clicked()
            {
                self.export_my_data();
            }
            if setting_button(ui, tr!("Import My Data…"), !busy)
                .on_hover_text(tr!("Bring in a file of Export My Data: what it adds is shown before anything changes"))
                .clicked()
            {
                self.import_my_data();
            }
            if !self.libdata.found.is_empty() && setting_button(ui, tr!("Data from another computer…"), true).clicked() {
                self.open_library_data();
            }
        });
        if !self.libdata.read_only.is_empty() {
            let mut folders: Vec<&String> = self.libdata.read_only.keys().collect();
            folders.sort();
            let list = folders.iter().map(|f| f.as_str()).collect::<Vec<_>>().join("; ");
            if phone {
                // APK 1.2: not an alarm in red; the app writes there again once it may
                // (`libdata_access_changed()`)
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr!(
                        "Your likes, playlists and history are not saved in {folders} yet, because the app may not write there. They stay on this phone meanwhile, and are saved there once \"All files access\" is on.",
                        folders = list
                    ))
                    .color(pal.secondary),
                );
            } else {
                ui.label(
                    RichText::new(tr!("The library data cannot be written into {folders}, so it is only read there.", folders = list))
                        .color(crate::style::error_color(pal)),
                );
            }
        }
        if let Some((text, bad)) = &self.libdata.message {
            let color = if *bad { crate::style::error_color(pal) } else { pal.secondary };
            ui.label(RichText::new(text).color(color));
        }
    }
}

/// The Library Data window; true while it is open (Esc belongs to it then).
pub fn library_data_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    if p.libdata.window.is_none() {
        return false;
    }
    let mut open = true;
    let screen = ctx.content_rect();
    let (mut bring, mut later) = (false, false);
    egui::Window::new(tr!("Library Data"))
        .id(egui::Id::unique("player-library-data"))
        
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .phone_page(ctx, &mut open, tr!("Library Data"))
        .show(ctx, |ui| {
            let width = 540.0f32.min(screen.width() - 80.0);
            ui.set_width(width);
            let w = p.libdata.window.as_mut().unwrap();
            let file = matches!(w.origin, Origin::File(..));
            match &w.origin {
                Origin::Library(root) => {
                    ui.label(RichText::new(tr!("Data from another computer")).font(crate::look::title(18.0)).color(pal.text));
                    ui.label(RichText::new(root.as_str()).color(pal.secondary));
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr!("This library folder holds data from another computer that this one does not have yet:")).color(pal.text));
                }
                Origin::File(path, _) => {
                    ui.label(RichText::new(tr!("Import My Data")).font(crate::look::title(18.0)).color(pal.text));
                    ui.label(RichText::new(path.display().to_string()).color(pal.secondary));
                    ui.add_space(6.0);
                    if !w.plan.is_empty() {
                        ui.label(RichText::new(tr!("This file holds data that this computer does not have yet:")).color(pal.text));
                    }
                }
            }
            egui::ScrollArea::vertical().id_salt("library-data-scroll").max_height((screen.height() - 300.0).clamp(120.0, 420.0)).show(ui, |ui| {
                for line in plan_lines(&w.plan) {
                    ui.label(RichText::new(format!("•  {line}")).color(pal.text));
                }
                if file && w.plan.is_empty() {
                    ui.label(RichText::new(tr!("Its likes, playlists and history are here already.")).color(pal.secondary));
                }
                if w.plan.missing > 0 {
                    ui.label(
                        RichText::new(count(w.plan.missing, n_!("1 song it speaks of is not on this computer, so its like, playlist place or label is left out."), n_!("{n} songs it speaks of are not on this computer, so their likes, playlist places and labels are left out.")))
                            .color(pal.secondary),
                    );
                }
                if !w.plan.conflicts.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(count(w.plan.conflicts.len(), n_!("1 song is liked on one computer and disliked on the other."), n_!("{n} songs are liked on one computer and disliked on the other.")))
                            .strong()
                            .color(pal.text),
                    );
                    ui.radio_value(&mut w.keep, Keep::Mine, tr!("Keep this computer's choice"));
                    ui.radio_value(&mut w.keep, Keep::Theirs, tr!("Take the other computer's choice"));
                }
                if !w.plan.changed_playlists.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr!("These playlists have the same name here but other songs:")).strong().color(pal.text));
                    for (i, (id, pl)) in w.plan.changed_playlists.iter().enumerate() {
                        let here = p.state.playlist(id).map(|h| h.songs.clone()).unwrap_or_default();
                        let more = pl.songs.iter().filter(|s| !here.contains(s)).count();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&pl.name).color(pal.text));
                            ui.label(RichText::new(count(more, n_!("(1 song more)"), n_!("({n} songs more)"))).color(pal.secondary));
                            let names = [tr!("Merge them"), tr!("Keep both"), tr!("Keep this computer's")];
                            let at = ld::PLAYLIST_CHOICES.iter().position(|c| *c == w.choices[i]).unwrap_or(0);
                            egui::ComboBox::from_id_salt(("library-data-playlist", i)).selected_text(names[at]).show_ui(ui, |ui| {
                                for (c, n) in ld::PLAYLIST_CHOICES.iter().zip(names) {
                                    ui.selectable_value(&mut w.choices[i], *c, n);
                                }
                            });
                        });
                    }
                }
            });
            if let Origin::File(..) = w.origin {
                ui.add_space(6.0);
                ui.checkbox(
                    &mut w.extras,
                    count(w.new_extras, n_!("Also bring in its EQ presets, themes, tabs and DSP components (1 is new here)"), n_!("Also bring in its EQ presets, themes, tabs and DSP components ({n} are new here)")),
                );
                ui.checkbox(&mut w.replace, tr!("Use its layout and settings (the library folders and the sound device stay this computer's)"));
            } else {
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(tr!("Until you bring it in, this computer's changes are not written into this library folder, so nothing of the other computer is lost.")).color(pal.secondary),
                    )
                    .wrap(),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = if file { tr!("Import") } else { tr!("Bring Them In") };
                bring = crate::style::primary_button(ui, label, true).clicked();
                later = ui.button(if file { tr!("Cancel") } else { tr!("Not Now") }).clicked();
            });
        });
    if bring {
        p.bring_in();
    } else if later || !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        p.not_now();
    }
    true
}
