//! Background work for the desktop app: listing sources, looking up saved
//! results, scanning, drawing graphs, loading covers and fixing.  Every thread
//! posts `Msg`s to the UI thread and asks egui to repaint.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use realhires::analysis::Plot;
use realhires::eta::file_sizes;
use realhires::fix::{prepare_gapless, run_fix_in, FixGate, FixOutcome, FixPlan};
use realhires::lyrics::LyricsOutcome;
use realhires::lyricsqueue::{BatchPost, JobEvent, JobPost};
use realhires::paths::{abspath, walk_audio_files};
use realhires::settings::Settings;
use realhires::store::{open_store, plot_from_blobs, plot_to_blobs, settings_key, ResultStore};
use realhires::verdict::{analyze_file, FileResult};

pub enum Msg {
    /// files found in a source, each with its stamp (2.6, 1p: Refresh tells changed files by it)
    Listing { source: String, batch: Vec<(String, Option<Stamp>)> },
    Listed { source: String },
    /// 2.6 (1p): what a Refresh found (`start_refresh()`)
    Refreshed { id: u64, found: Box<RefreshFound> },
    Saved { gen: u64, results: Vec<FileResult> },
    SavedDone { gen: u64 },
    ScanTotal { scan: u64, total: usize },
    Analysing { scan: u64, todo: Vec<String>, sizes: HashMap<String, u64> },
    Result { scan: u64, result: Box<FileResult> },
    ScanDone { scan: u64, stopped: bool },
    Cover { key: String, png: Option<Vec<u8>> },
    Graphs { path: String, plot: Option<Plot> },
    FixStatus(String),
    FixStart(String),
    FixDone(Box<FixOutcome>),
    FixFinished,
    /// 2.50.4: the fakes among the saved results (`start_fakes()`), and which reading of them it is
    Fakes(u64, Vec<realhires::store::FakeFile>),
    LyricsStart { run: u64, path: String },
    LyricsDone { run: u64, outcome: Box<LyricsOutcome> },
    LyricsFinished { run: u64, stopped: bool },
    /// "Lyrics while scanning" (2.0): one song of the scan's batch done (None: stopped).
    ScanLyrics { batch: u64, outcome: Option<Box<LyricsOutcome>> },
}

/// Sends messages to the UI thread and wakes it up.
#[derive(Clone)]
pub struct Post {
    tx: Sender<Msg>,
    ctx: egui::Context,
}

impl Post {
    pub fn new(ctx: egui::Context) -> (Post, Receiver<Msg>) {
        let (tx, rx) = mpsc::channel();
        (Post { tx, ctx }, rx)
    }
    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
        self.ctx.request_repaint();
    }
}

// ----------------------------------------------------------------- listing ---

/// A listed file's (size, modification time in ns) as the saved results key them
/// (`store::stat()`); a Refresh calls a file whose stamp differs changed (2.6, 1p).
pub type Stamp = (i64, i64);

/// The stamp of a file now (None: it cannot be read).
pub fn stamp_of(path: &str) -> Option<Stamp> {
    realhires::store::stat(path).ok()
}

/// Find the audio files of one added folder or file, posting them in batches
/// (every 500 files or 0.25 s), so big libraries appear progressively.
pub fn list_source(source: String, cfg: &Settings, post: Post, cancel: Arc<AtomicBool>) {
    let exts = cfg.extension_set();
    let recursive = cfg.recursive;
    std::thread::spawn(move || {
        let mut batch = vec![];
        let mut last = Instant::now();
        walk_audio_files(&source, recursive, &exts, &mut |f| {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            let f = abspath(&f);
            let stamp = stamp_of(&f);
            batch.push((f, stamp));
            if batch.len() >= 500 || last.elapsed() > Duration::from_millis(250) {
                post.send(Msg::Listing { source: source.clone(), batch: std::mem::take(&mut batch) });
                last = Instant::now();
            }
            true
        });
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if !batch.is_empty() {
            post.send(Msg::Listing { source: source.clone(), batch });
        }
        post.send(Msg::Listed { source });
    });
}

/// What a Refresh found (2.6, 1p): every source's files as they are now, each with its
/// stamp, and the saved results of the files that are new or changed since they were
/// listed (a renamed or moved file's through the store's fingerprint), so they show at once.
pub struct RefreshFound {
    pub files: Vec<(String, Vec<(String, Option<Stamp>)>)>,
    pub saved: HashMap<String, FileResult>,
}

/// Refresh (2.6, 1p): list every source again in a thread, as `list_source()` does, and look
/// up the saved results of the files that are not in `known` (the files listed so far with
/// their stamps) or whose stamp differs; posts one `Msg::Refreshed` with everything.
pub fn start_refresh(
    id: u64,
    sources: Vec<String>,
    known: HashMap<String, Option<Stamp>>,
    cfg: Settings,
    wanted: Option<f64>,
    post: Post,
    cancel: Arc<AtomicBool>,
) {
    let exts = cfg.extension_set();
    std::thread::spawn(move || {
        let mut files = vec![];
        let mut fresh = vec![];
        let mut seen = HashSet::new();
        for source in sources {
            let mut list = vec![];
            walk_audio_files(&source, cfg.recursive, &exts, &mut |f| {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                let f = abspath(&f);
                let stamp = stamp_of(&f);
                if seen.insert(f.clone()) && known.get(&f).is_none_or(|k| *k != stamp) {
                    fresh.push(f.clone());
                }
                list.push((f, stamp));
                true
            });
            files.push((source, list));
        }
        let mut saved = HashMap::new();
        if !fresh.is_empty() && !cancel.load(Ordering::Relaxed) {
            // the worker's own connection: a SQLite connection belongs to its thread
            if let Some(st) = open_store(&cfg) {
                let skey = settings_key(&cfg);
                for p in fresh {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(r) = st.lookup(&p, &skey, wanted) {
                        saved.insert(p, r);
                    }
                }
            }
        }
        if !cancel.load(Ordering::Relaxed) {
            post.send(Msg::Refreshed { id, found: Box::new(RefreshFound { files, saved }) });
        }
    });
}

// ------------------------------------------------------------ saved results ---

pub struct LookupRequest {
    pub gen: u64,
    pub cfg: Settings,
    pub wanted: Option<f64>,
    pub paths: Vec<String>,
}

/// A thread that answers lookups of saved results for newly listed files, so
/// files checked before show their verdict without a scan.
pub fn start_lookup(post: Post) -> Sender<LookupRequest> {
    let (tx, rx) = mpsc::channel::<LookupRequest>();
    std::thread::spawn(move || {
        let mut store = None;
        let mut store_key = (false, -1i64);
        while let Ok(req) = rx.recv() {
            let key = (req.cfg.save_results, req.cfg.saved_graphs_mb);
            if store.is_none() || key != store_key {
                store = open_store(&req.cfg);
                store_key = key;
            }
            let mut found = vec![];
            if let Some(st) = store.as_ref() {
                let skey = settings_key(&req.cfg);
                for p in &req.paths {
                    if let Some(r) = st.lookup(p, &skey, req.wanted) {
                        found.push(r);
                    }
                    if found.len() >= 200 {
                        post.send(Msg::Saved { gen: req.gen, results: std::mem::take(&mut found) });
                    }
                }
            }
            if !found.is_empty() {
                post.send(Msg::Saved { gen: req.gen, results: found });
            }
            post.send(Msg::SavedDone { gen: req.gen });
        }
    });
    tx
}

// ----------------------------------------------------------------- scanning ---

pub struct ScanJob {
    pub stop: Arc<AtomicBool>,
}

/// Post the saved result of every unchanged file, analyse the others in
/// `jobs` threads, save each new result with its graphs and post it.  `force`
/// analyses every file again.
pub fn start_scan(
    id: u64,
    files: Vec<String>,
    cfg: Settings,
    max_seconds: Option<f64>,
    force: bool,
    jobs: usize,
    post: Post,
) -> ScanJob {
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    std::thread::spawn(move || {
        post.send(Msg::ScanTotal { scan: id, total: files.len() });
        let mut store = open_store(&cfg);
        let skey = settings_key(&cfg);
        let mut todo = files.clone();
        if let (Some(st), false) = (store.as_ref(), force) {
            todo.clear();
            for f in &files {
                if stop2.load(Ordering::Relaxed) {
                    break;
                }
                match saved_result(st, f, &skey, max_seconds, &cfg) {
                    Some(r) => post.send(Msg::Result { scan: id, result: Box::new(r) }),
                    None => todo.push(f.clone()),
                }
            }
        }
        if todo.is_empty() || stop2.load(Ordering::Relaxed) {
            post.send(Msg::ScanDone { scan: id, stopped: stop2.load(Ordering::Relaxed) });
            return;
        }
        post.send(Msg::Analysing { scan: id, sizes: file_sizes(todo.iter()), todo: todo.clone() });
        let (rtx, rrx) = mpsc::channel::<FileResult>();
        let next = Arc::new(AtomicUsize::new(0));
        let todo = Arc::new(todo);
        let cfg = Arc::new(cfg);
        let workers = jobs.min(todo.len()).max(1);
        for _ in 0..workers {
            let (rtx, next, todo, cfg, stop, skey) = (rtx.clone(), next.clone(), todo.clone(), cfg.clone(), stop2.clone(), skey.clone());
            std::thread::spawn(move || {
                realhires::background_thread(); // issue #13 item 9: below the screen on a phone
                let saved = if force { None } else { open_store(&cfg) };
                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(f) = todo.get(i) else { break };
                    // 2.50.3: another computer's result may have been taken in since the scan
                    // began (`librarydata`)
                    let there = saved.as_ref().and_then(|st| saved_result(st, f, &skey, max_seconds, &cfg));
                    let r = there.unwrap_or_else(|| analyze_file(f, max_seconds, false, true, Some(&cfg)));
                    realhires::applog::scan_failure(&r); // 2.6 (12): an analysis that failed, with FFmpeg's words
                    if rtx.send(r).is_err() {
                        break;
                    }
                }
            });
        }
        drop(rtx);
        for r in rrx {
            if let Some(st) = store.as_mut().filter(|_| r.saved.is_none()) {
                st.put(&r, &skey, max_seconds, r.plot.as_ref());
            }
            post.send(Msg::Result { scan: id, result: Box::new(r) });
        }
        post.send(Msg::ScanDone { scan: id, stopped: stop2.load(Ordering::Relaxed) });
    });
    ScanJob { stop }
}

/// The saved result a scan uses instead of analysing the file (one of older detection rules
/// only while Settings does not ask to analyse those again).
fn saved_result(st: &ResultStore, path: &str, skey: &str, max_seconds: Option<f64>, cfg: &Settings) -> Option<FileResult> {
    st.lookup(path, skey, max_seconds).filter(|r| !(cfg.rescan_outdated && r.saved.as_ref().is_some_and(|s| s.outdated)))
}

// ------------------------------------------------------------------ graphs ---

/// Draws the graphs of saved results whose graphs were not saved, one at a
/// time; only the latest request waits.
/// The next file to draw graphs for, and how many seconds of it.
type GraphJob = Arc<Mutex<Option<(String, Option<f64>)>>>;

pub struct GraphWorker {
    next: GraphJob,
    wake: Sender<()>,
    pub busy: Option<String>,
}

impl GraphWorker {
    pub fn start(cfg: Settings, post: Post) -> GraphWorker {
        let next: GraphJob = Arc::new(Mutex::new(None));
        let (wake, rx) = mpsc::channel::<()>();
        let slot = next.clone();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                let job = slot.lock().unwrap().take();
                if let Some((path, secs)) = job {
                    let r = analyze_file(&path, secs, false, true, Some(&cfg));
                    post.send(Msg::Graphs { path, plot: r.plot });
                }
            }
        });
        GraphWorker { next, wake, busy: None }
    }

    pub fn request(&mut self, path: &str, seconds: Option<f64>) {
        *self.next.lock().unwrap() = Some((path.to_string(), seconds));
        self.busy = Some(path.to_string());
        let _ = self.wake.send(());
    }
}

// ------------------------------------------------------------------- covers ---

pub fn start_covers(post: Post) -> Sender<(String, Vec<String>)> {
    let (tx, rx) = mpsc::channel::<(String, Vec<String>)>();
    std::thread::spawn(move || {
        realhires::background_thread();
        while let Ok((key, tracks)) = rx.recv() {
            let png = realhires::covers::cached_cover_png(&tracks, 150); // kept on disk: made only once
            post.send(Msg::Cover { key, png });
        }
    });
    tx
}

// --------------------------------------------------------------------- fix ---

/// Read the gapless joins first (before any file is replaced), then fix the
/// files in up to 8 threads.  `gate` stops it: the files not begun stay as they are.
pub fn start_fix(
    mut plans: Vec<FixPlan>,
    everything: Vec<FileResult>,
    cfg: Settings,
    jobs: usize,
    post: Post,
    gate: Arc<FixGate>,
) {
    std::thread::spawn(move || {
        let p2 = post.clone();
        let joins = prepare_gapless(&mut plans, &everything, &mut |m| p2.send(Msg::FixStatus(m.to_string())));
        if joins > 0 {
            post.send(Msg::FixStatus(realhires::tr!("Fixing… ({n} gapless join(s) kept seamless)", n = joins)));
        }
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..jobs.clamp(1, 8).min(plans.len().max(1)) {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(p) = plans.get(i).filter(|_| !gate.stopped()) else { break };
                    post.send(Msg::FixStart(p.source.clone()));
                    let o = run_fix_in(p, &cfg, &gate);
                    post.send(Msg::FixDone(Box::new(o)));
                });
            }
        });
        post.send(Msg::FixFinished);
    });
}

/// 2.50.4: read the fakes among the saved results in `db`, for the player's quality badges.
/// `graphs_mb`: the room for saved graphs in the settings, which closing the database keeps to.
pub fn start_fakes(id: u64, db: PathBuf, graphs_mb: f64, skey: String, post: Post) {
    std::thread::spawn(move || {
        realhires::background_thread();
        let fakes = ResultStore::open(Some(&db), graphs_mb).map(|s| s.fakes(&skey));
        post.send(Msg::Fakes(id, fakes.unwrap_or_default()));
    });
}

// ------------------------------------------------------------------ lyrics ---

/// What a lyrics window's job in the app's one LRCLIB worker (2.6, 1y:
/// `realhires::lyricsqueue`) posts: the window's `run` id with each event.
pub fn job_poster(run: u64, post: Post) -> JobPost {
    Box::new(move |e| {
        post.send(match e {
            JobEvent::Start(path) => Msg::LyricsStart { run, path },
            JobEvent::Done(outcome) => Msg::LyricsDone { run, outcome },
            JobEvent::Finished { stopped } => Msg::LyricsFinished { run, stopped },
        })
    })
}

/// What the scan's batch posts after each song ("Download lyrics while scanning", 2.0).
pub fn batch_poster(post: Post) -> BatchPost {
    Arc::new(move |batch, outcome| post.send(Msg::ScanLyrics { batch, outcome }))
}

// --------------------------------------------------------------- plot cache ---

/// Keeps each file's graphs on disk instead of in memory, so libraries with
/// thousands of files do not fill the RAM.
pub struct PlotCache {
    dir: PathBuf,
    index: HashMap<String, PathBuf>,
    /// the number of the next file: never one in use (2.6, 1p: the index's length was, once
    /// a file's graphs were put twice or forgotten, and another file's graphs were overwritten)
    next: usize,
}

impl PlotCache {
    pub fn new() -> PlotCache {
        let nanos =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("realhires-{}-{nanos:x}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        PlotCache { dir, index: HashMap::new(), next: 0 }
    }

    pub fn put(&mut self, path: &str, plot: &Plot) {
        let (g, s) = plot_to_blobs(plot);
        let file = self.dir.join(format!("{}.plot", self.next));
        self.next += 1;
        let mut data = (g.len() as u64).to_le_bytes().to_vec();
        data.extend_from_slice(&g);
        if let Some(s) = s {
            data.extend_from_slice(&s);
        }
        if std::fs::File::create(&file).and_then(|mut f| f.write_all(&data)).is_ok() {
            if let Some(old) = self.index.insert(path.to_string(), file) {
                let _ = std::fs::remove_file(old);
            }
        }
    }

    pub fn get(&self, path: &str) -> Option<Plot> {
        let file = self.index.get(path)?;
        let mut data = vec![];
        std::fs::File::open(file).ok()?.read_to_end(&mut data).ok()?;
        let n = u64::from_le_bytes(data.get(..8)?.try_into().ok()?) as usize;
        let g = data.get(8..8 + n)?;
        let s = &data[8 + n..];
        plot_from_blobs(g, if s.is_empty() { None } else { Some(s) })
    }

    /// Drop a file's graphs (2.6, 1p: the file changed, so they no longer describe it).
    pub fn forget(&mut self, path: &str) {
        if let Some(file) = self.index.remove(path) {
            let _ = std::fs::remove_file(file);
        }
    }

    pub fn clear(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::create_dir_all(&self.dir);
        self.index.clear();
    }
}

impl Drop for PlotCache {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.50.3 (the user's report "Mac is rescanning the entire library for moods and such"): a
    /// result that comes in from another computer while a scan runs is used, and its song not
    /// analysed again.  The scan is held at its first file, a pipe nothing is written into yet.
    #[cfg(unix)]
    #[test]
    fn a_scan_uses_results_that_come_in_meanwhile_2503() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("rhr-scan2503-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
        std::env::set_var(realhires::applog::LOGS_ENV, dir.join("logs"));
        let path = |name: &str| abspath(&dir.join(name).to_string_lossy());
        let (held, song) = (path("a.flac"), path("b.flac"));
        assert!(std::process::Command::new("mkfifo").arg(&held).status().unwrap().success());
        std::fs::write(&song, b"0123456789").unwrap();
        let cfg = Settings::default();
        let (post, rx) = Post::new(egui::Context::default());
        let _job = start_scan(7, vec![held.clone(), song.clone()], cfg.clone(), None, false, 1, post);
        let next = || rx.recv_timeout(Duration::from_secs(60)).expect("the scan goes on");
        while !matches!(next(), Msg::Analysing { .. }) {}
        // the other computer's result (no analysis would call these ten bytes CD quality)
        let there = FileResult { summary: "From the PC".into(), ..FileResult::new(&song, realhires::verdict::Verdict::NotHires) };
        assert!(open_store(&cfg).unwrap().put(&there, &settings_key(&cfg), None, None));
        // the first file ends: every reader of the pipe finds nothing in it
        let (over, pipe) = (Arc::new(AtomicBool::new(false)), held.clone());
        let ended = over.clone();
        let feeder = std::thread::spawn(move || {
            use std::os::unix::fs::OpenOptionsExt;
            const O_NONBLOCK: i32 = if cfg!(target_os = "macos") { 0x4 } else { 0x800 };
            while !ended.load(Ordering::Relaxed) {
                // (opened without waiting: it fails while nobody reads)
                let _ = std::fs::OpenOptions::new().write(true).custom_flags(O_NONBLOCK).open(&pipe);
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let mut results = vec![];
        loop {
            match next() {
                Msg::Result { result, .. } => results.push(*result),
                Msg::ScanDone { stopped, .. } => break assert!(!stopped),
                _ => {}
            }
        }
        over.store(true, Ordering::Relaxed);
        feeder.join().unwrap();
        assert_eq!(results.iter().map(|r| &r.path).collect::<Vec<_>>(), [&held, &song]);
        assert_eq!((results[1].summary.as_str(), results[1].saved.is_some()), ("From the PC", true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
