//! 2.58 / Android 1.11: smaller versions of the library's songs, for a phone on mobile data (the
//! user's ask of 2026-12-26, after "How much data should I be expected to be consuming via phone
//! playback?": "Let's implement that").
//!
//! * A phone on mobile data asks for a song with the header [`ASKS`] (`ahead.rs`).  The computer
//!   then makes an Opus version of it at [`KBITS`] kbit/s (about 115 MB an hour, a fifth to a
//!   tenth of a lossless file) and answers the song's address with that; the answer has the
//!   header [`SENT`].  An older version of the app knows neither and sends the file.
//! * The whole song is made before it is sent (a few seconds; the phone asks for the next song
//!   while one plays), because whoever reads a song looks at its end first, for its length.
//! * A file that is lossy already is sent as it is: it is about as small, and making it again
//!   would only take from its sound.
//! * What was made is kept for a while ([`KEEP_FOR`]) as temporary files without a name, and it is
//!   the same every time, so a song whose connection was lost goes on where it stopped.

use std::fs::File;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use crate::{ahead, probe};

/// The request's header of a device that wants songs smaller (its value: the kbit/s it wants at
/// most; for now there is one size).
pub const ASKS: &str = "X-UMP-Data-Saver";
/// The answer's header when it is the smaller version: what it is ("Opus 256").
pub const SENT: &str = "X-UMP-Data-Saver";
pub const KBITS: u32 = 256;
pub const MIME: &str = "audio/ogg";
/// How long a song's smaller version is kept after it was last asked for, and how many.
const KEEP_FOR: Duration = Duration::from_secs(20 * 60);
const KEEP: usize = 12;
/// A song this long is made with less effort, so that the phone does not wait for it.
const LONG: f64 = 20.0 * 60.0;

/// What the answer's header says of it.
pub fn label() -> String {
    format!("Opus {KBITS}")
}

/// A smaller version: its bytes.
pub struct Small {
    file: File,
    pub len: u64,
}

impl Small {
    pub fn read_at(&self, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
        ahead::read_at(&self.file, buf, at)
    }
}

/// The file as it was when its smaller version was made.
type Stamp = (u64, Option<SystemTime>);

struct Entry {
    path: String,
    stamp: Stamp,
    /// (locked while it is made: whoever else wants it waits)
    made: Mutex<Option<Option<Arc<Small>>>>,
    used: Mutex<Instant>,
}

/// The smaller versions made so far.
#[derive(Default)]
pub struct Smaller {
    entries: Mutex<Vec<Arc<Entry>>>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Smaller {
    /// The smaller version of the song at `path`, made now when it is not there.  None: the file
    /// is sent as it is (it is lossy or small already, or it could not be made smaller).
    pub fn of(&self, path: &str) -> Option<Arc<Small>> {
        let meta = std::fs::metadata(path).ok()?;
        let stamp = (meta.len(), meta.modified().ok());
        let entry = {
            let mut entries = locked(&self.entries);
            entries.retain(|e| Arc::strong_count(e) > 1 || locked(&e.used).elapsed() < KEEP_FOR);
            let entry = match entries.iter().position(|e| e.path == path && e.stamp == stamp) {
                Some(i) => entries.remove(i),
                None => Arc::new(Entry { path: path.to_string(), stamp, made: Mutex::new(None), used: Mutex::new(Instant::now()) }),
            };
            *locked(&entry.used) = Instant::now();
            entries.push(entry.clone()); // (the one used last is the last)
            let over = entries.len().saturating_sub(KEEP);
            entries.drain(..over);
            entry
        };
        let mut made = locked(&entry.made);
        made.get_or_insert_with(|| {
            let begun = Instant::now();
            match make(path, stamp.0) {
                Ok(Some(s)) => {
                    let mb = |n: u64| n as f64 / 1e6;
                    crate::applog::info("Link", &format!("Data saver: a song was made smaller for a paired device in {:.1} s ({:.1} MB instead of {:.1}).", begun.elapsed().as_secs_f64(), mb(s.len), mb(stamp.0)));
                    Some(Arc::new(s))
                }
                Ok(None) => None,
                Err(why) => {
                    crate::applog::warning("Link", &format!("Data saver: a song could not be made smaller and is sent as it is: {why}"));
                    None
                }
            }
        })
        .clone()
    }

    /// Lets go of what was not asked for lately.
    pub fn tidy(&self) {
        locked(&self.entries).retain(|e| Arc::strong_count(e) > 1 || locked(&e.used).elapsed() < KEEP_FOR);
    }
}

/// FFmpeg's arguments: the song's sound as Opus, its tags kept (the volume adjustment is in them),
/// the same bytes every time.
fn args(path: &str, channels: u32, duration: f64) -> Vec<String> {
    let effort = if duration > LONG { "0" } else { "5" };
    let mut v: Vec<String> = ["-nostdin", "-v", "error", "-i", path, "-map", "0:a:0", "-vn"].map(String::from).to_vec();
    if channels > 2 {
        v.extend(["-ac", "2"].map(String::from));
    }
    let rate = format!("{KBITS}k");
    v.extend(["-c:a", "libopus", "-b:a", &rate, "-compression_level", effort, "-fflags", "+bitexact", "-flags:a", "+bitexact", "-f", "ogg", "pipe:1"].map(String::from));
    v
}

/// Ok(None): it is lossy already, or no smaller than the file of `size` bytes (a quiet mono recording).
fn make(path: &str, size: u64) -> Result<Option<Small>, String> {
    let info = probe::probe(path).map_err(|e| e.to_string())?;
    if info.is_lossy {
        return Ok(None);
    }
    let mut file = ahead::scratch().map_err(|e| e.to_string())?;
    let mut child = probe::command(probe::tool("ffmpeg"))
        .args(args(path, info.channels, info.duration.unwrap_or_default()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut err = child.stderr.take();
    let said = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = err.as_mut().map(|e| e.read_to_string(&mut text));
        text
    });
    let mut out = child.stdout.take().ok_or("no output")?;
    let copied = std::io::copy(&mut out, &mut file).and_then(|n| file.flush().map(|()| n));
    drop(out);
    if copied.is_err() {
        let _ = child.kill();
    }
    let ended = child.wait().map_err(|e| e.to_string())?;
    let said = said.join().unwrap_or_default();
    let len = copied.map_err(|e| e.to_string())?;
    if !ended.success() || len == 0 {
        return Err(said.trim().to_string());
    }
    Ok((len < size).then_some(Small { file, len }))
}
