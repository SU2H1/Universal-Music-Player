//! Android 1.10: songs of another computer's library copied to the phone while it is in use there
//! (the user's ask of 2026-12-26: "When user is connected to their PC via APK, user should be
//! allowed to download songs locally on their phone").  The app's part is `phonedownload.rs`.
//!
//! * [`Downloads`] keeps the songs still to come and what happened so far; a thread of its own
//!   loads one song after another from the address it plays from (`connlib::media_url()`), so an
//!   address a phone reaches the computer at for playing (a network, `link.rs`) serves this too.
//! * A song goes to `Artist/Album/01 Title.ext` below the phone's music folder (the computer
//!   never tells its file names), as a temporary file that gets its name once it is complete.
//!   Nothing is overwritten.  A song the phone's own library has already is left out
//!   (`transfer::Known`: by its tags, album and length).
//! * The lyrics the computer shows for it are saved beside it, and the album's cover when it is
//!   neither inside the song nor in the folder.
//! * A connection that is lost is made again for [`PATIENCE`], and the song goes on where it
//!   stopped.  What ends it for good (no room, the pairing removed) keeps the songs left, for
//!   Try Again.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::musiclib::Track;
use crate::transfer::{self, Have, Known, Part};
use crate::{connlib, covers, lyrics, paths, remote};

/// How long a computer that does not answer is asked again before it ends.
pub const PATIENCE: Duration = Duration::from_secs(300);
/// The longest wait between two tries.
const LONGEST_WAIT: u64 = 15;
/// How often a song that ends early or changes on its way is begun again.
const TRIES: u32 = 3;
/// A song: larger ones are none.
const MAX_SONG: u64 = 8 << 30;
const MAX_COVER: u64 = 32 << 20;

pub const NO_FOLDER: &str = "The songs could not be saved in this phone's music folder. Allow the app to manage all files in Android's settings.";
pub const NO_LIBRARY: &str = "Songs need a music folder to go to. Add one in Settings → Library.";
pub const FULL: &str = "This phone has no room left for more songs.";
pub const NOT_A_SONG: &str = "This phone's library does not hold this kind of file.";
pub const GONE: &str = "The computer's library does not have this song any more.";
pub const DAMAGED: &str = "The song did not arrive whole.";
pub const SENTENCES: [&str; 6] = [NO_FOLDER, NO_LIBRARY, FULL, NOT_A_SONG, GONE, DAMAGED];

/// A song to load.
#[derive(Clone, Debug)]
pub struct Wanted {
    /// as the library in use lists it: `path` is its address there
    pub track: Track,
    /// where the computer's app is asked for its lyrics (`remote::Link::base()`), and its token
    pub base: String,
    pub token: String,
}

/// Where songs go, asked for each time loading begins.
#[derive(Clone, Debug, Default)]
pub struct Place {
    /// the phone's music folder ("" when it has none)
    pub folder: PathBuf,
    /// the extensions its library reads (".flac")
    pub extensions: BTreeSet<String>,
}

/// How it goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub running: bool,
    /// the songs asked for since it last began
    pub of: usize,
    /// those done with: saved, on the phone already or left out
    pub done: usize,
    pub saved: usize,
    pub here: usize,
    /// the title of the song that is arriving
    pub title: String,
    /// bytes of the songs that are not on the phone yet: arrived, and all
    pub bytes: u64,
    pub total: u64,
    /// (title, why) of each song left out
    pub failed: Vec<(String, String)>,
    /// why the computer is waited for ("" while songs arrive)
    pub waiting: String,
    /// why it ended before the last song ("" otherwise)
    pub error: String,
    /// with `FULL`: the bytes the songs need, and those the phone has for them
    pub room: Option<(u64, u64)>,
}

impl Progress {
    /// How much has arrived, from 0 to 1.
    pub fn part(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.bytes as f64 / self.total as f64).min(1.0) as f32 }
    }

    /// The songs that still have to come (after an `error`: with Try Again).
    pub fn left(&self) -> usize {
        self.of.saturating_sub(self.done)
    }
}

/// Where a song of the computer stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stand {
    /// it is loaded, or waits for its turn
    Coming,
    /// it is on the phone
    Here,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Wanted>,
    /// the addresses of the songs found on the phone or saved on it
    here: HashSet<String>,
    progress: Progress,
    /// this run's switch
    stop: Arc<AtomicBool>,
    /// songs were added that have not been looked at (which are here already, their room)
    unsorted: bool,
}

type Own = Box<dyn Fn() -> Vec<Track> + Send + Sync>;
type News = Box<dyn Fn() + Send + Sync>;

pub struct Downloads {
    state: Mutex<State>,
    /// the phone's own library
    own: Own,
    /// told when a song is saved and when it ends (the app shows it)
    news: News,
    patience: Duration,
    /// songs saved since the app last looked
    fresh: AtomicU64,
}

/// Why a song did not come.
enum Failure {
    /// this one only
    Song(String),
    /// all of them
    All(String),
    /// the connection: worth another try
    Connection(String),
    Stopped,
}

impl From<transfer::Refused> for Failure {
    fn from(r: transfer::Refused) -> Failure {
        match r.1 {
            transfer::FULL => Failure::All(FULL.into()),
            transfer::NO_FOLDER => Failure::All(NO_FOLDER.into()),
            _ => Failure::Song(NOT_A_SONG.into()),
        }
    }
}

impl Downloads {
    pub fn new(own: Own, news: News) -> Arc<Downloads> {
        Downloads::with_patience(own, news, PATIENCE)
    }

    pub fn with_patience(own: Own, news: News, patience: Duration) -> Arc<Downloads> {
        Arc::new(Downloads { state: Mutex::default(), own, news, patience, fresh: AtomicU64::new(0) })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn progress(&self) -> Progress {
        self.state().progress.clone()
    }

    pub fn running(&self) -> bool {
        self.state().progress.running
    }

    /// The songs saved since the last call: more than 0 asks for a library update.
    pub fn take_fresh(&self) -> u64 {
        self.fresh.swap(0, Ordering::SeqCst)
    }

    /// Where the song at this address stands (None: nobody asked for it).
    pub fn stand(&self, path: &str) -> Option<Stand> {
        let s = self.state();
        if s.progress.running && s.waiting.iter().any(|w| w.track.path == path) {
            Some(Stand::Coming)
        } else {
            s.here.contains(path).then_some(Stand::Here)
        }
    }

    /// The library was left: what is on the phone may change until it is used again.
    pub fn left(&self) {
        self.state().here.clear();
    }

    /// Adds `songs` to those that are loaded, and begins when nothing is.
    pub fn add(self: &Arc<Self>, songs: Vec<Wanted>, place: Place) {
        let mut s = self.state();
        if !s.progress.running {
            // (songs left after an error stay, for these end what the error was, or meet it again)
            let left = s.waiting.len();
            s.progress = Progress { of: left, ..Default::default() };
        }
        for w in songs {
            if s.waiting.iter().all(|o| o.track.path != w.track.path) {
                s.progress.of += 1;
                s.progress.total += size_of(&w.track); // (`sort_out()` knows it better)
                s.waiting.push_back(w);
            }
        }
        s.unsorted = true;
        self.begin(s, place);
    }

    /// Try Again after an error: the songs that are left.
    pub fn again(self: &Arc<Self>, place: Place) {
        self.add(vec![], place);
    }

    fn begin(self: &Arc<Self>, mut s: MutexGuard<'_, State>, place: Place) {
        if s.progress.running || s.waiting.is_empty() {
            return;
        }
        s.progress.running = true;
        s.stop = Arc::new(AtomicBool::new(false));
        let (me, stop) = (self.clone(), s.stop.clone());
        let begun = std::thread::Builder::new().name("download-songs".into()).spawn(move || {
            crate::background_thread();
            me.run(&place, &stop);
            (me.news)();
        });
        if let Err(e) = begun {
            s.progress.running = false;
            s.progress.error = e.to_string();
        }
    }

    /// Stops, and forgets the songs that have not come; those saved stay.
    pub fn stop(&self) {
        let mut s = self.state();
        s.stop.store(true, Ordering::SeqCst);
        s.waiting.clear();
        let p = &mut s.progress;
        p.running = false;
        p.of = p.done;
        (p.title, p.waiting) = Default::default();
    }

    /// The end of the last run was seen: nothing is said of it any more.
    pub fn forget(&self) {
        let mut s = self.state();
        if !s.progress.running {
            s.waiting.clear();
            s.progress = Progress::default();
        }
    }

    /// Changes what is told, unless this run was stopped (another may be running).
    fn tell(&self, stop: &AtomicBool, change: impl FnOnce(&mut Progress)) {
        let mut s = self.state();
        if !stop.load(Ordering::SeqCst) {
            change(&mut s.progress);
        }
    }

    fn run(&self, place: &Place, stop: &AtomicBool) {
        let end = |why: &str| self.tell(stop, |p| {
            p.running = false;
            p.waiting.clear();
            p.error = why.to_string();
            crate::applog::warning("Transfer", &format!("Loading songs of another computer ended: {why}"));
        });
        if place.folder.as_os_str().is_empty() {
            return end(NO_LIBRARY);
        }
        if !transfer::can_write(&place.folder) {
            return end(NO_FOLDER);
        }
        transfer::sweep(&place.folder);
        let own: Vec<Have> = (self.own)().iter().filter(|t| !crate::upnp::is_network_path(&t.path)).map(Have::named).collect();
        let known = Known::of(&own);
        let agent = transfer::agent(Duration::from_secs(30));
        loop {
            if let Err(why) = self.sort_out(place, &known, stop) {
                return end(&why);
            }
            let next = {
                let mut s = self.state();
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                if s.unsorted {
                    continue;
                }
                let next = s.waiting.front().cloned();
                match &next {
                    Some(w) => s.progress.title = w.track.display_title(),
                    None => {
                        // (under the lock, so a song added now begins another run)
                        s.progress.running = false;
                        s.progress.title.clear();
                        let p = &s.progress;
                        crate::applog::info("Transfer", &format!("Songs of another computer: {} saved, {} here already, {} left out.", p.saved, p.here, p.failed.len()));
                    }
                }
                next
            };
            let Some(w) = next else { return };
            let before = self.state().progress.bytes;
            let got = self.song(&agent, &w, place, stop, before);
            let failed = match got {
                Ok(()) => None,
                Err(Failure::Stopped) => return,
                Err(Failure::All(why) | Failure::Connection(why)) => {
                    self.tell(stop, |p| p.bytes = before);
                    return end(&why);
                }
                Err(Failure::Song(why)) => Some(why),
            };
            {
                let mut s = self.state();
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                s.waiting.pop_front();
                let p = &mut s.progress;
                p.done += 1;
                p.waiting.clear();
                p.bytes = before + size_of(&w.track);
                match failed {
                    None => {
                        p.saved += 1;
                        s.here.insert(w.track.path.clone());
                    }
                    Some(why) => {
                        crate::applog::warning("Transfer", &format!("{:?} of another computer was not saved: {why}", w.track.display_title()));
                        p.failed.push((w.track.display_title(), why));
                    }
                }
            }
            (self.news)();
        }
    }

    /// Takes the songs that are on the phone already out of those that were added, and looks
    /// whether the others have room.
    fn sort_out(&self, place: &Place, known: &Known, stop: &AtomicBool) -> Result<(), String> {
        let mine: Vec<Wanted> = {
            let mut s = self.state();
            if stop.load(Ordering::SeqCst) || !std::mem::take(&mut s.unsorted) {
                return Ok(());
            }
            s.waiting.iter().cloned().collect()
        };
        let here: HashSet<String> = mine.iter().filter(|w| is_here(&w.track, place, known)).map(|w| w.track.path.clone()).collect();
        let room = transfer::free_space(&place.folder).map(|f| f.saturating_sub(transfer::KEEP_FREE));
        let mut s = self.state();
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        s.waiting.retain(|w| !here.contains(&w.track.path));
        let needs: u64 = s.waiting.iter().map(|w| size_of(&w.track)).sum();
        let p = &mut s.progress;
        p.done += here.len();
        p.here += here.len();
        p.total = p.bytes + needs;
        s.here.extend(here);
        let p = &mut s.progress;
        match room {
            Some(room) if room < needs => {
                p.room = Some((needs, room));
                Err(FULL.into())
            }
            _ => Ok(()),
        }
    }

    /// Loads one song and what belongs to it.
    fn song(&self, agent: &ureq::Agent, w: &Wanted, place: &Place, stop: &AtomicBool, before: u64) -> Result<(), Failure> {
        let target = target(&w.track, place).ok_or_else(|| Failure::Song(NOT_A_SONG.into()))?;
        remote::local(&w.track.path).map_err(Failure::Song)?;
        let dir = target.parent().map(Path::to_path_buf).unwrap_or_else(|| place.folder.clone());
        std::fs::create_dir_all(&dir).map_err(|e| Failure::from(transfer::refusal(&e)))?;
        let mut coming = Coming::new(&dir)?;
        let (mut last, mut tries, mut again) = (Instant::now(), 0u32, 0u32);
        loop {
            let had = coming.got;
            let r = coming.load(agent, &w.track.path, stop, &mut |got| {
                self.tell(stop, |p| {
                    p.bytes = (before + got).min(p.total);
                    p.waiting.clear();
                })
            });
            let why = match r {
                Ok(()) => break,
                Err(Failure::Connection(why)) => why,
                Err(e) => return Err(e),
            };
            if why == DAMAGED {
                again += 1;
                if again >= TRIES {
                    return Err(Failure::Song(why));
                }
            }
            if coming.got > had {
                (last, tries) = (Instant::now(), 0);
            }
            if last.elapsed() >= self.patience {
                return Err(Failure::Connection(why));
            }
            crate::applog::warning("Transfer", &format!("A song of another computer waits: {why}"));
            self.tell(stop, |p| p.waiting = why);
            let wait = (1 << tries.min(4)).min(LONGEST_WAIT).min(self.patience.as_secs().max(1));
            tries += 1;
            if !transfer::pause(wait, stop) {
                return Err(Failure::Stopped);
            }
        }
        let path = coming.keep(&target)?.to_string_lossy().into_owned();
        self.fresh.fetch_add(1, Ordering::SeqCst);
        if !stop.load(Ordering::SeqCst) {
            beside(agent, w, &path);
        }
        Ok(())
    }
}

/// The lyrics and the cover that belong to the song saved at `path`.  The song is there whether
/// these come or not.
fn beside(agent: &ureq::Agent, w: &Wanted, path: &str) {
    let Some(code) = connlib::code_of_url(&w.track.path) else { return };
    let (lrc, txt) = lyrics::existing_lyrics(path);
    if lrc.is_none() && txt.is_none() {
        let file = match remote::lyrics(&w.base, &w.token, &code) {
            Ok(Some((lyrics::Status::Synced, text))) if !text.trim().is_empty() => Some((".lrc", text)),
            Ok(Some((lyrics::Status::Plain, text))) if !text.trim().is_empty() => Some((".txt", text)),
            Ok(Some((lyrics::Status::Instrumental, _))) => Some((".lrc", lyrics::INSTRUMENTAL_LRC.to_string())),
            Ok(_) => None,
            Err(why) => {
                crate::applog::warning("Transfer", &format!("The lyrics of a song did not come: {why}"));
                None
            }
        };
        if let Some((ext, text)) = file {
            if let Err(e) = crate::keepfile::create(Path::new(&lyrics::sidecar(path, ext)), text.as_bytes()) {
                crate::applog::warning("Transfer", &format!("The lyrics of a song could not be saved: {e}"));
            }
        }
    }
    // (songs without an album lie together: a cover there would be every song's)
    if w.track.album.trim().is_empty() || covers::cover_source(&[path.to_string()]).is_some() {
        return;
    }
    let Some((start, _)) = w.track.path.split_once("/media/") else { return };
    let Ok(r) = agent.get(&format!("{start}/cover/{code}.png")).call() else { return };
    let mut png = vec![];
    if r.into_reader().take(MAX_COVER).read_to_end(&mut png).is_ok() && covers::image_info(&png).is_some() {
        if let Err(e) = covers::save_folder_cover(&paths::parent(path), &png) {
            crate::applog::warning("Transfer", &format!("An album's cover could not be saved: {e}"));
        }
    }
}

fn size_of(t: &Track) -> u64 {
    t.size.max(0) as u64
}

/// Where a song goes, below the music folder: "Artist/Album/01 Title.flac".
pub fn place_of(t: &Track) -> String {
    let title = t.display_title();
    let title = if title.trim().is_empty() { "Song" } else { title.trim() };
    let number = match (t.disc, t.track) {
        (_, n) if n <= 0 => String::new(),
        (d, n) if d > 1 => format!("{d}-{n:02} "),
        (_, n) => format!("{n:02} "),
    };
    let ext = paths::extension(t.path.rsplit('/').next().unwrap_or(""));
    transfer::filed(t, &format!("{number}{}{ext}", title.replace(['/', '\\'], "_")))
}

fn target(t: &Track, place: &Place) -> Option<PathBuf> {
    transfer::clean_place(&place_of(t), &place.extensions).map(|p| place.folder.join(p))
}

/// Whether the phone has the song: in its library, or saved a moment ago.
fn is_here(t: &Track, place: &Place, known: &Known) -> bool {
    known.find("", t).is_some_and(|h| Path::new(&h.path).is_file())
        || target(t, place).is_some_and(|p| p.metadata().is_ok_and(|m| m.is_file() && t.size > 0 && m.len() == size_of(t)))
}

/// A song that is arriving, in as many pieces as the connection needs.
struct Coming {
    part: Part,
    file: std::fs::File,
    hash: ring::digest::Context,
    got: u64,
    /// its length, known with the first answer
    len: Option<u64>,
}

impl Coming {
    fn new(dir: &Path) -> Result<Coming, Failure> {
        let part = Part::new(dir)?;
        let file = part.open()?;
        Ok(Coming { part, file, hash: ring::digest::Context::new(&ring::digest::SHA256), got: 0, len: None })
    }

    /// From the beginning again: it is another file there now.
    fn restart(&mut self) -> Result<(), Failure> {
        use std::io::Seek;
        self.file.set_len(0).and_then(|_| self.file.rewind()).map_err(|e| Failure::from(transfer::refusal(&e)))?;
        self.hash = ring::digest::Context::new(&ring::digest::SHA256);
        (self.got, self.len) = (0, None);
        Ok(())
    }

    /// Loads what is still missing.
    fn load(&mut self, agent: &ureq::Agent, address: &str, stop: &AtomicBool, each: &mut dyn FnMut(u64)) -> Result<(), Failure> {
        // ("no-store": `ahead.rs` passes it on, for it would keep a second copy)
        let mut req = agent.get(address).set("Cache-Control", "no-store");
        if self.got > 0 {
            req = req.set("Range", &format!("bytes={}-", self.got));
        }
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(416, _)) => {
                self.restart()?;
                return Err(Failure::Connection(DAMAGED.into()));
            }
            Err(e) => return Err(refused(e)),
        };
        let (first, len) = match resp.status() {
            206 => resp.header("Content-Range").and_then(range_of),
            _ => resp.header("Content-Length").and_then(|l| l.trim().parse().ok()).map(|len| (0, len)),
        }
        .ok_or_else(|| Failure::Song(DAMAGED.into()))?;
        if len == 0 || len > MAX_SONG {
            return Err(Failure::Song(DAMAGED.into()));
        }
        if first != self.got || self.len.is_some_and(|l| l != len) {
            self.restart()?;
            if first != 0 {
                return Err(Failure::Connection(DAMAGED.into()));
            }
        }
        self.len = Some(len);
        let mut body = resp.into_reader();
        let mut buf = vec![0u8; 128 * 1024];
        while self.got < len {
            if stop.load(Ordering::SeqCst) {
                return Err(Failure::Stopped);
            }
            let want = buf.len().min((len - self.got).min(1 << 20) as usize);
            let n = match body.read(&mut buf[..want]) {
                Ok(0) => return Err(Failure::Connection(crate::link::NO_ANSWER.into())),
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Failure::Connection(crate::link::NO_ANSWER.into())),
            };
            self.hash.update(&buf[..n]);
            self.file.write_all(&buf[..n]).map_err(|e| Failure::from(transfer::refusal(&e)))?;
            self.got += n as u64;
            each(self.got);
        }
        Ok(())
    }

    fn keep(self, target: &Path) -> Result<PathBuf, Failure> {
        crate::keepfile::sync(&self.file).map_err(|e| Failure::from(transfer::refusal(&e)))?;
        drop(self.file); // (Windows renames no open file)
        Ok(self.part.keep(target, self.got, &transfer::digest_of(self.hash))?)
    }
}

/// "bytes 10-99/100": (10, 100).
fn range_of(header: &str) -> Option<(u64, u64)> {
    let (range, len) = header.trim().strip_prefix("bytes ")?.split_once('/')?;
    Some((range.split_once('-')?.0.trim().parse().ok()?, len.trim().parse().ok()?))
}

fn refused(e: ureq::Error) -> Failure {
    let code = match &e {
        ureq::Error::Status(code, _) => *code,
        ureq::Error::Transport(_) => 0,
    };
    let why = remote::answer(Err(e)).err().unwrap_or_default();
    match code {
        404 | 410 => Failure::Song(GONE.into()),
        401 | 403 => Failure::All(why),
        0 | 500..=599 => Failure::Connection(why),
        _ => Failure::Song(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// The computer: songs, lyrics and a cover by their code.
    #[derive(Default)]
    struct Pc {
        port: u16,
        songs: Mutex<HashMap<String, Vec<u8>>>,
        lyrics: Mutex<HashMap<String, String>>,
        cover: Vec<u8>,
        /// what the next answers with a song do: the bytes sent before the connection breaks
        cuts: Mutex<VecDeque<usize>>,
        /// it answers nobody
        away: AtomicBool,
        /// how long it takes over each 64 KB of a song, in milliseconds
        slow: AtomicU64,
        /// (address, range) of each request
        asked: Mutex<Vec<(String, String)>>,
    }

    impl Pc {
        fn new(songs: &[(&str, usize)]) -> Arc<Pc> {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let song = |i: usize, n: usize| (0..n).map(|b| (b * 7 + i + b / 251) as u8).collect::<Vec<u8>>();
            let pc = Arc::new(Pc {
                port: listener.local_addr().unwrap().port(),
                songs: Mutex::new(songs.iter().enumerate().map(|(i, (c, n))| (c.to_string(), song(i, *n))).collect()),
                cover: crate::imaging::to_png(&crate::imaging::Rgb { width: 4, height: 4, data: vec![200; 48] }),
                ..Default::default()
            });
            let me = pc.clone();
            std::thread::spawn(move || {
                for c in listener.incoming().flatten() {
                    let me = me.clone();
                    std::thread::spawn(move || me.answer(c));
                }
            });
            pc
        }

        fn answer(&self, mut c: std::net::TcpStream) {
            if self.away.load(Ordering::SeqCst) {
                return;
            }
            let mut lines = BufReader::new(c.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty());
            let Some(path) = lines.next().and_then(|l| l.split(' ').nth(1).map(str::to_string)) else { return };
            let heads: Vec<String> = lines.collect();
            let head = |name: &str| heads.iter().find_map(|h| h.strip_prefix(name)).unwrap_or("").trim().to_string();
            let range = head("Range:");
            self.asked.lock().unwrap().push((path.clone(), range.clone()));
            let code = path.rsplit('/').next().unwrap().split('.').next().unwrap().to_string();
            let mut give = |status: &str, more: String, body: &[u8], whole: usize| {
                let _ = write!(c, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {whole}\r\n{more}\r\n");
                for part in body.chunks(64 * 1024) {
                    if c.write_all(part).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(self.slow.load(Ordering::SeqCst)));
                }
            };
            if path.starts_with("/media/") {
                assert_eq!(head("Cache-Control:"), "no-store");
                let songs = self.songs.lock().unwrap();
                let Some(song) = songs.get(&code) else { return give("404 Not Found", String::new(), b"", 0) };
                let from: usize = range.strip_prefix("bytes=").and_then(|r| r.strip_suffix('-')).map_or(0, |r| r.parse().unwrap());
                if from >= song.len() {
                    return give("416 Range Not Satisfiable", String::new(), b"", 0);
                }
                let rest = song[from..].to_vec();
                let whole = song.len();
                drop(songs);
                let sent = self.cuts.lock().unwrap().pop_front().map_or(rest.len(), |n| n.min(rest.len()));
                if range.is_empty() {
                    give("200 OK", String::new(), &rest[..sent], whole);
                } else {
                    give("206 Partial Content", format!("Content-Range: bytes {from}-{}/{whole}\r\n", whole - 1), &rest[..sent], rest.len());
                }
            } else if path.starts_with("/lyrics/") {
                assert_eq!(head("Authorization:"), "Bearer token");
                let text = self.lyrics.lock().unwrap().get(&code).cloned().unwrap_or("{}".into());
                give("200 OK", String::new(), text.as_bytes(), text.len());
            } else {
                give("200 OK", String::new(), &self.cover, self.cover.len());
            }
        }

        fn wanted(&self, code: &str, title: &str, track: i64) -> Wanted {
            let size = self.songs.lock().unwrap().get(code).map_or(1000, Vec::len) as i64;
            Wanted {
                track: Track {
                    path: format!("http://127.0.0.1:{}/media/{code}.flac", self.port),
                    title: title.into(),
                    artist: "AC/DC".into(),
                    album: "Back".into(),
                    duration: 200.0,
                    track,
                    size,
                    ..Default::default()
                },
                base: format!("http://127.0.0.1:{}", self.port),
                token: "token".into(),
            }
        }

        fn asked(&self, part: &str) -> Vec<(String, String)> {
            self.asked.lock().unwrap().iter().filter(|(p, _)| p.contains(part)).cloned().collect()
        }
    }

    /// A folder that goes with the test.
    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Temp {
            static N: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!("ump-download-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn place(folder: &Path) -> Place {
        Place { folder: folder.to_path_buf(), extensions: [".flac".to_string()].into() }
    }

    fn downloads(own: Vec<Track>, patience: u64) -> Arc<Downloads> {
        Downloads::with_patience(Box::new(move || own.clone()), Box::new(|| {}), Duration::from_secs(patience))
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let t = Instant::now();
        while !done() {
            assert!(t.elapsed() < Duration::from_secs(30), "waited too long for: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn ended(d: &Downloads) -> Progress {
        until("the end", || !d.running());
        d.progress()
    }

    fn files(folder: &Path) -> Vec<String> {
        let mut v: Vec<String> = walk(folder).iter().map(|p| p.strip_prefix(folder).unwrap().to_string_lossy().replace('\\', "/")).collect();
        v.sort();
        v
    }

    fn walk(folder: &Path) -> Vec<PathBuf> {
        let list = std::fs::read_dir(folder).unwrap().flatten().map(|e| e.path());
        list.flat_map(|p| if p.is_dir() { walk(&p) } else { vec![p] }).collect()
    }

    /// Songs arrive under their names, with their lyrics and the album's cover; one that is in
    /// the phone's library, and one that was saved a moment ago, is not loaded again.
    #[test]
    fn songs_are_saved_with_what_belongs_to_them() {
        let pc = Pc::new(&[("a1", 300_000), ("b2", 50_000), ("c3", 70_000), ("d4", 9_000)]);
        pc.lyrics.lock().unwrap().insert("a1".into(), r#"{"kind":"synced","text":"[00:01.00]Hello"}"#.into());
        pc.lyrics.lock().unwrap().insert("b2".into(), r#"{"kind":"instrumental","text":""}"#.into());
        let dir = Temp::new();
        let mine = dir.path().join("mine.mp3");
        std::fs::write(&mine, "x").unwrap();
        let own = Track { path: mine.to_string_lossy().into(), title: "third".into(), artist: "ac/dc".into(), album: "BACK".into(), duration: 201.0, ..Default::default() };
        let music = dir.path().join("Music");
        let d = downloads(vec![own], 5);
        let mut second = pc.wanted("b2", "What: A \"Song\"?", 2);
        second.track.disc = 2;
        let mut other = pc.wanted("d4", "", 0);
        other.track.path = other.track.path.replace(".flac", ".exe"); // (nothing its library reads)
        let gone = pc.wanted("e5", "Gone", 5);
        let all = vec![pc.wanted("a1", "One", 1), second.clone(), pc.wanted("c3", "Third", 3), other, gone, pc.wanted("a1", "One", 1)];
        d.add(all, place(&music));
        let p = ended(&d);
        assert_eq!((p.of, p.done, p.saved, p.here, p.error.as_str()), (5, 5, 2, 1, ""), "{p:?}");
        assert_eq!(p.failed.iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), [NOT_A_SONG, GONE]);
        assert_eq!((p.part(), p.left(), d.take_fresh(), d.take_fresh()), (1.0, 0, 2, 0));
        let at = music.join("AC_DC/Back");
        assert_eq!(files(&at), ["01 One.flac", "01 One.lrc", "2-02 What_ A _Song__.flac", "2-02 What_ A _Song__.lrc", "cover.png"]);
        assert_eq!(std::fs::read(at.join("01 One.flac")).unwrap(), pc.songs.lock().unwrap()["a1"]);
        assert_eq!(std::fs::read_to_string(at.join("01 One.lrc")).unwrap(), "[00:01.00]Hello");
        assert_eq!(std::fs::read_to_string(at.join("2-02 What_ A _Song__.lrc")).unwrap(), lyrics::INSTRUMENTAL_LRC);
        assert_eq!((pc.asked("/media/c3").len(), pc.asked("/cover/").len()), (0, 1));
        let stand = |code: &str| d.stand(&pc.wanted(code, "", 0).track.path);
        assert_eq!((stand("a1"), stand("c3"), stand("d4"), stand("e5")), (Some(Stand::Here), Some(Stand::Here), None, None));
        d.left();
        assert_eq!(stand("a1"), None);

        d.add(vec![second, pc.wanted("a1", "One", 1)], place(&music));
        let p = ended(&d);
        assert_eq!((p.of, p.saved, p.here, p.failed.len()), (2, 0, 2, 0), "{p:?}");
        assert_eq!((pc.asked("/media/a1").len(), pc.asked("/media/b2").len()), (1, 1));
        d.forget();
        assert_eq!(d.progress(), Progress::default());
    }

    /// A connection that breaks is made again and the song goes on where it stopped; one that
    /// changed there meanwhile begins again.
    #[test]
    fn a_song_goes_on_where_it_stopped() {
        let pc = Pc::new(&[("a1", 400_000)]);
        pc.cuts.lock().unwrap().extend([150_000, 100_000]);
        let dir = Temp::new();
        let d = downloads(vec![], 20);
        d.add(vec![pc.wanted("a1", "One", 1)], place(dir.path()));
        until("a wait", || !d.progress().waiting.is_empty());
        assert_eq!((d.progress().waiting.as_str(), d.progress().left()), (crate::link::NO_ANSWER, 1));
        let p = ended(&d);
        assert_eq!((p.saved, p.waiting.as_str(), p.error.as_str()), (1, "", ""), "{p:?}");
        assert_eq!(pc.asked("/media/a1").iter().map(|a| a.1.as_str()).collect::<Vec<_>>(), ["", "bytes=150000-", "bytes=250000-"]);
        assert_eq!(std::fs::read(dir.path().join("AC_DC/Back/01 One.flac")).unwrap(), pc.songs.lock().unwrap()["a1"]);

        std::fs::remove_dir_all(dir.path().join("AC_DC")).unwrap();
        pc.cuts.lock().unwrap().push_back(150_000);
        d.add(vec![pc.wanted("a1", "One", 1)], place(dir.path()));
        until("a wait", || !d.progress().waiting.is_empty());
        let other = vec![9u8; 200_000];
        pc.songs.lock().unwrap().insert("a1".into(), other.clone());
        assert_eq!(ended(&d).saved, 1);
        assert_eq!(std::fs::read(dir.path().join("AC_DC/Back/01 One.flac")).unwrap(), other);
    }

    /// A computer that stays away ends it, and Try Again goes on with the songs that are left.
    #[test]
    fn what_ends_it_keeps_the_songs_left() {
        let pc = Pc::new(&[("a1", 1000), ("b2", 2000)]);
        let dir = Temp::new();
        let d = downloads(vec![], 1);
        d.add(vec![pc.wanted("a1", "One", 1)], Place::default());
        assert_eq!((ended(&d).error.as_str(), d.progress().left()), (NO_LIBRARY, 1));
        pc.away.store(true, Ordering::SeqCst);
        d.add(vec![pc.wanted("b2", "Two", 2)], place(dir.path()));
        let p = ended(&d);
        assert!(remote::unreachable(&p.error) || p.error == crate::link::NO_ANSWER, "{p:?}");
        assert_eq!((p.left(), files(dir.path()).len()), (2, 0), "nothing half-loaded stays");
        pc.away.store(false, Ordering::SeqCst);
        d.again(place(dir.path()));
        let p = ended(&d);
        assert_eq!((p.of, p.saved, p.error.as_str()), (2, 2, ""), "{p:?}");
        // more than the phone holds
        let mut huge = pc.wanted("a1", "Huge", 9);
        huge.track.size = i64::MAX / 2;
        d.add(vec![huge], place(dir.path()));
        let p = ended(&d);
        assert_eq!(p.error, if cfg!(unix) { FULL } else { "" }, "{p:?}");
        assert_eq!(p.room.is_some_and(|(needs, room)| needs > room), cfg!(unix));
    }

    /// Stop ends it at once and leaves nothing half-loaded; songs chosen afterwards begin anew.
    #[test]
    fn stop_keeps_only_whole_songs() {
        let pc = Pc::new(&[("a1", 1000), ("b2", 5_000_000), ("c3", 3000)]);
        let dir = Temp::new();
        let d = downloads(vec![], 5);
        pc.slow.store(20, Ordering::SeqCst);
        d.add(vec![pc.wanted("a1", "One", 1), pc.wanted("b2", "Two", 2)], place(dir.path()));
        until("the second song", || d.progress().title == "Two" && d.progress().bytes > 200_000);
        let p = d.progress();
        assert_eq!((p.of, p.done, p.total), (2, 1, 5_001_000), "{p:?}");
        assert_eq!(d.stand(&pc.wanted("b2", "", 0).track.path), Some(Stand::Coming));
        d.stop();
        let p = d.progress();
        assert_eq!((p.running, p.of, p.done, p.left(), p.title.as_str()), (false, 1, 1, 0, ""), "{p:?}");
        d.add(vec![pc.wanted("c3", "Three", 3)], place(dir.path()));
        assert_eq!((ended(&d).of, d.progress().saved), (1, 1));
        until("the temporary file to go", || files(dir.path()).iter().all(|f| !f.ends_with(".part")));
        assert_eq!(files(&dir.path().join("AC_DC/Back")), ["01 One.flac", "03 Three.flac", "cover.png"]);
    }
}
