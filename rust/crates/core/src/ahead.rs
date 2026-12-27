//! The songs of a paired computer are loaded ahead of the music (Android 1.9.2; the user's words
//! of 2026-12-26 about their PC's songs on mobile data: "The songs a little choppy though").
//!
//! The player keeps two seconds of a song ready, which is plenty for a file on the device and
//! nothing on a mobile network, where a second without any data is common.  And a song was
//! fetched up to three times at once: by the player, for its tags and for its waveform.
//!
//! Now the door of `link` keeps what it fetched on a [`Shelf`]: a temporary file per song, filled
//! from the byte that is asked for onwards, up to [`WINDOW`] before whoever reads it (a whole song
//! in CD quality, a minute and a half of a high-resolution one).  Everything the app reads of a song comes from
//! that file, so each byte crosses the network once.  When the connection is lost, the song is
//! asked for again from the byte where it broke off, while the music goes on with what is there.
//! Once the song that plays needs nothing, the beginning of the next one is loaded
//! ([`Shelf::load_next`]), so that a song change does not wait for the network either.

use std::fs::File;
use std::future::Future;
use std::ops::Range;
use std::pin::{pin, Pin};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::time::timeout;

/// How far a song is loaded before the place where it is read.
pub(crate) const WINDOW: u64 = 32 << 20;
/// A file longer than this is passed on without being kept.
const LONGEST: u64 = 1 << 30;
/// What is kept of the songs nobody reads now: how many of them, how much and for how long.
const KEEP_SONGS: usize = 4;
const KEEP_BYTES: u64 = 256 << 20;
const KEEP_FOR: Duration = Duration::from_secs(15 * 60);
/// Whoever reads this little after the place that is being loaded waits for it.
const NEAR: u64 = 2 << 20;
/// A song nobody reads any more is loaded for this much longer.
const ALONE: Duration = Duration::from_secs(1);
/// A connection that brings nothing for so long is given up, and the song asked for again.
const STALLED: Duration = Duration::from_secs(10);
/// How long a song is asked for again and again after its connection was lost.
const AGAIN: Duration = Duration::from_secs(20);
/// A song that was read so short a time ago is still the one that plays.
const JUST_NOW: Duration = Duration::from_secs(10);
/// How long whoever reads waits for the next byte before the song is cut off.
const PATIENCE: Duration = Duration::from_secs(60);
/// The next song is loaded once the network was left alone for so long.
const QUIET: Duration = Duration::from_secs(3);
/// A wait for the network this long is written to the log.
const NOTICED: Duration = Duration::from_millis(500);
const PIECE: usize = 64 * 1024;

/// The computer's answer: its head (with the empty line), and what follows.
pub(crate) struct Answer {
    pub head: Vec<u8>,
    pub body: Box<dyn AsyncRead + Send + Unpin>,
}

/// Why there is none: the code and the sentence for whoever asked.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub code: u16,
    pub why: String,
}

type Opening = Pin<Box<dyn Future<Output = Result<Answer, Refusal>> + Send>>;
/// Asks the computer for a song (`/media/…`) from a byte onwards; true: for its smaller version
/// (Android 1.11, `smaller.rs`).
pub(crate) type Source = Box<dyn Fn(String, u64, bool) -> Opening + Send + Sync>;

/// What a head says of the song that follows.
struct Said {
    /// its first byte that follows
    first: u64,
    len: u64,
    mime: String,
    /// it is the smaller version
    small: bool,
}

fn song_in(head: &[u8]) -> Option<Said> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let status = lines.next()?.split(' ').nth(1)?.to_string();
    let (mut length, mut range, mut mime, mut small) = (None, None, String::from("application/octet-stream"), false);
    for (name, value) in lines.filter_map(|l| l.split_once(':')) {
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse::<u64>().ok(),
            "content-range" => range = value.strip_prefix("bytes ").and_then(|r| r.split_once('/')).and_then(|(r, len)| Some((r.split_once('-')?.0.parse::<u64>().ok()?, len.parse::<u64>().ok()?))),
            "content-type" => mime = value.to_string(),
            n if n.eq_ignore_ascii_case(crate::smaller::SENT) => small = true,
            _ => {}
        }
    }
    let (first, len) = match status.as_str() {
        "200" => (0, length?),
        "206" => range?,
        _ => return None,
    };
    (first < len).then_some(Said { first, len, mime, small })
}

/// What a request for a song asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Asked {
    path: String,
    first: u64,
    /// (None: up to the end)
    last: Option<u64>,
    /// it asked for a part, and is answered so
    part: bool,
}

impl Asked {
    /// None: for something else than a song, or in another way than the app and FFmpeg do.
    pub(crate) fn read(head: &[u8]) -> Option<Asked> {
        let text = String::from_utf8_lossy(head);
        let path = text.strip_prefix("GET ")?.split(' ').next()?.to_string();
        if !path.starts_with("/media/") {
            return None;
        }
        let header = |name: &str| text.split("\r\n").skip(1).filter_map(|l| l.split_once(':')).find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim());
        // (Android 1.10) a song that is saved on the phone (`download.rs`): not kept here as well
        if header("cache-control") == Some("no-store") {
            return None;
        }
        let Some(range) = header("range") else { return Some(Asked { path, first: 0, last: None, part: false }) };
        let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
        let last = Some(last.trim()).filter(|l| !l.is_empty()).map(|l| l.parse::<u64>()).transpose().ok()?;
        Some(Asked { path, first: first.trim().parse().ok()?, last, part: true })
    }
}

// ------------------------------------------------------------------------------ the file ---

/// A temporary file without a name (on Windows: that goes when it is closed), so that nothing of
/// a song stays when the app ends in whatever way.
pub(crate) fn scratch() -> std::io::Result<File> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("ump-ahead-{}-{}", std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed)));
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(true);
    #[cfg(windows)]
    {
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, DELETE_ON_CLOSE);
    }
    let file = options.open(&path)?;
    #[cfg(unix)]
    std::fs::remove_file(&path)?;
    Ok(file)
}

pub(crate) fn read_at(file: &File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_at(file, buf, at);
    #[cfg(windows)]
    return std::os::windows::fs::FileExt::seek_read(file, buf, at);
}

fn write_at(file: &File, mut data: &[u8], mut at: u64) -> std::io::Result<()> {
    while !data.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(file, data, at)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(file, data, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        (data, at) = (&data[n..], at + n as u64);
    }
    Ok(())
}

// ------------------------------------------------------------------------------ one song ---

/// Why a song is not read from its file any more.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Over {
    /// the computer does not give it any more, or it is another file now
    Gone,
    /// it cannot be kept (the storage is full)
    NoRoom,
    /// the door was closed
    Closed,
}

struct Now {
    /// what was loaded: apart from each other, from the front to the back
    parts: Vec<Range<u64>>,
    /// where it is being loaded, each with its number
    fetches: Vec<(u64, u64)>,
    /// who reads it, and where
    readers: Vec<(u64, u64)>,
    /// it is the next song: its beginning is loaded although nobody reads it yet
    next: bool,
    over: Option<Over>,
    used: Instant,
}

impl Now {
    /// The end of what was loaded from `at` on (`at` itself: nothing).
    fn loaded_to(&self, at: u64) -> u64 {
        self.parts.iter().find(|p| p.contains(&at)).map_or(at, |p| p.end)
    }

    /// The start of the part that ends at `at`.
    fn loaded_from(&self, at: u64) -> u64 {
        self.parts.iter().find(|p| p.end == at).map_or(at, |p| p.start)
    }

    fn loaded(&mut self, new: Range<u64>) {
        let (mut start, mut end) = (new.start, new.end);
        self.parts.retain(|p| {
            let apart = p.end < start || p.start > end;
            if !apart {
                (start, end) = (start.min(p.start), end.max(p.end));
            }
            apart
        });
        let place = self.parts.partition_point(|p| p.start < start);
        self.parts.insert(place, start..end);
    }

    fn bytes(&self) -> u64 {
        self.parts.iter().map(|p| p.end - p.start).sum()
    }
}

struct Song {
    path: String,
    len: u64,
    mime: String,
    /// the smaller version came
    small: bool,
    file: File,
    shelf: Weak<Shelf>,
    now: Mutex<Now>,
    /// something was loaded, or it is over
    changed: Notify,
}

fn number() -> u64 {
    static NUMBER: AtomicU64 = AtomicU64::new(1);
    NUMBER.fetch_add(1, Ordering::Relaxed)
}

impl Song {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn end(&self, why: Over) {
        self.now().over.get_or_insert(why);
        self.changed.notify_waiters();
    }

    /// Sees to it that the song is loaded from `at` on, unless enough of it is there.
    fn want(self: &Arc<Self>, at: u64, window: u64) {
        let mut now = self.now();
        let to = now.loaded_to(at);
        let enough = to >= self.len || (to > at && to - at >= window / 2);
        // (one that is a little before it gets there by itself)
        if enough || now.over.is_some() || now.fetches.iter().any(|(_, f)| *f <= to && to - f <= NEAR) {
            return;
        }
        let id = number();
        now.fetches.push((id, to));
        drop(now);
        tokio::spawn(self.clone().fetch(id, to, None));
    }

    /// Loads the song from `at` on: until there is enough of it, or what follows is there.
    async fn fetch(self: Arc<Self>, id: u64, mut at: u64, mut body: Option<Box<dyn AsyncRead + Send + Unpin>>) {
        let mut piece = vec![0u8; PIECE];
        let mut lost: Option<Instant> = None;
        let mut alone: Option<Instant> = None;
        while self.goes_on(id, at, &mut alone) {
            let Some(from) = body.as_mut() else {
                let Some(shelf) = self.shelf.upgrade() else { break };
                let opening = (shelf.source)(self.path.clone(), at, self.small);
                drop(shelf);
                match opening.await {
                    Ok(a) => match song_in(&a.head) {
                        Some(s) if s.first == at && s.len == self.len && s.small == self.small => body = Some(a.body),
                        _ => {
                            self.end(Over::Gone);
                            break;
                        }
                    },
                    Err(r) if r.code == 401 => {
                        self.end(Over::Gone);
                        break;
                    }
                    Err(_) if lost.get_or_insert_with(Instant::now).elapsed() > AGAIN => break,
                    Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
                }
                continue;
            };
            let until = self.now().parts.iter().map(|p| p.start).find(|s| *s > at).unwrap_or(self.len);
            let most = piece.len().min((until - at) as usize);
            match timeout(STALLED, from.read(&mut piece[..most])).await {
                Ok(Ok(n)) if n > 0 => {
                    if let Err(e) = write_at(&self.file, &piece[..n], at) {
                        crate::applog::warning("Link", &format!("A song of the paired computer could not be kept while it plays: {e}"));
                        self.end(Over::NoRoom);
                        break;
                    }
                    at += n as u64;
                    lost = None;
                    let mut now = self.now();
                    now.loaded(at - n as u64..at);
                    if let Some(f) = now.fetches.iter_mut().find(|(f, _)| *f == id) {
                        f.1 = at;
                    }
                    drop(now);
                    self.changed.notify_waiters();
                }
                _ => {
                    lost.get_or_insert_with(Instant::now);
                    body = None;
                }
            }
        }
        self.now().fetches.retain(|(f, _)| *f != id);
        self.changed.notify_waiters();
    }

    /// Whether the song is loaded further than `at`.
    fn goes_on(self: &Arc<Self>, id: u64, at: u64, alone: &mut Option<Instant>) -> bool {
        let Some(shelf) = self.shelf.upgrade() else { return false };
        let others = shelf.busy_with_another(self);
        let now = self.now();
        // (loaded meanwhile, by another one)
        if at >= self.len || now.over.is_some() || now.loaded_to(at) > at || now.fetches.iter().any(|(f, a)| *f < id && *a == at) {
            return false;
        }
        let from = now.loaded_from(at);
        let reads = now.readers.iter().map(|(_, r)| *r).filter(|r| (from..=at + NEAR).contains(r)).max();
        match reads {
            Some(r) => {
                *alone = None;
                at.saturating_sub(r) < shelf.window
            }
            // the next song waits for the one that plays
            None if now.next && from == 0 => !others && at < shelf.window,
            None => alone.get_or_insert_with(Instant::now).elapsed() < ALONE,
        }
    }

    /// What is there from `at` on (0: nothing yet).
    fn read(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let to = self.now().loaded_to(at);
        match (to - at).min(buf.len() as u64) as usize {
            0 => Ok(0),
            n => match read_at(&self.file, &mut buf[..n], at)? {
                0 => Err(std::io::ErrorKind::UnexpectedEof.into()),
                n => Ok(n),
            },
        }
    }
}

/// Someone who reads a song.
struct Reader {
    song: Arc<Song>,
    id: u64,
}

impl Reader {
    fn new(song: &Arc<Song>, at: u64) -> Reader {
        let id = number();
        song.now().readers.push((id, at));
        Reader { song: song.clone(), id }
    }

    fn moved(&self, at: u64) {
        if let Some(r) = self.song.now().readers.iter_mut().find(|(r, _)| *r == self.id) {
            r.1 = at;
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut now = self.song.now();
        now.readers.retain(|(r, _)| *r != self.id);
        now.used = Instant::now();
    }
}

// ----------------------------------------------------------------------------- the shelf ---

/// A song's place on the shelf; the lock is held while the computer is asked for it the first
/// time, so that whoever wants it at the same moment waits for that answer.
struct Place {
    path: String,
    song: tokio::sync::Mutex<Option<Arc<Song>>>,
}

/// The songs of one computer.
pub(crate) struct Shelf {
    source: Source,
    window: u64,
    /// the one used last is the last
    places: Mutex<Vec<Arc<Place>>>,
    songs: Mutex<Vec<Arc<Song>>>,
    next: Mutex<Option<(String, tokio::task::AbortHandle)>>,
    /// there was no room for a song: they are only passed on
    no_room: AtomicBool,
    /// Android 1.11: songs are asked for in their smaller version (the phone is on mobile data)
    small: AtomicBool,
}

/// How a song is given to whoever asks for it.
enum Got {
    Kept(Arc<Song>),
    /// as the computer answered
    Passed(Answer),
}

impl Shelf {
    pub(crate) fn new(source: Source, window: u64) -> Arc<Shelf> {
        Arc::new(Shelf { source, window, places: Default::default(), songs: Default::default(), next: Default::default(), no_room: AtomicBool::new(false), small: AtomicBool::new(false) })
    }

    /// Android 1.11: from now on the smaller versions of songs are asked for, or the files.
    pub(crate) fn save_data(&self, on: bool) {
        self.small.store(on, Ordering::Relaxed);
    }

    /// Whether the song at `path` came in its smaller version (None: it is not here).
    pub(crate) fn is_small(&self, path: &str) -> Option<bool> {
        self.songs().iter().rev().find(|s| s.path == path).map(|s| s.small)
    }

    fn songs(&self) -> Vec<Arc<Song>> {
        self.songs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether another song that is being read is loaded now.
    fn busy_with_another(&self, than: &Arc<Song>) -> bool {
        self.songs().iter().filter(|s| !Arc::ptr_eq(s, than)).any(|s| s.is_busy())
    }

    /// The song at `path`, asked for from byte `from` on when it is not there.
    async fn song(self: &Arc<Self>, path: &str, from: u64) -> Result<Got, Refusal> {
        let place = {
            let mut places = self.places.lock().unwrap_or_else(|e| e.into_inner());
            let place = match places.iter().position(|p| p.path == path) {
                Some(i) => places.remove(i),
                None => Arc::new(Place { path: path.to_string(), song: Default::default() }),
            };
            places.push(place.clone());
            place
        };
        let mut slot = place.song.lock().await;
        let small = self.small.load(Ordering::Relaxed);
        if let Some(s) = slot.as_ref().filter(|s| s.now().over.is_none()) {
            // (Android 1.11) a smaller version is not played again once there is no need for it; one
            // that is being played, or was a moment ago (a jump), stays what it is
            if !s.small || small || s.is_in_use() {
                return Ok(Got::Kept(s.clone()));
            }
            s.end(Over::Gone);
        }
        let answer = (self.source)(path.to_string(), from, small).await?;
        let Some(Said { first, len, mime, small }) = song_in(&answer.head).filter(|s| s.first == from && s.len <= LONGEST) else { return Ok(Got::Passed(answer)) };
        if self.no_room.load(Ordering::Relaxed) {
            return Ok(Got::Passed(answer));
        }
        let file = match scratch() {
            Ok(f) => f,
            Err(e) => {
                crate::applog::warning("Link", &format!("The songs of the paired computer cannot be loaded ahead: {e}"));
                self.no_room.store(true, Ordering::Relaxed);
                return Ok(Got::Passed(answer));
            }
        };
        let id = number();
        let now = Now { parts: vec![], fetches: vec![(id, first)], readers: vec![], next: false, over: None, used: Instant::now() };
        let song = Arc::new(Song { path: path.to_string(), len, mime, small, file, shelf: Arc::downgrade(self), now: Mutex::new(now), changed: Notify::new() });
        self.songs.lock().unwrap_or_else(|e| e.into_inner()).push(song.clone());
        tokio::spawn(song.clone().fetch(id, first, Some(answer.body)));
        *slot = Some(song.clone());
        Ok(Got::Kept(song))
    }

    /// Answers a request for a song from what is there and what comes.  Err: the computer was not
    /// reached, and nothing was answered yet.
    pub(crate) async fn answer(self: &Arc<Self>, asked: &Asked, tcp: &mut TcpStream) -> Result<(), Refusal> {
        // (whoever asked may have gone away: nobody is left to tell)
        let _ = match self.song(&asked.path, asked.first).await? {
            Got::Kept(song) => self.give(&song, asked, tcp).await,
            Got::Passed(answer) => pass_on(answer, tcp).await,
        };
        self.tidy();
        Ok(())
    }

    async fn give(self: &Arc<Self>, song: &Arc<Song>, asked: &Asked, tcp: &mut TcpStream) -> std::io::Result<()> {
        let (len, first) = (song.len, asked.first);
        let last = asked.last.unwrap_or(len - 1).min(len - 1);
        if first > last {
            let head = format!("HTTP/1.1 416 Range Not Satisfiable\r\nConnection: close\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\n\r\n");
            tcp.write_all(head.as_bytes()).await?;
            return tcp.shutdown().await;
        }
        let reader = Reader::new(song, first);
        let status = if asked.part { format!("206 Partial Content\r\nContent-Range: bytes {first}-{last}/{len}") } else { "200 OK".into() };
        let head = format!("HTTP/1.1 {status}\r\nConnection: close\r\nAccept-Ranges: bytes\r\nContent-Type: {}\r\nContent-Length: {}\r\n\r\n", song.mime, last - first + 1);
        let (mut asks, mut to) = tcp.split();
        to.write_all(head.as_bytes()).await?;
        let mut piece = vec![0u8; PIECE];
        let mut at = first;
        let mut waits: Option<Instant> = None;
        while at <= last {
            let mut changed = pin!(song.changed.notified());
            changed.as_mut().enable();
            song.want(at, self.window);
            let most = piece.len().min((last - at + 1) as usize);
            let n = song.read(at, &mut piece[..most])?;
            if n > 0 {
                if let Some(t) = waits.take().filter(|t| at > first && t.elapsed() > NOTICED) {
                    crate::applog::info("Link", &format!("A song of the paired computer waited {:.1} s for the network.", t.elapsed().as_secs_f64()));
                }
                to.write_all(&piece[..n]).await?;
                at += n as u64;
                reader.moved(at);
                continue;
            }
            let over = song.now().over;
            if over == Some(Over::NoRoom) {
                self.no_room.store(true, Ordering::Relaxed);
                let Ok(mut rest) = (self.source)(song.path.clone(), at, song.small).await else { return Err(std::io::ErrorKind::BrokenPipe.into()) };
                if song_in(&rest.head).is_none_or(|s| s.first != at || s.len != len || s.small != song.small) {
                    return Err(std::io::ErrorKind::BrokenPipe.into());
                }
                tokio::io::copy(&mut (&mut rest.body).take(last - at + 1), &mut to).await?;
                break;
            }
            // (whoever reads it finds it too short, and so knows that it was cut off)
            if over.is_some() || waits.get_or_insert_with(Instant::now).elapsed() > PATIENCE {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            let mut more = [0u8; 64];
            tokio::select! {
                () = &mut changed => {}
                () = tokio::time::sleep(Duration::from_millis(500)) => {}
                r = asks.read(&mut more) => if !matches!(r, Ok(1..)) {
                    return Ok(()); // (it was closed)
                },
            }
        }
        to.shutdown().await
    }

    /// The song that comes after the one that plays (None: there is none): its beginning is
    /// loaded as soon as the one that plays needs nothing.
    pub(crate) fn load_next(self: &Arc<Self>, path: Option<&str>) {
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        if next.as_ref().map(|(p, _)| p.as_str()) == path {
            return;
        }
        if let Some((_, task)) = next.take() {
            task.abort();
        }
        for s in self.songs() {
            s.now().next = false;
        }
        if let Some(path) = path {
            let task = tokio::spawn(next_song(Arc::downgrade(self), path.to_string()));
            *next = Some((path.to_string(), task.abort_handle()));
        }
    }

    /// Lets go of what nobody reads: what was not used for long, and what is too much.
    pub(crate) fn tidy(&self) {
        let (mut songs, mut bytes) = (0, 0);
        let mut kept = self.songs();
        kept.sort_by_key(|s| std::cmp::Reverse(s.now().used));
        kept.retain(|s| {
            let now = s.now();
            if !now.readers.is_empty() || now.next || (!now.fetches.is_empty() && now.over.is_none()) {
                return true;
            }
            (songs, bytes) = (songs + 1, bytes + now.bytes());
            now.over.is_none() && now.used.elapsed() < KEEP_FOR && songs <= KEEP_SONGS && bytes <= KEEP_BYTES
        });
        let mut all = self.songs.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|s| kept.iter().any(|k| Arc::ptr_eq(k, s)));
        let mut places = self.places.lock().unwrap_or_else(|e| e.into_inner());
        // (one that is being asked for, or waited for, stays)
        places.retain(|p| Arc::strong_count(p) > 1 || p.song.try_lock().map_or(true, |s| s.as_ref().is_some_and(|s| all.iter().any(|k| Arc::ptr_eq(k, s)))));
    }

    /// Lets go of everything: the user is done with the computer, or its pairing was removed.
    pub(crate) fn clear(self: &Arc<Self>) {
        self.load_next(None);
        for s in self.songs() {
            s.end(Over::Closed);
        }
        self.songs.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.places.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl Song {
    /// Someone reads it, and it is being loaded.
    fn is_busy(&self) -> bool {
        let now = self.now();
        !now.readers.is_empty() && !now.fetches.is_empty()
    }

    /// Someone reads it, or did a moment ago, or it was loaded to be the next.
    fn is_in_use(&self) -> bool {
        let now = self.now();
        !now.readers.is_empty() || now.next || now.used.elapsed() < JUST_NOW
    }
}

async fn pass_on(answer: Answer, tcp: &mut TcpStream) -> std::io::Result<()> {
    let mut answer = answer;
    tcp.write_all(&answer.head).await?;
    tokio::io::copy(&mut answer.body, tcp).await?;
    tcp.shutdown().await
}

/// Loads the beginning of the next song whenever the song that plays needs nothing.
async fn next_song(shelf: Weak<Shelf>, path: String) {
    let mut quiet = Instant::now();
    let mut tries = 0;
    loop {
        tokio::time::sleep(QUIET / 6).await;
        let Some(shelf) = shelf.upgrade() else { return };
        if shelf.songs().iter().any(|s| s.path != path && s.is_busy()) {
            quiet = Instant::now();
        }
        if quiet.elapsed() < QUIET {
            continue;
        }
        match shelf.song(&path, 0).await {
            Ok(Got::Kept(song)) => {
                song.now().next = true;
                song.want(0, shelf.window * 2);
                if song.now().loaded_to(0) >= song.len.min(shelf.window) {
                    return;
                }
            }
            // (it is not kept: too long, or no room)
            Ok(Got::Passed(_)) => return,
            Err(_) if tries < 5 => (tries, quiet) = (tries + 1, Instant::now()),
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::runtime;
    use std::sync::atomic::AtomicUsize;

    const MB: usize = 1 << 20;

    /// A computer with one song, and what it was asked for.
    struct Pc {
        song: Mutex<Arc<Vec<u8>>>,
        /// its smaller version (None: an older version of the app, which has none)
        small: Mutex<Option<Arc<Vec<u8>>>>,
        /// the bytes at which it was asked to begin
        asked: Mutex<Vec<u64>>,
        /// how many bytes it sent
        sent: AtomicUsize,
        /// its connection is lost after so many bytes of an answer (0: it is not there at all)
        breaks: AtomicUsize,
        /// a piece takes this long (µs)
        slow: AtomicU64,
    }

    impl Pc {
        fn new(len: usize) -> Arc<Pc> {
            Arc::new(Pc { song: Mutex::new(Pc::file(len)), small: Default::default(), asked: Default::default(), sent: AtomicUsize::new(0), breaks: AtomicUsize::new(usize::MAX), slow: AtomicU64::new(0) })
        }

        fn file(len: usize) -> Arc<Vec<u8>> {
            Arc::new((0..len).map(|i| (i as u32).wrapping_mul(2_654_435_761).to_be_bytes()[0]).collect())
        }

        fn song(&self) -> Vec<u8> {
            self.song.lock().unwrap().to_vec()
        }

        fn shelf(self: &Arc<Pc>, window: usize) -> Arc<Shelf> {
            let pc = self.clone();
            Shelf::new(
                Box::new(move |path, from, small| {
                    let pc = pc.clone();
                    Box::pin(async move { pc.answer(&path, from, small) })
                }),
                window as u64,
            )
        }

        fn answer(self: &Arc<Pc>, path: &str, from: u64, small: bool) -> Result<Answer, Refusal> {
            self.asked.lock().unwrap().push(from);
            let breaks = self.breaks.load(Ordering::SeqCst);
            if breaks == 0 {
                return Err(Refusal { code: 502, why: "not there".into() });
            }
            if !path.contains("song") {
                return Ok(Answer { head: b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\n".to_vec(), body: Box::new(std::io::Cursor::new(b"none".to_vec())) });
            }
            let small = self.small.lock().unwrap().clone().filter(|_| small);
            let said = if small.is_some() { format!("{}: Opus 256\r\n", crate::smaller::SENT) } else { String::new() };
            let song = small.unwrap_or_else(|| self.song.lock().unwrap().clone());
            let len = song.len();
            let head = format!("HTTP/1.1 206 Partial Content\r\n{said}Content-Type: audio/flac\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{len}\r\n\r\n", len as u64 - from, len - 1);
            let (body, mut to) = tokio::io::duplex(PIECE);
            let pc = self.clone();
            tokio::spawn(async move {
                for piece in song[from as usize..].chunks(PIECE) {
                    if pc.sent.load(Ordering::SeqCst) >= pc.breaks.load(Ordering::SeqCst) || to.write_all(piece).await.is_err() {
                        return;
                    }
                    pc.sent.fetch_add(piece.len(), Ordering::SeqCst);
                    let slow = pc.slow.load(Ordering::SeqCst);
                    if slow > 0 {
                        tokio::time::sleep(Duration::from_micros(slow)).await;
                    }
                }
            });
            Ok(Answer { head: head.into_bytes(), body: Box::new(body) })
        }

        fn asked(&self) -> Vec<u64> {
            self.asked.lock().unwrap().clone()
        }
    }

    /// A request to the shelf, as the player's: the connection, after its answer's head.
    async fn ask(shelf: &Arc<Shelf>, path: &str, range: Option<&str>) -> (String, TcpStream) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (mut tcp, _) = listener.accept().await.unwrap();
        let range = range.map_or(String::new(), |r| format!("Range: bytes={r}\r\n"));
        let asked = Asked::read(format!("GET {path} HTTP/1.1\r\nHost: x\r\n{range}\r\n").as_bytes()).unwrap();
        let shelf = shelf.clone();
        tokio::spawn(async move {
            if let Err(r) = shelf.answer(&asked, &mut tcp).await {
                let _ = tcp.write_all(format!("HTTP/1.1 {} {}\r\n\r\n", r.code, r.why).as_bytes()).await;
            }
        });
        let mut head = vec![];
        while !head.ends_with(b"\r\n\r\n") {
            head.push(client.read_u8().await.unwrap());
        }
        (String::from_utf8(head).unwrap(), client)
    }

    async fn rest(mut client: TcpStream) -> Vec<u8> {
        let mut all = vec![];
        let _ = client.read_to_end(&mut all).await;
        all
    }

    async fn until(what: &str, mut f: impl FnMut() -> bool) {
        for _ in 0..1000 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what}");
    }

    #[test]
    fn requests_and_answers_are_read() {
        let asked = |head: &str| Asked::read(head.as_bytes()).map(|a| (a.path, a.first, a.last, a.part));
        assert_eq!(asked("GET /media/ab.flac HTTP/1.1\r\nHost: x\r\n\r\n"), Some(("/media/ab.flac".into(), 0, None, false)));
        assert_eq!(asked("GET /media/ab.flac HTTP/1.1\r\nrange: bytes=7-\r\n\r\n"), Some(("/media/ab.flac".into(), 7, None, true)));
        assert_eq!(asked("GET /media/ab.flac HTTP/1.1\r\nRange: bytes=7-9\r\n\r\n"), Some(("/media/ab.flac".into(), 7, Some(9), true)));
        for other in ["Range: bytes=-9", "Range: bytes=x-", "Range: lines=1-2", "Cache-Control: no-store"] {
            assert_eq!(asked(&format!("GET /media/ab.flac HTTP/1.1\r\n{other}\r\n\r\n")), None, "{other}");
        }
        assert_eq!(asked("HEAD /media/ab.flac HTTP/1.1\r\n\r\n"), None);
        assert_eq!(asked("GET /cover/ab.png HTTP/1.1\r\n\r\n"), None);

        let song = |head: &str| song_in(head.as_bytes()).map(|s| (s.first, s.len, s.mime, s.small));
        assert_eq!(song("HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Length: 90\r\nContent-Range: bytes 10-99/100\r\n\r\n"), Some((10, 100, "audio/flac".into(), false)));
        assert_eq!(song("HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n").map(|s| (s.0, s.1)), Some((0, 100)));
        assert_eq!(song("HTTP/1.1 200 OK\r\nContent-Length: 9\r\nx-ump-data-saver: Opus 256\r\n\r\n").map(|s| (s.1, s.3)), Some((9, true)));
        assert_eq!(song("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"), None, "an empty file");
        assert_eq!(song("HTTP/1.1 404 Not Found\r\nContent-Length: 100\r\n\r\n"), None);
        assert_eq!(song("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */100\r\n\r\n"), None);
    }

    /// What was "choppy": the player reads a little and waits, and the network stops for a while.
    #[test]
    fn a_song_is_loaded_ahead_while_it_plays_and_crosses_the_network_once() {
        runtime().block_on(async {
            let pc = Pc::new(6 * MB);
            let shelf = pc.shelf(16 * MB);
            let (head, mut player) = ask(&shelf, "/media/song.flac", Some("0-")).await;
            assert!(head.starts_with("HTTP/1.1 206 "), "{head}");
            assert!(head.contains(&format!("Content-Range: bytes 0-{}/{}\r\n", 6 * MB - 1, 6 * MB)) && head.contains("Content-Type: audio/flac\r\n"), "{head}");
            let mut begun = vec![0u8; 100_000];
            player.read_exact(&mut begun).await.unwrap();
            // the player takes nothing more for now, and still all of it comes
            until("the whole song", || pc.sent.load(Ordering::SeqCst) == 6 * MB).await;
            pc.breaks.store(0, Ordering::SeqCst);
            // its tags and its waveform come from what is there
            let (head, tags) = ask(&shelf, "/media/song.flac", Some("0-99")).await;
            assert!(head.contains("Content-Length: 100\r\n"), "{head}");
            assert_eq!(rest(tags).await, pc.song()[..100]);
            let (head, wave) = ask(&shelf, "/media/song.flac", None).await;
            assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
            assert!(rest(wave).await == pc.song());
            begun.extend(rest(player).await);
            assert!(begun == pc.song());
            assert_eq!(pc.asked(), [0]);
            // past its end, as the computer's own server says it
            assert!(ask(&shelf, "/media/song.flac", Some("9999999-")).await.0.starts_with("HTTP/1.1 416 "));
        });
    }

    #[test]
    fn two_that_begin_a_song_at_once_share_it() {
        runtime().block_on(async {
            let pc = Pc::new(3 * MB);
            let shelf = pc.shelf(16 * MB);
            let (a, b) = tokio::join!(ask(&shelf, "/media/song.flac", Some("0-")), ask(&shelf, "/media/song.flac", Some("0-")));
            let (a, b) = tokio::join!(rest(a.1), rest(b.1));
            assert!(a == pc.song() && b == pc.song());
            assert_eq!(pc.asked(), [0]);
        });
    }

    #[test]
    fn a_lost_connection_is_taken_up_where_it_broke_off() {
        runtime().block_on(async {
            let pc = Pc::new(4 * MB);
            pc.breaks.store(MB, Ordering::SeqCst);
            let shelf = pc.shelf(16 * MB);
            let (_, player) = ask(&shelf, "/media/song.flac", Some("0-")).await;
            let player = tokio::spawn(rest(player));
            until("the connection is lost", || pc.asked().len() > 2).await;
            assert_eq!(pc.asked()[1], MB as u64);
            // for a while the computer is not there at all, then it is again
            pc.breaks.store(0, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(1200)).await;
            pc.breaks.store(usize::MAX, Ordering::SeqCst);
            assert!(player.await.unwrap() == pc.song());
            assert!(pc.asked()[1..].iter().all(|a| *a == MB as u64), "{:?}", pc.asked());
        });
    }

    #[test]
    fn only_the_window_is_loaded_and_a_jump_begins_there() {
        runtime().block_on(async {
            let pc = Pc::new(20 * MB);
            let shelf = pc.shelf(4 * MB);
            let (_, mut player) = ask(&shelf, "/media/song.flac", Some("0-")).await;
            let mut begun = vec![0u8; MB];
            player.read_exact(&mut begun).await.unwrap();
            // it comes to rest: nothing more for a player that waits (what the two ends of the
            // connection to the player hold counts as read, and they take more for a while)
            let mut sent = (0, Instant::now());
            until("the window is full", || {
                let now = pc.sent.load(Ordering::SeqCst);
                if now != sent.0 {
                    sent = (now, Instant::now());
                }
                now > 0 && sent.1.elapsed() > Duration::from_millis(500)
            })
            .await;
            // (a player that takes its first bytes slower than they come was still at the start when
            // the window was full, and it is filled up again only once half of it is used)
            assert!((4 * MB..16 * MB).contains(&sent.0), "{}", sent.0);
            // (when the connection took more after the window was full once, it was filled up again)
            let before = pc.asked();
            assert!(before[0] == 0 && before[1..].iter().all(|a| *a >= 4 * MB as u64 && *a < 16 * MB as u64), "{before:?}");
            // the user moves on in the song: it is loaded from there, not up to there
            drop(player);
            let (head, player) = ask(&shelf, "/media/song.flac", Some(&format!("{}-", 17 * MB))).await;
            assert!(head.starts_with("HTTP/1.1 206 "), "{head}");
            assert!(rest(player).await == pc.song()[17 * MB..]);
            assert_eq!(pc.asked()[before.len()..], [17 * MB as u64]);
            // from the beginning again: only what is missing in between comes
            let (_, player) = ask(&shelf, "/media/song.flac", None).await;
            assert!(rest(player).await == pc.song());
            let twice = pc.sent.load(Ordering::SeqCst) - 20 * MB;
            assert!(twice < MB, "{twice} bytes came twice");
        });
    }

    #[test]
    fn a_song_nobody_reads_is_not_loaded_further() {
        runtime().block_on(async {
            let pc = Pc::new(20 * MB);
            pc.slow.store(20_000, Ordering::SeqCst);
            let shelf = pc.shelf(16 * MB);
            let (_, player) = ask(&shelf, "/media/song.flac", Some("0-")).await;
            drop(player);
            until("it stops", || shelf.songs().iter().all(|s| s.now().fetches.is_empty())).await;
            assert!(pc.sent.load(Ordering::SeqCst) < 10 * MB);
        });
    }

    #[test]
    fn the_next_song_is_loaded_once_the_one_that_plays_needs_nothing() {
        runtime().block_on(async {
            let pc = Pc::new(6 * MB);
            pc.slow.store(5_000, Ordering::SeqCst);
            let shelf = pc.shelf(4 * MB);
            let (_, mut player) = ask(&shelf, "/media/song1.flac", Some("0-")).await;
            let mut begun = vec![0u8; 3 * MB];
            player.read_exact(&mut begun).await.unwrap();
            shelf.load_next(Some("/media/song2.flac"));
            let of = |path: &str| shelf.songs().into_iter().find(|s| s.path == path);
            until("the next one", || of("/media/song2.flac").is_some()).await;
            assert_eq!(of("/media/song1.flac").unwrap().now().loaded_to(0), 6 * MB as u64, "the one that plays was first");
            let next = of("/media/song2.flac").unwrap();
            until("its beginning", || next.now().fetches.is_empty()).await;
            let to = next.now().loaded_to(0) as usize;
            assert!((4 * MB..4 * MB + PIECE).contains(&to), "{to}");
            // without the computer the song begins all the same
            pc.breaks.store(0, Ordering::SeqCst);
            let (_, mut player) = ask(&shelf, "/media/song2.flac", Some("0-")).await;
            player.read_exact(&mut begun).await.unwrap();
            assert!(begun == pc.song()[..3 * MB]);
            shelf.load_next(None);
            assert!(!next.now().next);
        });
    }

    #[test]
    fn what_is_no_song_passes_and_what_is_lost_ends() {
        runtime().block_on(async {
            let pc = Pc::new(3 * MB);
            let shelf = pc.shelf(MB);
            let (head, body) = ask(&shelf, "/media/other.flac", Some("0-")).await;
            assert!(head.starts_with("HTTP/1.1 404 "), "{head}");
            assert_eq!(rest(body).await, b"none");
            // the computer is not there: the sentence comes, and the next request asks again
            pc.breaks.store(0, Ordering::SeqCst);
            assert!(ask(&shelf, "/media/song.flac", None).await.0.starts_with("HTTP/1.1 502 not there"));
            pc.breaks.store(usize::MAX, Ordering::SeqCst);
            // (slowly, or a busy machine has the whole song there before the door closes)
            pc.slow.store(2_000, Ordering::SeqCst);
            let (_, mut player) = ask(&shelf, "/media/song.flac", None).await;
            let mut begun = vec![0u8; 1000];
            player.read_exact(&mut begun).await.unwrap();
            // the door is closed: the song is cut off, and nothing is kept
            shelf.clear();
            assert!(rest(player).await.len() < pc.song().len() - 1000);
            assert!(shelf.songs().is_empty() && shelf.places.lock().unwrap().is_empty());
        });
    }

    #[test]
    fn a_file_that_changed_on_the_computer_is_not_mixed_with_the_old_one() {
        runtime().block_on(async {
            let pc = Pc::new(6 * MB);
            let shelf = pc.shelf(MB);
            let (_, mut player) = ask(&shelf, "/media/song.flac", None).await;
            let mut begun = vec![0u8; 1000];
            player.read_exact(&mut begun).await.unwrap();
            until("the window is full", || !shelf.songs()[0].is_busy()).await;
            *pc.song.lock().unwrap() = Pc::file(7 * MB);
            assert!(rest(player).await.len() < 6 * MB - 1000, "it is cut off, so the player knows");
            let (_, player) = ask(&shelf, "/media/song.flac", None).await;
            assert!(rest(player).await == pc.song(), "asked for again from its beginning");
        });
    }

    #[test]
    fn songs_that_were_not_read_for_long_or_are_too_many_go() {
        runtime().block_on(async {
            let pc = Pc::new(1000);
            let shelf = pc.shelf(MB);
            for n in 0..KEEP_SONGS + 3 {
                let (_, player) = ask(&shelf, &format!("/media/song{n}.flac"), None).await;
                assert_eq!(rest(player).await, pc.song());
            }
            until("only the last ones stay", || {
                shelf.tidy();
                shelf.songs().len() == KEEP_SONGS
            })
            .await;
            assert_eq!(shelf.places.lock().unwrap().len(), KEEP_SONGS);
            assert!(shelf.songs().iter().any(|s| s.path == format!("/media/song{}.flac", KEEP_SONGS + 2)));
            // (a computer that was started a moment ago cannot tell of a quarter of an hour ago)
            let Some(before) = Instant::now().checked_sub(KEEP_FOR) else { return };
            for s in shelf.songs() {
                s.now().used = before;
            }
            shelf.tidy();
            assert!(shelf.songs().is_empty() && shelf.places.lock().unwrap().is_empty());
        });
    }

    /// Android 1.11, the data saver: on mobile data the smaller version comes, a song that plays
    /// stays what it is, and a smaller one is not played again on Wi-Fi.
    #[test]
    fn the_smaller_version_comes_while_data_is_saved() {
        runtime().block_on(async {
            let pc = Pc::new(3 * MB);
            let shelf = pc.shelf(WINDOW as usize);
            let read = |path: &'static str| {
                let shelf = shelf.clone();
                async move {
                    let (_, mut player) = ask(&shelf, path, Some("0-")).await;
                    let mut all = vec![];
                    player.read_to_end(&mut all).await.unwrap();
                    all.len()
                }
            };
            shelf.save_data(true);
            assert_eq!(read("/media/song1.flac").await, 3 * MB, "an older version sends the file");
            assert_eq!(shelf.is_small("/media/song1.flac"), Some(false));
            *pc.small.lock().unwrap() = Some(Pc::file(MB));
            assert_eq!(read("/media/song2.flac").await, MB);
            assert_eq!((shelf.is_small("/media/song2.flac"), shelf.is_small("/media/song3.flac")), (Some(true), None));
            assert_eq!(read("/media/song1.flac").await, 3 * MB, "what is here is not loaded again");
            // on Wi-Fi: the one that played a moment ago is still the same, later it is the file
            shelf.save_data(false);
            assert_eq!(read("/media/song2.flac").await, MB);
            for s in shelf.songs() {
                s.now().used = Instant::now() - JUST_NOW;
            }
            assert_eq!(read("/media/song2.flac").await, 3 * MB);
            assert_eq!(shelf.is_small("/media/song2.flac"), Some(false));
        });
    }
}
