//! One LRCLIB worker per app (2.6, item 1y of docs/player-spec.md); the Python
//! twin is `realhires/lyricsqueue.py`, whose docstring tells the story.
//!
//! LRCLIB asks programs to send one request at a time.  An app has one
//! `LyricsQueue`: one thread with one `LrclibClient`, which looks up the songs
//! the user asks for (`submit()`: Get lyrics, the lyrics window, an album, the
//! library) first, one job after the other, and the songs of the scan
//! (`new_batch()` and `add()`, "Download lyrics while scanning") whenever no
//! job waits: the batch pauses after the song it is looking up when a job comes
//! and carries on after it.  The songs a batch has left are counted from its own
//! queue (`BatchCounts::left`), so the count is zero once the queue is empty,
//! whatever happened to the songs (saved, not found, skipped, failed, stopped or
//! removed).  `stop_batch()` stops only the batch; a job stops when its own flag
//! is set.

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use crate::lyrics::{fetch_for_file, fetch_with_names, LookupNames, LrclibClient, LyricsOutcome, Status};
use crate::settings::Settings;
use crate::verdict::FileResult;

/// The sentence of a song whose lookup ended with an error nobody expected
/// (logged in full).
pub const UNEXPECTED: &str = "The lyrics could not be looked up: {error}";

/// What a job tells its window, as the lyrics window's own worker did before.
#[derive(Debug)]
pub enum JobEvent {
    Start(String),
    Done(Box<LyricsOutcome>),
    Finished { stopped: bool },
}

pub type JobPost = Box<dyn FnMut(JobEvent) + Send>;
/// After each song of a batch: its id and the outcome (None: stopped).
pub type BatchPost = Arc<dyn Fn(u64, Option<Box<LyricsOutcome>>) + Send + Sync>;
pub type MakeClient = Box<dyn Fn(&str) -> LrclibClient + Send + Sync>;

/// Where a batch stands: `total` songs added, `done` looked up (`saved` with
/// lyrics saved, `not_found` without any on LRCLIB), `left` waiting or being
/// looked up, `paused` while the user's songs go first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatchCounts {
    pub total: usize,
    pub done: usize,
    pub saved: usize,
    pub not_found: usize,
    pub left: usize,
    pub stopped: bool,
    pub paused: bool,
}

struct Job {
    paths: Vec<String>,
    cfg: Settings,
    results: HashMap<String, FileResult>,
    stop: Arc<AtomicBool>,
    post: JobPost,
    /// 2.6 (1ak): names typed for a song's lookup instead of its tags
    names: HashMap<String, LookupNames>,
}

struct Batch {
    id: u64,
    cfg: Arc<Settings>,
    todo: VecDeque<(String, Option<FileResult>)>,
    seen: HashSet<String>,
    stop: Arc<AtomicBool>,
    total: usize,
    done: usize,
    saved: usize,
    not_found: usize,
    current: Option<String>,
    post: BatchPost,
}

impl Batch {
    fn halt(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.todo.clear();
    }
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    job_running: bool,
    batch: Option<Batch>,
    closed: bool,
    thread: bool,
    next_batch: u64,
}

impl State {
    fn job_waits(&self) -> bool {
        self.job_running || !self.jobs.is_empty()
    }
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    make_client: MakeClient,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

enum Item {
    Job(Job),
    Batch { id: u64, cfg: Arc<Settings>, path: String, result: Option<FileResult>, stop: Arc<AtomicBool>, post: BatchPost },
}

/// The app's one LRCLIB worker: the user's jobs first, then the scan's batch.
pub struct LyricsQueue {
    shared: Arc<Shared>,
}

impl Default for LyricsQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for LyricsQueue {
    fn drop(&mut self) {
        self.close();
    }
}

impl LyricsQueue {
    pub fn new() -> Self {
        Self::with_client(Box::new(LrclibClient::new))
    }

    /// With the clients made by `make` (tests count and watch their requests).
    pub fn with_client(make: MakeClient) -> Self {
        LyricsQueue { shared: Arc::new(Shared { state: Mutex::new(State::default()), cv: Condvar::new(), make_client: make }) }
    }

    /// Look these songs up before any song of the scan (after the song it is doing).
    pub fn submit(
        &self,
        paths: Vec<String>,
        cfg: Settings,
        results: HashMap<String, FileResult>,
        stop: Arc<AtomicBool>,
        post: JobPost,
    ) {
        {
            let mut st = self.shared.lock();
            st.jobs.push_back(Job { paths, cfg, results, stop, post, names: HashMap::new() });
        }
        self.shared.cv.notify_all();
        self.ensure_thread();
    }

    /// Look one song up with the names typed instead of its tags (2.6, 1ak), before any song
    /// of the scan, as `submit()` does.
    pub fn submit_named(
        &self,
        path: String,
        names: LookupNames,
        cfg: Settings,
        results: HashMap<String, FileResult>,
        stop: Arc<AtomicBool>,
        post: JobPost,
    ) {
        {
            let mut st = self.shared.lock();
            let names = HashMap::from([(path.clone(), names)]);
            st.jobs.push_back(Job { paths: vec![path], cfg, results, stop, post, names });
        }
        self.shared.cv.notify_all();
        self.ensure_thread();
    }

    /// A new scan's batch; the previous batch stops (after the song it is doing).
    pub fn new_batch(&self, cfg: Settings, post: BatchPost) -> u64 {
        let mut st = self.shared.lock();
        if let Some(b) = st.batch.as_mut() {
            b.halt();
        }
        st.next_batch += 1;
        let id = st.next_batch;
        st.batch = Some(Batch {
            id,
            cfg: Arc::new(cfg),
            todo: VecDeque::new(),
            seen: HashSet::new(),
            stop: Arc::new(AtomicBool::new(false)),
            total: 0,
            done: 0,
            saved: 0,
            not_found: 0,
            current: None,
            post,
        });
        id
    }

    /// Queue a song of the scan (once; never for a stopped or replaced batch).
    pub fn add(&self, batch: u64, path: &str, result: Option<FileResult>) -> bool {
        {
            let mut st = self.shared.lock();
            if st.closed {
                return false;
            }
            let Some(b) = st.batch.as_mut().filter(|b| b.id == batch) else { return false };
            if b.stop.load(Ordering::SeqCst) || !b.seen.insert(path.to_string()) {
                return false;
            }
            b.todo.push_back((path.to_string(), result));
            b.total += 1;
        }
        self.shared.cv.notify_all();
        self.ensure_thread();
        true
    }

    /// Take the queued songs for which `gone(path)` holds out of the batch
    /// (songs removed from the list); they no longer count as left or added.
    pub fn remove(&self, batch: u64, gone: impl Fn(&str) -> bool) -> usize {
        let mut st = self.shared.lock();
        let Some(b) = st.batch.as_mut().filter(|b| b.id == batch) else { return 0 };
        let before = b.todo.len();
        b.todo.retain(|(p, _)| !gone(p));
        let n = before - b.todo.len();
        b.total -= n;
        n
    }

    /// Stop the batch (the song it is looking up is broken off); jobs go on.
    pub fn stop_batch(&self, batch: u64) {
        {
            let mut st = self.shared.lock();
            if let Some(b) = st.batch.as_mut().filter(|b| b.id == batch) {
                b.halt();
            }
        }
        self.shared.cv.notify_all();
    }

    /// Where the batch stands; None once a newer batch replaced it.
    pub fn counts(&self, batch: u64) -> Option<BatchCounts> {
        let st = self.shared.lock();
        let b = st.batch.as_ref().filter(|b| b.id == batch)?;
        let stopped = b.stop.load(Ordering::SeqCst);
        Some(BatchCounts {
            total: b.total,
            done: b.done,
            saved: b.saved,
            not_found: b.not_found,
            left: b.todo.len() + usize::from(b.current.is_some()),
            stopped,
            paused: !b.todo.is_empty() && st.job_waits() && !stopped,
        })
    }

    /// Whether the batch is looking up this song or still has it queued (2.6, 1s: Now
    /// Playing says "Looking for lyrics…"); false once it was stopped.
    pub fn waiting(&self, batch: u64, path: &str) -> bool {
        let st = self.shared.lock();
        st.batch.as_ref().filter(|b| b.id == batch).is_some_and(|b| {
            !b.stop.load(Ordering::SeqCst)
                && (b.current.as_deref() == Some(path) || b.todo.iter().any(|(p, _)| p == path))
        })
    }

    /// Whether anything is being looked up or waits.
    pub fn busy(&self) -> bool {
        let st = self.shared.lock();
        st.job_waits() || st.batch.as_ref().is_some_and(|b| !b.todo.is_empty() || b.current.is_some())
    }

    /// The app quits: every job and the batch stop, and the thread ends.
    pub fn close(&self) {
        {
            let mut st = self.shared.lock();
            st.closed = true;
            for j in &st.jobs {
                j.stop.store(true, Ordering::SeqCst);
            }
            if let Some(b) = st.batch.as_mut() {
                b.halt();
            }
        }
        self.shared.cv.notify_all();
    }

    fn ensure_thread(&self) {
        let mut st = self.shared.lock();
        if st.thread || st.closed {
            return;
        }
        st.thread = true;
        let shared = self.shared.clone();
        std::thread::Builder::new()
            .name("realhires-lyrics".into())
            .spawn(move || run(shared))
            .expect("the lyrics thread");
    }
}

/// The next thing to do, or None when the queue is closed.
fn take(shared: &Shared) -> Option<Item> {
    let mut st = shared.lock();
    loop {
        if st.closed {
            return None;
        }
        if let Some(job) = st.jobs.pop_front() {
            // the user's songs first
            st.job_running = true;
            return Some(Item::Job(job));
        }
        if let Some(b) = st.batch.as_mut() {
            if !b.stop.load(Ordering::SeqCst) {
                if let Some((path, result)) = b.todo.pop_front() {
                    b.current = Some(path.clone());
                    return Some(Item::Batch {
                        id: b.id,
                        cfg: b.cfg.clone(),
                        path,
                        result,
                        stop: b.stop.clone(),
                        post: b.post.clone(),
                    });
                }
            }
        }
        st = shared.cv.wait(st).unwrap_or_else(|e| e.into_inner());
    }
}

fn run(shared: Arc<Shared>) {
    let mut client: Option<(String, LrclibClient)> = None;
    loop {
        match take(&shared) {
            None => {
                let jobs: Vec<Job> = shared.lock().jobs.drain(..).collect();
                for mut j in jobs {
                    (j.post)(JobEvent::Finished { stopped: true });
                }
                return;
            }
            Some(Item::Job(mut job)) => {
                run_job(&shared, &mut client, &mut job);
                shared.lock().job_running = false;
            }
            Some(Item::Batch { id, cfg, path, result, stop, post }) => {
                let out = fetch(&shared, &mut client, &path, &cfg, result.as_ref(), None, &stop);
                {
                    let mut st = shared.lock();
                    if let Some(b) = st.batch.as_mut().filter(|b| b.id == id) {
                        b.current = None;
                        if let Some(o) = &out {
                            b.done += 1;
                            if o.saved() {
                                b.saved += 1;
                            } else if o.status == Status::NotFound {
                                b.not_found += 1;
                            }
                        }
                    }
                }
                post(id, out.map(Box::new));
            }
        }
    }
}

fn run_job(shared: &Shared, client: &mut Option<(String, LrclibClient)>, job: &mut Job) {
    let mut stopped = false;
    for p in &job.paths {
        if job.stop.load(Ordering::SeqCst) || shared.lock().closed {
            stopped = true;
            break;
        }
        (job.post)(JobEvent::Start(p.clone()));
        match fetch(shared, client, p, &job.cfg, job.results.get(p), job.names.get(p), &job.stop) {
            Some(o) => (job.post)(JobEvent::Done(Box::new(o))),
            None => {
                stopped = true;
                break;
            }
        }
    }
    let stopped = stopped || job.stop.load(Ordering::SeqCst);
    (job.post)(JobEvent::Finished { stopped });
}

/// One song through the one client; None when `stop` broke it off.
fn fetch(
    shared: &Shared,
    client: &mut Option<(String, LrclibClient)>,
    path: &str,
    cfg: &Settings,
    result: Option<&FileResult>,
    names: Option<&LookupNames>,
    stop: &Arc<AtomicBool>,
) -> Option<LyricsOutcome> {
    if client.as_ref().is_none_or(|(server, _)| *server != cfg.lyrics_server) {
        *client = Some((cfg.lyrics_server.clone(), (shared.make_client)(&cfg.lyrics_server)));
    }
    let (_, c) = client.as_mut().expect("a client");
    c.set_stop(Some(stop.clone()));
    let r = std::panic::catch_unwind(AssertUnwindSafe(|| match names {
        Some(n) => fetch_with_names(path, c, cfg, result, n),
        None => fetch_for_file(path, c, cfg, result, false),
    }));
    c.set_stop(None);
    match r {
        Ok(Ok(o)) => Some(o),
        Ok(Err(_)) => None, // stopped
        Err(panic) => {
            // one song never ends the worker
            let msg = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "a panic".into());
            crate::applog::error("lyrics", &format!("{path}: {msg}"));
            *client = None;
            Some(LyricsOutcome::new(path, Status::Failed, UNEXPECTED.replace("{error}", &msg)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::TransportError;
    use crate::verdict::Verdict;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    /// A fake LRCLIB behind the client's transport: every song is "not found";
    /// counts the requests in flight (never more than one) and the clients made.
    #[test]
    fn jobs_go_first_one_request_at_a_time_and_counts_reach_zero() {
        let dir = std::env::temp_dir().join(format!("rhr-lyricsqueue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let busy = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let clients = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let hold = Arc::new(AtomicBool::new(true));
        let make: MakeClient = {
            let (busy, most, clients, asked, hold) = (busy.clone(), most.clone(), clients.clone(), asked.clone(), hold.clone());
            Box::new(move |server| {
                clients.fetch_add(1, Ordering::SeqCst);
                let (busy, most, asked, hold) = (busy.clone(), most.clone(), asked.clone(), hold.clone());
                LrclibClient::new(server).with_min_interval(0.0).with_transport(Box::new(move |url, _h, _t| {
                    let n = busy.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(n, Ordering::SeqCst);
                    let name = url.split("track_name=").nth(1).unwrap_or("").split('&').next().unwrap_or("").to_string();
                    asked.lock().unwrap().push(name.clone());
                    while name == "B0" && hold.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                    busy.fetch_sub(1, Ordering::SeqCst);
                    if name == "Broken" {
                        return Err(TransportError::Invalid("broken on purpose".into()));
                    }
                    Ok((404, vec![], br#"{"message": "not found"}"#.to_vec()))
                }))
            })
        };
        let q = LyricsQueue::with_client(make);
        let mut cfg = Settings::default();
        cfg.lyrics_server = "http://127.0.0.1:9".into();
        cfg.lyrics_search = false;
        let track = |name: &str| {
            let p = dir.join(format!("{name}.flac")).to_string_lossy().into_owned();
            let mut r = FileResult::new(&p, Verdict::NotHires);
            r.tags.push(("title".into(), name.into()));
            r.tags.push(("artist".into(), "Band".into()));
            r.duration = Some(10.0);
            std::fs::write(&p, b"x").unwrap();
            (p, r)
        };
        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        let post: BatchPost = {
            let events = events.clone();
            Arc::new(move |_, o| events.lock().unwrap().push(o.map(|o| format!("{:?}", o.status)).unwrap_or_default()))
        };
        let batch = q.new_batch(cfg.clone(), post);
        // B0 held at the server, a skipped song (an .lrc beside it), a failed one, plain ones
        let songs: Vec<(String, FileResult)> = ["B0", "Skipped", "Broken", "B3", "B4", "Gone"].iter().map(|n| track(n)).collect();
        std::fs::write(dir.join("Skipped.lrc"), "[00:01.00] la\n").unwrap();
        for (p, r) in &songs {
            assert!(q.add(batch, p, Some(r.clone())));
        }
        assert!(!q.add(batch, &songs[0].0, None), "a song is queued once");
        let t0 = Instant::now();
        while !asked.lock().unwrap().contains(&"B0".to_string()) {
            assert!(t0.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        // the user's songs while B0 is being looked up
        let (u1, r1) = track("U1");
        let (u2, r2) = track("U2");
        let job_events = Arc::new(Mutex::new(Vec::<String>::new()));
        let jp: JobPost = {
            let job_events = job_events.clone();
            Box::new(move |e| {
                job_events.lock().unwrap().push(match e {
                    JobEvent::Start(p) => format!("start {}", p.rsplit(['/', '\\']).next().unwrap()),
                    JobEvent::Done(o) => format!("done {:?}", o.status),
                    JobEvent::Finished { stopped } => format!("finished {stopped}"),
                })
            })
        };
        let results = HashMap::from([(u1.clone(), r1), (u2.clone(), r2)]);
        q.submit(vec![u1, u2], cfg.clone(), results, Arc::new(AtomicBool::new(false)), jp);
        assert_eq!(q.remove(batch, |p| p.ends_with("Gone.flac")), 1, "a song taken off the list");
        // 2.6 (1s): the song in flight and the queued ones are waiting, a removed one not
        assert!(q.waiting(batch, &songs[0].0) && q.waiting(batch, &songs[3].0));
        assert!(!q.waiting(batch, &songs[5].0) && !q.waiting(batch + 1, &songs[3].0));
        let c = q.counts(batch).unwrap();
        assert_eq!((c.total, c.done, c.left, c.paused), (5, 0, 5, true), "{c:?}");
        hold.store(false, Ordering::SeqCst);
        let t0 = Instant::now();
        while q.busy() {
            assert!(t0.elapsed() < Duration::from_secs(20), "{:?}", q.counts(batch));
            std::thread::sleep(Duration::from_millis(5));
        }
        let names = asked.lock().unwrap().clone();
        assert_eq!(names, ["B0", "U1", "U2", "Broken", "B3", "B4"], "after the song it was doing, the user's songs first");
        assert_eq!(most.load(Ordering::SeqCst), 1, "never two requests at once");
        assert_eq!(clients.load(Ordering::SeqCst), 1, "one client for both");
        let c = q.counts(batch).unwrap();
        assert_eq!((c.total, c.done, c.left, c.saved, c.not_found, c.paused), (5, 5, 0, 0, 3, false), "{c:?}");
        assert_eq!(*job_events.lock().unwrap(), ["start U1.flac", "done NotFound", "start U2.flac", "done NotFound", "finished false"]);
        // the worker clears the song in flight (so busy() turns false) before it posts the
        // song's outcome outside the lock, so the last event can come a moment later
        // (the macOS arm64 runner read the events in between)
        let t0 = Instant::now();
        while events.lock().unwrap().len() < 5 && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let ev = events.lock().unwrap().clone();
        assert_eq!(ev, ["NotFound", "Skipped", "Failed", "NotFound", "NotFound"]);

        // Stop: only the batch; a job afterwards still runs
        let batch2 = q.new_batch(cfg.clone(), Arc::new(|_, _| {}));
        assert_eq!(q.counts(batch), None, "the old batch is replaced");
        hold.store(true, Ordering::SeqCst);
        for (p, r) in &songs {
            q.add(batch2, p, Some(r.clone()));
        }
        let t0 = Instant::now();
        while asked.lock().unwrap().iter().filter(|n| *n == "B0").count() < 2 {
            assert!(t0.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        q.stop_batch(batch2);
        let c = q.counts(batch2).unwrap();
        assert!(c.stopped && c.left == 1, "only the song in flight is left: {c:?}");
        assert!(!q.waiting(batch2, &songs[0].0), "a stopped batch waits for nothing");
        assert!(!q.add(batch2, &dir.join("late.flac").to_string_lossy(), None), "a stopped batch takes no songs");
        hold.store(false, Ordering::SeqCst);
        let (u3, r3) = track("U3");
        let done = Arc::new(AtomicBool::new(false));
        let d2 = done.clone();
        q.submit(vec![u3.clone()], cfg, HashMap::from([(u3, r3)]), Arc::new(AtomicBool::new(false)), Box::new(move |e| {
            if matches!(e, JobEvent::Finished { stopped: false }) {
                d2.store(true, Ordering::SeqCst);
            }
        }));
        let t0 = Instant::now();
        while !done.load(Ordering::SeqCst) || q.busy() {
            assert!(t0.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(q.counts(batch2).unwrap().left, 0);
        assert_eq!(asked.lock().unwrap().last().map(String::as_str), Some("U3"));
        assert_eq!(asked.lock().unwrap().len(), 8, "nothing of the stopped batch after its song in flight");
        drop(q);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
