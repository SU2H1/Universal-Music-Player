//! Burning audio CDs (2.27, issue #13 item 3b): songs of the library written to a blank CD-R
//! or CD-RW as an audio CD that any CD player plays.
//!
//! * The songs are made CD audio first (`prepare()`): FFmpeg decodes each one to 44.1 kHz,
//!   16-bit stereo (soxr where the FFmpeg has it; triangular dither only where bits are lost,
//!   so a CD-quality song stays bit for bit the same), and each becomes a track of whole
//!   sectors (588 samples, 1/75 s) in a temporary folder.  Without gaps the samples that do
//!   not fill a song's last sector move on to the start of the next track, so the music is
//!   one unbroken stream; with gaps each track is filled up with silence.  A track is at
//!   least 4 seconds long (the Red Book's minimum), a disc holds at most 99 tracks.
//! * Gaps: "2 seconds" puts the standard two seconds of silence between the songs, "None"
//!   writes them without any (for live albums and DJ mixes), on systems that can.
//! * Writing: Windows through IMAPI2 (the system's own CD writer: track-at-once for 2-second
//!   gaps, a disc-at-once raw image without them), macOS through `drutil burn -audio` (the
//!   system's standard gaps only), Linux and other systems through wodim, cdrecord or
//!   cdrskin in disc-at-once mode (the program is looked up on the PATH;
//!   `$REALHIRES_CD_BURN_TOOL` names another, as the tests do).  `$REALHIRES_CD_SIM` (shared
//!   with the ripper) turns the drive into a simulated one: a blank disc is `blank.txt`, and
//!   burning writes the `disc.toc` and `disc.pcm` that the ripper reads back.
//!
//! Nothing is sent anywhere; the songs themselves are never changed.

use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::cdrip::{self, Drive, Toc, TocTrack, LEAD_IN, SECTOR_BYTES};
use crate::probe;

/// The silence between songs with "2 seconds": 150 sectors.
pub const GAP_SECTORS: u32 = 150;
/// The shortest track the Red Book allows: 4 seconds.
pub const MIN_SECTORS: u32 = 300;
pub const MAX_TRACKS: usize = 99;
/// What an 80-minute CD-R holds after the 2-second lead-in of the first track.
pub const CD_80: u32 = 80 * 60 * 75 - LEAD_IN;
/// What a 74-minute CD-R holds.
pub const CD_74: u32 = 74 * 60 * 75 - LEAD_IN;
/// A WAV header's bytes (`cdrip::wav_header`).
pub const HEADER_BYTES: u64 = 44;
/// The program that writes the disc (tests: a script that acts like wodim).
pub const TOOL_ENV: &str = "REALHIRES_CD_BURN_TOOL";
/// The programs looked for on the PATH, in this order.
pub const TOOLS: [&str; 3] = ["wodim", "cdrecord", "cdrskin"];
/// The drive's name on macOS, where the system chooses the drive.
pub const MAC_DRIVE: &str = "The Mac's disc drive";

pub const NO_BURNER: &str = "No CD drive that can write discs was found.";
pub const NO_TOOL: &str = "Writing CDs on this computer needs wodim, cdrecord or cdrskin. Install one of them (for example with sudo apt install wodim) and try again.";
pub const NO_DISC: &str = "There is no disc in the drive. Put a blank CD-R or CD-RW in it.";
pub const NOT_BLANK: &str = "The disc in the drive is not blank. Put a blank CD-R or CD-RW in it.";
pub const NOT_RECORDABLE: &str = "The disc in the drive cannot be written. Put a blank CD-R or CD-RW in it.";
pub const NO_SONGS: &str = "There are no songs to burn.";
pub const TOO_MANY: &str = "A CD holds at most 99 tracks. Take some songs out.";
pub const TOO_LONG: &str = "These songs are longer than the CD holds. Take some songs out.";
pub const STOPPED: &str = "Stopped before the disc was written; the disc was not touched.";
pub const NO_GAPLESS: &str = "This drive cannot write songs without gaps. Choose 2 seconds between the songs.";
pub const NO_SOUND: &str = "The song has no sound that could be read.";

pub const SENTENCES: [&str; 12] = [
    NO_BURNER,
    NO_TOOL,
    NO_DISC,
    NOT_BLANK,
    NOT_RECORDABLE,
    NO_SONGS,
    TOO_MANY,
    TOO_LONG,
    STOPPED,
    NO_GAPLESS,
    NO_SOUND,
    MAC_DRIVE,
];

/// The silence between the songs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// the standard 2 seconds
    TwoSeconds,
    /// none: the songs follow each other as one stream
    None,
}

/// A song to burn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub path: String,
    pub title: String,
    pub artist: String,
    /// its length as the library knows it (the plan; the disc gets what FFmpeg decodes)
    pub seconds: f64,
}

/// What is in the drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Media {
    /// a CD-R or CD-RW that can be written, with the sectors it holds when the drive says
    Recordable(Option<u32>),
    NotBlank,
    NotRecordable,
    /// the system does not say before burning (macOS)
    Unknown,
}

/// A track ready to be written: its file (WAV or raw little-endian PCM) and its sectors
/// (with the silence after it when the gaps are in the data).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub file: PathBuf,
    pub sectors: u32,
}

/// How the tracks are written for this system's writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// the files are WAV files (else raw PCM, for IMAPI2)
    pub header: bool,
    /// the 2 seconds between songs are written as silence at the end of each track (wodim
    /// and cdrecord in disc-at-once mode take the last 150 sectors of a track as the next
    /// one's pregap); else the writer puts them in
    pub silence_in_data: bool,
}

fn sim_folder() -> Option<PathBuf> {
    std::env::var_os(cdrip::SIM_ENV).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The writing program of `$REALHIRES_CD_BURN_TOOL`, or (on Linux and other systems without
/// a writer of their own) the first of `TOOLS` on the PATH.
pub fn tool_path() -> Option<PathBuf> {
    if let Some(t) = std::env::var_os(TOOL_ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(t));
    }
    if cfg!(any(windows, target_os = "macos")) {
        return None;
    }
    TOOLS.iter().find_map(|t| probe::find_tool(t))
}

enum Writer {
    Sim(PathBuf),
    Tool(PathBuf),
    System,
}

fn writer() -> Result<Writer, String> {
    if let Some(t) = std::env::var_os(TOOL_ENV).filter(|v| !v.is_empty()) {
        return Ok(Writer::Tool(PathBuf::from(t)));
    }
    if let Some(dir) = sim_folder() {
        return Ok(Writer::Sim(dir));
    }
    if cfg!(any(windows, target_os = "macos")) {
        return Ok(Writer::System);
    }
    tool_path().map(Writer::Tool).ok_or_else(|| NO_TOOL.to_string())
}

/// Whether this system can write songs without gaps between them.
pub fn gapless_available() -> bool {
    !matches!(writer(), Ok(Writer::System)) || cfg!(windows)
}

/// How this system's writer wants the tracks.
pub fn layout() -> Layout {
    match writer() {
        Ok(Writer::System) if cfg!(windows) => Layout { header: false, silence_in_data: false },
        Ok(Writer::System) => Layout { header: true, silence_in_data: false },
        _ => Layout { header: true, silence_in_data: true },
    }
}

/// The drives that may write CDs.
pub fn burners() -> Vec<Drive> {
    if sim_folder().is_some() {
        return cdrip::drives();
    }
    sys::burners()
}

/// What is in the drive.
pub fn media(d: &Drive) -> Result<Media, String> {
    match writer()? {
        Writer::Sim(dir) => sim_media(&dir),
        Writer::Tool(t) => tool_media(&t, d),
        Writer::System => sys::media(d),
    }
}

/// The sectors `songs` take on a disc (an estimate from their lengths, each at least 4 s,
/// with the 2-second gaps), for the length shown before burning.
pub fn estimate(songs: &[Song], gap: Gap) -> u32 {
    let mut total: u64 = 0;
    for (k, s) in songs.iter().enumerate() {
        let sectors = (s.seconds.max(0.0) * 75.0).ceil() as u64;
        total += sectors.max(MIN_SECTORS as u64);
        if gap == Gap::TwoSeconds && k + 1 < songs.len() {
            total += GAP_SECTORS as u64;
        }
    }
    total.min(u32::MAX as u64) as u32
}

/// The sectors the prepared tracks take on the disc, with the gaps the writer puts in.
pub fn disc_sectors(tracks: &[Track], gap: Gap, layout: Layout) -> u32 {
    let mut total: u64 = tracks.iter().map(|t| t.sectors as u64).sum();
    if gap == Gap::TwoSeconds && !layout.silence_in_data && tracks.len() > 1 {
        total += GAP_SECTORS as u64 * (tracks.len() as u64 - 1);
    }
    total.min(u32::MAX as u64) as u32
}

/// "73:12" for sectors.
pub fn length_text(sectors: u32) -> String {
    let s = sectors / 75;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Why these songs cannot go on a disc of `capacity` sectors, or None.
pub fn check(songs: &[Song], gap: Gap, capacity: u32) -> Option<&'static str> {
    if songs.is_empty() {
        Some(NO_SONGS)
    } else if songs.len() > MAX_TRACKS {
        Some(TOO_MANY)
    } else if estimate(songs, gap) > capacity {
        Some(TOO_LONG)
    } else {
        None
    }
}

// ------------------------------------------------------------- preparing ---

/// A temporary folder for the tracks, removed with everything in it when dropped.
pub struct TempFolder(pub PathBuf);

impl TempFolder {
    pub fn new() -> std::io::Result<TempFolder> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir()
            .join(format!("realhires-burn-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir)?;
        Ok(TempFolder(dir))
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The FFmpeg filter that makes CD audio: 44.1 kHz, 16 bits (dithered only when bits are
/// lost), stereo.
pub fn cd_filter(soxr: bool) -> String {
    let resampler = if soxr { "resampler=soxr:precision=28:" } else { "" };
    format!("aresample=44100:{resampler}osf=s16:dither_method=triangular")
}

/// Whole sectors are written, the rest waits (< one sector) for more.
struct SectorWriter<W: Write> {
    out: W,
    pending: Vec<u8>,
    /// whole sectors written
    sectors: u64,
}

impl<W: Write> SectorWriter<W> {
    fn write(&mut self, mut data: &[u8]) -> std::io::Result<()> {
        let sb = SECTOR_BYTES;
        if !self.pending.is_empty() {
            let need = sb - self.pending.len();
            let take = need.min(data.len());
            self.pending.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.pending.len() == sb {
                self.out.write_all(&self.pending)?;
                self.pending.clear();
                self.sectors += 1;
            }
        }
        let whole = data.len() / sb * sb;
        if whole > 0 {
            self.out.write_all(&data[..whole])?;
            self.sectors += (whole / sb) as u64;
        }
        self.pending.extend_from_slice(&data[whole..]);
        Ok(())
    }

    /// Fill the last sector with silence.
    fn pad(&mut self) -> std::io::Result<()> {
        if !self.pending.is_empty() {
            self.pending.resize(SECTOR_BYTES, 0);
            self.out.write_all(&self.pending)?;
            self.pending.clear();
            self.sectors += 1;
        }
        Ok(())
    }

    fn silence(&mut self, sectors: u64) -> std::io::Result<()> {
        let zero = vec![0u8; SECTOR_BYTES];
        for _ in 0..sectors {
            self.out.write_all(&zero)?;
        }
        self.sectors += sectors;
        Ok(())
    }
}

/// Decode one song as CD audio, handing the bytes (little-endian 16-bit stereo) to `sink`.
fn decode(song: &Song, stop: &AtomicBool, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<u64, String> {
    let mut child = probe::command(probe::tool("ffmpeg"))
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i", &song.path, "-map", "0:a:0", "-vn", "-sn", "-dn"])
        .args(["-af", &cd_filter(crate::fix::has_soxr()), "-ac", "2", "-ar", "44100"])
        .args(["-f", "s16le", "-acodec", "pcm_s16le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg could not be started: {e}."))?;
    let mut err = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let mut out = child.stdout.take().expect("piped");
    let mut buf = vec![0u8; 64 * SECTOR_BYTES];
    let mut total: u64 = 0;
    let mut failure = None;
    loop {
        if stop.load(Ordering::Relaxed) {
            failure = Some(STOPPED.to_string());
            break;
        }
        match out.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                total += n as u64;
                if let Err(e) = sink(&buf[..n]) {
                    failure = Some(e);
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                failure = Some(format!("The song could not be read: {e}."));
                break;
            }
        }
    }
    if failure.is_some() {
        let _ = child.kill();
    }
    drop(out);
    let status = child.wait();
    let text = errors.join().unwrap_or_default();
    if let Some(f) = failure {
        return Err(f);
    }
    match status {
        Ok(s) if s.success() => {}
        Ok(_) | Err(_) => {
            let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().trim_end_matches('.');
            return Err(if last.is_empty() {
                "FFmpeg could not decode the song.".to_string()
            } else {
                format!("FFmpeg could not decode the song: {last}.")
            });
        }
    }
    if total < 4 {
        return Err(NO_SOUND.into());
    }
    Ok(total)
}

/// Make the songs CD tracks in `dir` (`01.wav`… or `01.pcm`…).  `progress(k, fraction)`
/// follows song k.  A failure names the song.
pub fn prepare(
    songs: &[Song],
    gap: Gap,
    layout: Layout,
    dir: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(usize, f32),
) -> Result<Vec<Track>, (usize, String)> {
    if songs.is_empty() {
        return Err((0, NO_SONGS.into()));
    }
    if songs.len() > MAX_TRACKS {
        return Err((MAX_TRACKS, TOO_MANY.into()));
    }
    let mut tracks = vec![];
    let mut carry: Vec<u8> = vec![];
    for (k, song) in songs.iter().enumerate() {
        let last = k + 1 == songs.len();
        let file = dir.join(format!("{:02}.{}", k + 1, if layout.header { "wav" } else { "pcm" }));
        let made = (|| -> Result<u32, String> {
            let io = |e: std::io::Error| format!("The track could not be written: {e}.");
            let mut f = File::create(&file).map_err(io)?;
            if layout.header {
                f.write_all(&[0u8; HEADER_BYTES as usize]).map_err(io)?;
            }
            let mut w = SectorWriter { out: BufWriter::new(f), pending: vec![], sectors: 0 };
            w.write(&carry).map_err(io)?;
            carry.clear();
            let expected = (song.seconds.max(0.1) * 176_400.0) as f64;
            let mut got: u64 = 0;
            let mut shown = 0.0f32;
            decode(song, stop, &mut |chunk| {
                got += chunk.len() as u64;
                let p = (got as f64 / expected).min(1.0) as f32;
                if p - shown >= 0.02 {
                    shown = p;
                    progress(k, p);
                }
                w.write(chunk).map_err(io)
            })?;
            // without gaps the last part sector goes on into the next track, unless this
            // track would be shorter than 4 seconds
            if gap == Gap::None && !last && w.sectors >= MIN_SECTORS as u64 {
                carry = std::mem::take(&mut w.pending);
            } else {
                w.pad().map_err(io)?;
            }
            if w.sectors < MIN_SECTORS as u64 {
                w.silence(MIN_SECTORS as u64 - w.sectors).map_err(io)?;
            }
            if gap == Gap::TwoSeconds && layout.silence_in_data && !last {
                w.silence(GAP_SECTORS as u64).map_err(io)?;
            }
            let sectors = w.sectors;
            let mut f = w.out.into_inner().map_err(|e| io(e.into_error()))?;
            if layout.header {
                f.seek(SeekFrom::Start(0)).map_err(io)?;
                f.write_all(&cdrip::wav_header(sectors * cdrip::SECTOR_SAMPLES as u64)).map_err(io)?;
            }
            f.sync_all().map_err(io)?;
            Ok(sectors as u32)
        })();
        match made {
            Ok(sectors) => {
                progress(k, 1.0);
                tracks.push(Track { file, sectors });
            }
            Err(e) => return Err((k, e)),
        }
    }
    Ok(tracks)
}

// --------------------------------------------------------------- writing ---

/// Write the tracks to the disc in `d`.  `progress` gets the part done, or None while the
/// writer does not say.  Writing cannot be stopped once it has started (the disc would be
/// lost); `stop` is only looked at before.
pub fn burn(
    d: &Drive,
    tracks: &[Track],
    gap: Gap,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(Option<f32>),
) -> Result<(), String> {
    if tracks.is_empty() {
        return Err(NO_SONGS.into());
    }
    if tracks.len() > MAX_TRACKS {
        return Err(TOO_MANY.into());
    }
    if stop.load(Ordering::Relaxed) {
        return Err(STOPPED.into());
    }
    let res = match writer()? {
        Writer::Sim(dir) => sim_burn(&dir, tracks, gap, progress),
        Writer::Tool(t) => tool_burn(&t, d, tracks, gap, progress),
        Writer::System => sys::burn(d, tracks, gap, progress),
    };
    match &res {
        Ok(()) => crate::applog::info("cdburn", &format!("{} tracks written to {}", tracks.len(), d.label())),
        Err(e) => crate::applog::error("cdburn", &format!("writing to {} failed: {e}", d.label())),
    };
    res
}

/// "The disc could not be written: …" with the writer's last words.
fn write_failed(why: &str) -> String {
    let why = why.trim();
    if why.is_empty() {
        "The disc could not be written.".into()
    } else if why.ends_with(['.', '!', '?']) {
        format!("The disc could not be written: {why}")
    } else {
        format!("The disc could not be written: {why}.")
    }
}

// --- the simulated drive (tests)

fn sim_media(dir: &Path) -> Result<Media, String> {
    if let Ok(text) = std::fs::read_to_string(dir.join("blank.txt")) {
        return Ok(Media::Recordable(text.trim().parse().ok()));
    }
    if dir.join("disc.toc").exists() {
        return Ok(Media::NotBlank);
    }
    Err(NO_DISC.into())
}

fn sim_burn(dir: &Path, tracks: &[Track], gap: Gap, progress: &mut dyn FnMut(Option<f32>)) -> Result<(), String> {
    let capacity = match sim_media(dir)? {
        Media::Recordable(c) => c.unwrap_or(CD_80),
        _ => return Err(NOT_BLANK.into()),
    };
    let layout = Layout { header: true, silence_in_data: true };
    if disc_sectors(tracks, gap, layout) > capacity {
        return Err(TOO_LONG.into());
    }
    let mut pcm = BufWriter::new(File::create(dir.join("disc.pcm")).map_err(|e| write_failed(&e.to_string()))?);
    let mut toc = vec![];
    let mut at = 0u32;
    let total: u64 = tracks.iter().map(|t| t.sectors as u64).sum();
    let mut done = 0u64;
    for (k, t) in tracks.iter().enumerate() {
        toc.push(TocTrack { number: k as u32 + 1, start: at, audio: true });
        let mut f = File::open(&t.file).map_err(|e| write_failed(&e.to_string()))?;
        let skip = if t.file.extension().is_some_and(|e| e == "wav") { HEADER_BYTES } else { 0 };
        f.seek(SeekFrom::Start(skip)).map_err(|e| write_failed(&e.to_string()))?;
        std::io::copy(&mut f, &mut pcm).map_err(|e| write_failed(&e.to_string()))?;
        at += t.sectors;
        done += t.sectors as u64;
        progress(Some(done as f32 / total.max(1) as f32));
    }
    pcm.flush().map_err(|e| write_failed(&e.to_string()))?;
    let toc = Toc::new(toc, at).map_err(|e| write_failed(&e))?;
    std::fs::write(dir.join("disc.toc"), toc.to_cdtoc()).map_err(|e| write_failed(&e.to_string()))?;
    let _ = std::fs::remove_file(dir.join("blank.txt"));
    Ok(())
}

// --- wodim, cdrecord, cdrskin

/// The sectors an `-atip` answer says the disc holds ("ATIP start of lead out: 359849").
pub fn parse_atip(text: &str) -> Option<u32> {
    let i = text.find("start of lead out:")?;
    let rest = text[i + "start of lead out:".len()..].trim_start();
    let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    n.parse().ok()
}

/// The arguments that write `files` to `dev` (disc-at-once; without gaps the tracks have no
/// pregap, with gaps the silence at their ends becomes the next one's pregap).
pub fn tool_args(dev: &str, files: &[PathBuf], gap: Gap) -> Vec<String> {
    let mut a: Vec<String> = ["-v", &format!("dev={dev}"), "gracetime=2", "-dao", "-eject"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if gap == Gap::None {
        a.push("defpregap=0".into());
    }
    a.push("-audio".into());
    a.push("-pad".into());
    a.extend(files.iter().map(|f| f.to_string_lossy().into_owned()));
    a
}

/// The part written from a line of the program's progress ("Track 02:   12 of   45 MB
/// written"), given each track's sectors; "Fixating" is the end.
pub fn tool_progress(line: &str, sectors: &[u32]) -> Option<f32> {
    let line = line.trim();
    if line.starts_with("Fixating") {
        return Some(1.0);
    }
    let rest = line.strip_prefix("Track ")?;
    let (num, rest) = rest.split_once(':')?;
    let k: usize = num.trim().parse().ok()?;
    let mut words = rest.split_whitespace();
    let done: f64 = words.next()?.parse().ok()?;
    let total: f64 = match (words.next()?, words.next()?) {
        ("of", t) => t.parse().ok()?,
        _ => return None,
    };
    if k == 0 || k > sectors.len() || total <= 0.0 {
        return None;
    }
    let all: f64 = sectors.iter().map(|s| *s as f64).sum::<f64>().max(1.0);
    let before: f64 = sectors[..k - 1].iter().map(|s| *s as f64).sum();
    let part = (done / total).clamp(0.0, 1.0) * sectors[k - 1] as f64;
    Some(((before + part) / all).min(0.99) as f32)
}

fn last_words(text: &str) -> String {
    text.split(['\n', '\r'])
        .map(str::trim)
        .rev()
        .find(|l| !l.is_empty() && !l.starts_with("Track ") && !l.contains("MB written"))
        .unwrap_or("")
        .to_string()
}

fn tool_media(tool: &Path, d: &Drive) -> Result<Media, String> {
    let out = probe::command(tool)
        .args([format!("dev={}", d.path), "-atip".into()])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{} could not be started: {e}.", tool.display()))?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if let Some(n) = parse_atip(&text) {
        return Ok(Media::Recordable(Some(n)));
    }
    if text.contains("No disk") || text.contains("No medium") || text.contains("medium not present") {
        return Err(NO_DISC.into());
    }
    if out.status.success() {
        Ok(Media::NotRecordable)
    } else {
        Err(write_failed(&last_words(&text)))
    }
}

fn tool_burn(tool: &Path, d: &Drive, tracks: &[Track], gap: Gap, progress: &mut dyn FnMut(Option<f32>)) -> Result<(), String> {
    let files: Vec<PathBuf> = tracks.iter().map(|t| t.file.clone()).collect();
    let sectors: Vec<u32> = tracks.iter().map(|t| t.sectors).collect();
    let mut child = probe::command(tool)
        .args(tool_args(&d.path, &files, gap))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} could not be started: {e}.", tool.display()))?;
    // (from stderr, line)
    let (tx, rx) = std::sync::mpsc::channel::<(bool, String)>();
    let mut readers = vec![];
    let streams = [
        child.stdout.take().map(|s| (false, Box::new(s) as Box<dyn Read + Send>)),
        child.stderr.take().map(|s| (true, Box::new(s) as Box<dyn Read + Send>)),
    ];
    for (is_err, stream) in streams.into_iter().flatten() {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            let mut line = Vec::new();
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        for &b in &buf[..n] {
                            if b == b'\n' || b == b'\r' {
                                if !line.is_empty() {
                                    let _ = tx.send((is_err, String::from_utf8_lossy(&line).into_owned()));
                                    line.clear();
                                }
                            } else {
                                line.push(b);
                            }
                        }
                    }
                }
            }
            if !line.is_empty() {
                let _ = tx.send((is_err, String::from_utf8_lossy(&line).into_owned()));
            }
        }));
    }
    drop(tx);
    let mut log = String::new();
    let mut errors = String::new();
    progress(None);
    for (is_err, line) in rx {
        if let Some(p) = tool_progress(&line, &sectors) {
            progress(Some(p));
        } else {
            log.push_str(&line);
            log.push('\n');
            if is_err {
                errors.push_str(&line);
                errors.push('\n');
            }
        }
    }
    for r in readers {
        let _ = r.join();
    }
    let status = child.wait().map_err(|e| write_failed(&e.to_string()))?;
    if status.success() {
        progress(Some(1.0));
        Ok(())
    } else {
        crate::applog::error("cdburn", &format!("{} failed:\n{log}", tool.display()));
        if log.contains("No disk") || log.contains("No medium") {
            return Err(NO_DISC.into());
        }
        let why = last_words(&errors);
        Err(write_failed(if why.is_empty() { last_words(&log) } else { why }.as_str()))
    }
}

// ------------------------------------------------------------ the systems ---

#[cfg(windows)]
mod sys {
    //! IMAPI2, the system's CD writer: `IDiscMaster2` lists the writers, a track-at-once
    //! format writes each track with the standard 2-second gaps, and a raw (disc-at-once)
    //! image from `IRawCDImageCreator` writes them without gaps.
    use super::*;
    use windows::core::{BSTR, HSTRING};
    use windows::Win32::Foundation::{VARIANT_BOOL, VARIANT_FALSE, VARIANT_TRUE};
    use windows::Win32::Storage::Imapi::*;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IStream, CLSCTX_ALL, COINIT_MULTITHREADED, SAFEARRAY,
        STGM_READ, STGM_SHARE_DENY_WRITE,
    };
    use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
    use windows::Win32::System::Variant::{VariantClear, VariantToInt32, VariantToStringAlloc, VARIANT};
    use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

    const CLIENT: &str = "UniversalMusicPlayer";

    /// COM for this thread, for as long as it lives.
    struct Com(bool);

    impl Com {
        fn new() -> Com {
            Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn err(e: windows::core::Error) -> String {
        let m = e.message().trim().trim_end_matches('.').to_string();
        if m.is_empty() {
            format!("error {:#010x}", e.code().0 as u32)
        } else {
            m
        }
    }

    /// The VARIANTs of a SAFEARRAY, each turned into a value; the array is destroyed.
    unsafe fn each<T>(psa: *mut SAFEARRAY, f: impl Fn(&VARIANT) -> Option<T>) -> Vec<T> {
        let mut out = vec![];
        if psa.is_null() {
            return out;
        }
        unsafe {
            if let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(psa, 1), SafeArrayGetUBound(psa, 1)) {
                for i in lo..=hi {
                    let mut v = VARIANT::default();
                    if SafeArrayGetElement(psa, &i, &mut v as *mut VARIANT as *mut core::ffi::c_void).is_ok() {
                        if let Some(x) = f(&v) {
                            out.push(x);
                        }
                        let _ = VariantClear(&mut v);
                    }
                }
            }
            let _ = SafeArrayDestroy(psa);
        }
        out
    }

    fn string_of(v: &VARIANT) -> Option<String> {
        unsafe {
            let p = VariantToStringAlloc(v).ok()?;
            let s = p.to_string().ok();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
            s
        }
    }

    fn recorders() -> Result<Vec<(IDiscRecorder2, Drive)>, String> {
        unsafe {
            let master: IDiscMaster2 = CoCreateInstance(&MsftDiscMaster2, None, CLSCTX_ALL).map_err(err)?;
            let n = master.Count().map_err(err)?;
            let mut out = vec![];
            for i in 0..n {
                let Ok(id) = master.get_Item(i) else { continue };
                let Ok(rec) = CoCreateInstance::<_, IDiscRecorder2>(&MsftDiscRecorder2, None, CLSCTX_ALL) else { continue };
                if rec.InitializeDiscRecorder(&id).is_err() {
                    continue;
                }
                let vendor = rec.VendorId().map(|b| b.to_string()).unwrap_or_default();
                let model = rec.ProductId().map(|b| b.to_string()).unwrap_or_default();
                let paths = rec.VolumePathNames().map(|p| each(p, string_of)).unwrap_or_default();
                let path = paths
                    .first()
                    .map(|p| p.trim_end_matches('\\').to_string())
                    .unwrap_or_else(|| id.to_string());
                out.push((rec, Drive { path, vendor: vendor.trim().into(), model: model.trim().into() }));
            }
            Ok(out)
        }
    }

    pub fn burners() -> Vec<Drive> {
        let _com = Com::new();
        recorders().map(|r| r.into_iter().map(|(_, d)| d).collect()).unwrap_or_default()
    }

    fn recorder(d: &Drive) -> Result<IDiscRecorder2, String> {
        recorders()?.into_iter().find(|(_, x)| x.path == d.path).map(|(r, _)| r).ok_or_else(|| NO_BURNER.to_string())
    }

    fn tao(rec: &IDiscRecorder2) -> Result<IDiscFormat2TrackAtOnce, String> {
        unsafe {
            let f: IDiscFormat2TrackAtOnce =
                CoCreateInstance(&MsftDiscFormat2TrackAtOnce, None, CLSCTX_ALL).map_err(err)?;
            if !f.IsRecorderSupported(rec).map_err(err)?.as_bool() {
                return Err(NO_BURNER.into());
            }
            f.SetRecorder(rec).map_err(err)?;
            f.SetClientName(&BSTR::from(CLIENT)).map_err(err)?;
            Ok(f)
        }
    }

    pub fn media(d: &Drive) -> Result<Media, String> {
        let _com = Com::new();
        let rec = recorder(d)?;
        let f = tao(&rec)?;
        unsafe {
            let kind = f.CurrentPhysicalMediaType().map_err(|_| NO_DISC.to_string())?;
            if kind == IMAPI_MEDIA_TYPE_UNKNOWN {
                return Err(NO_DISC.into());
            }
            if kind != IMAPI_MEDIA_TYPE_CDR && kind != IMAPI_MEDIA_TYPE_CDRW {
                return Ok(Media::NotRecordable);
            }
            if !f.IsCurrentMediaSupported(&rec).map(|b| b.as_bool()).unwrap_or(false) {
                return Ok(Media::NotBlank);
            }
            Ok(Media::Recordable(None))
        }
    }

    fn stream(t: &Track) -> Result<IStream, String> {
        unsafe {
            SHCreateStreamOnFileEx(
                &HSTRING::from(t.file.as_os_str()),
                (STGM_READ.0 | STGM_SHARE_DENY_WRITE.0) as u32,
                0x80, // FILE_ATTRIBUTE_NORMAL
                false,
                None::<&IStream>,
            )
            .map_err(|e| write_failed(&err(e)))
        }
    }

    pub fn burn(d: &Drive, tracks: &[Track], gap: Gap, progress: &mut dyn FnMut(Option<f32>)) -> Result<(), String> {
        let _com = Com::new();
        let rec = recorder(d)?;
        if gap == Gap::TwoSeconds || tracks.len() < 2 {
            track_at_once(&rec, tracks, gap, progress)
        } else {
            disc_at_once(&rec, tracks, progress)
        }?;
        unsafe {
            let _ = rec.EjectMedia();
        }
        Ok(())
    }

    fn track_at_once(
        rec: &IDiscRecorder2,
        tracks: &[Track],
        gap: Gap,
        progress: &mut dyn FnMut(Option<f32>),
    ) -> Result<(), String> {
        let f = tao(rec)?;
        unsafe {
            if !f.IsCurrentMediaSupported(rec).map(|b| b.as_bool()).unwrap_or(false) {
                return Err(NOT_BLANK.into());
            }
            f.PrepareMedia().map_err(|e| write_failed(&err(e)))?;
            let need = disc_sectors(tracks, gap, layout()) as i64;
            if let Ok(free) = f.FreeSectorsOnMedia() {
                if (free as i64) < need {
                    let _ = f.ReleaseMedia();
                    return Err(TOO_LONG.into());
                }
            }
            let total: f64 = tracks.iter().map(|t| t.sectors as f64).sum::<f64>().max(1.0);
            let mut done = 0.0;
            for t in tracks {
                progress(Some((done / total) as f32));
                let s = match stream(t) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = f.ReleaseMedia();
                        return Err(e);
                    }
                };
                if let Err(e) = f.AddAudioTrack(&s) {
                    let _ = f.ReleaseMedia();
                    return Err(write_failed(&err(e)));
                }
                done += t.sectors as f64;
            }
            progress(None);
            f.ReleaseMedia().map_err(|e| write_failed(&err(e)))?;
        }
        Ok(())
    }

    /// A raw image of the tracks; whether the image put silence between them.  IMAPI2's
    /// documentation contradicts itself on which value of DisableGaplessAudio leaves the gaps
    /// out, so the image is checked: the second track starts right after the first, or 150
    /// sectors later.
    fn image(
        tracks: &[Track],
        kind: IMAPI_FORMAT2_RAW_CD_DATA_SECTOR_TYPE,
        disable: VARIANT_BOOL,
    ) -> Result<(IRawCDImageCreator, bool), String> {
        unsafe {
            let img: IRawCDImageCreator = CoCreateInstance(&MsftRawCDImageCreator, None, CLSCTX_ALL).map_err(err)?;
            img.SetResultingImageType(kind).map_err(err)?;
            img.SetDisableGaplessAudio(disable).map_err(err)?;
            let mut idx = vec![];
            for t in tracks {
                idx.push(img.AddTrack(IMAPI_CD_SECTOR_AUDIO, &stream(t)?).map_err(|e| write_failed(&err(e)))?);
            }
            let a = img.get_TrackInfo(idx[0]).map_err(err)?;
            let b = img.get_TrackInfo(idx[1]).map_err(err)?;
            let end = a.StartingLba().map_err(err)? + a.SectorCount().map_err(err)?;
            let gaps = b.StartingLba().map_err(err)? >= end + GAP_SECTORS as i32;
            Ok((img, gaps))
        }
    }

    fn disc_at_once(rec: &IDiscRecorder2, tracks: &[Track], progress: &mut dyn FnMut(Option<f32>)) -> Result<(), String> {
        unsafe {
            let f: IDiscFormat2RawCD = CoCreateInstance(&MsftDiscFormat2RawCD, None, CLSCTX_ALL).map_err(err)?;
            if !f.IsRecorderSupported(rec).map(|b| b.as_bool()).unwrap_or(false) {
                return Err(NO_GAPLESS.into());
            }
            f.SetRecorder(rec).map_err(err)?;
            f.SetClientName(&BSTR::from(CLIENT)).map_err(err)?;
            if !f.IsCurrentMediaSupported(rec).map(|b| b.as_bool()).unwrap_or(false) {
                return Err(NOT_BLANK.into());
            }
            let kinds = f.SupportedSectorTypes().map(|p| each(p, |v| VariantToInt32(v).ok())).unwrap_or_default();
            let kind = if kinds.contains(&IMAPI_FORMAT2_RAW_CD_SUBCODE_IS_RAW.0) {
                IMAPI_FORMAT2_RAW_CD_SUBCODE_IS_RAW
            } else if kinds.contains(&IMAPI_FORMAT2_RAW_CD_SUBCODE_PQ_ONLY.0) {
                IMAPI_FORMAT2_RAW_CD_SUBCODE_PQ_ONLY
            } else {
                return Err(NO_GAPLESS.into());
            };
            f.SetRequestedSectorType(kind).map_err(|_| NO_GAPLESS.to_string())?;
            let (mut img, gaps) = image(tracks, kind, VARIANT_TRUE)?;
            if gaps {
                let (other, still) = image(tracks, kind, VARIANT_FALSE)?;
                if still {
                    return Err(NO_GAPLESS.into());
                }
                img = other;
            }
            f.PrepareMedia().map_err(|e| write_failed(&err(e)))?;
            if let (Ok(end), Ok(limit)) = (img.StartOfLeadout(), f.LastPossibleStartOfLeadout()) {
                if end > limit {
                    let _ = f.ReleaseMedia();
                    return Err(TOO_LONG.into());
                }
            }
            let data = match img.CreateResultImage() {
                Ok(d) => d,
                Err(e) => {
                    let _ = f.ReleaseMedia();
                    return Err(write_failed(&err(e)));
                }
            };
            progress(None);
            if let Err(e) = f.WriteMedia(&data) {
                let _ = f.ReleaseMedia();
                return Err(write_failed(&err(e)));
            }
            f.ReleaseMedia().map_err(|e| write_failed(&err(e)))?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod sys {
    //! `drutil burn -audio`: the system writes every audio file of a folder as a track, in
    //! the order of their names, with its standard gaps, on the drive it chooses.
    use super::*;

    pub fn burners() -> Vec<Drive> {
        vec![Drive { path: String::new(), vendor: String::new(), model: MAC_DRIVE.into() }]
    }

    pub fn media(_d: &Drive) -> Result<Media, String> {
        Ok(Media::Unknown)
    }

    /// "45%" in drutil's progress.
    fn percent(line: &str) -> Option<f32> {
        let i = line.rfind('%')?;
        let digits: String = line[..i].chars().rev().take_while(|c| c.is_ascii_digit()).collect();
        let n: f32 = digits.chars().rev().collect::<String>().parse().ok()?;
        Some((n / 100.0).clamp(0.0, 1.0))
    }

    pub fn burn(_d: &Drive, tracks: &[Track], _gap: Gap, progress: &mut dyn FnMut(Option<f32>)) -> Result<(), String> {
        let dir = tracks[0].file.parent().ok_or_else(|| write_failed(""))?;
        let mut child = probe::command("/usr/bin/drutil")
            .args(["burn", "-audio", "-noverify"])
            .arg(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("drutil could not be started: {e}."))?;
        let mut err = child.stderr.take();
        let errors = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(e) = err.as_mut() {
                let _ = e.read_to_string(&mut s);
            }
            s
        });
        let mut out = child.stdout.take().expect("piped");
        let mut buf = [0u8; 1024];
        let mut text = String::new();
        progress(None);
        loop {
            match out.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let s = String::from_utf8_lossy(&buf[..n]);
                    for part in s.split(['\r', '\n']) {
                        if let Some(p) = percent(part) {
                            progress(Some(p.min(0.99)));
                        }
                    }
                    text.push_str(&s);
                }
            }
        }
        let status = child.wait().map_err(|e| write_failed(&e.to_string()))?;
        let errors = errors.join().unwrap_or_default();
        if status.success() {
            Ok(())
        } else {
            crate::applog::error("cdburn", &format!("drutil failed:\n{text}\n{errors}"));
            Err(write_failed(&last_words(&format!("{text}\n{errors}"))))
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod sys {
    //! Linux and other systems write through wodim, cdrecord or cdrskin (`tool_burn()`); the
    //! drives are the ripper's.
    use super::*;

    pub fn burners() -> Vec<Drive> {
        cdrip::drives()
    }

    pub fn media(_d: &Drive) -> Result<Media, String> {
        Err(NO_TOOL.into())
    }

    pub fn burn(_d: &Drive, _tracks: &[Track], _gap: Gap, _progress: &mut dyn FnMut(Option<f32>)) -> Result<(), String> {
        Err(NO_TOOL.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_and_progress() {
        let song = |s: f64| Song { seconds: s, ..Default::default() };
        // 2 s songs still take 4 s; 2-second gaps between three songs
        assert_eq!(estimate(&[song(2.0), song(60.0), song(10.0)], Gap::None), 300 + 4500 + 750);
        assert_eq!(estimate(&[song(2.0), song(60.0), song(10.0)], Gap::TwoSeconds), 300 + 4500 + 750 + 300);
        assert_eq!(length_text(CD_80 + LEAD_IN), "80:00");
        assert_eq!(check(&[], Gap::None, CD_80), Some(NO_SONGS));
        assert_eq!(check(&[song(81.0 * 60.0)], Gap::None, CD_80), Some(TOO_LONG));
        assert_eq!(check(&vec![song(5.0); 100], Gap::None, CD_80), Some(TOO_MANY));
        assert_eq!(check(&[song(79.0 * 60.0)], Gap::None, CD_80), None);
        assert_eq!(parse_atip("  ATIP start of lead in:  -11634 (97:26/66)\n  ATIP start of lead out: 359849 (79:59/74)\n"), Some(359849));
        assert_eq!(parse_atip("wodim: No disk / Wrong disk!"), None);
        let s = [100, 300];
        assert_eq!(tool_progress("Track 01:    0 of    0 MB written.", &s), None);
        assert!((tool_progress("Track 02:   10 of   20 MB written (fifo 100%) [buf  99%]  16.4x.", &s).unwrap() - 0.625).abs() < 1e-6);
        assert_eq!(tool_progress("Fixating...", &s), Some(1.0));
        assert_eq!(tool_progress("Starting new track at sector: 0", &s), None);
        let files = [PathBuf::from("/t/01.wav"), PathBuf::from("/t/02.wav")];
        assert_eq!(
            tool_args("/dev/sr0", &files, Gap::None),
            ["-v", "dev=/dev/sr0", "gracetime=2", "-dao", "-eject", "defpregap=0", "-audio", "-pad", "/t/01.wav", "/t/02.wav"]
        );
        assert!(!tool_args("/dev/sr0", &files, Gap::TwoSeconds).iter().any(|a| a.starts_with("defpregap")));
        assert_eq!(cd_filter(true), "aresample=44100:resampler=soxr:precision=28:osf=s16:dither_method=triangular");
    }

    #[test]
    fn sector_writer_keeps_the_rest() {
        let mut w = SectorWriter { out: Vec::new(), pending: vec![], sectors: 0 };
        w.write(&vec![1u8; 1000]).unwrap();
        w.write(&vec![2u8; 3000]).unwrap();
        assert_eq!((w.sectors, w.out.len(), w.pending.len()), (1, SECTOR_BYTES, 4000 - SECTOR_BYTES));
        w.pad().unwrap();
        w.silence(2).unwrap();
        assert_eq!((w.sectors, w.out.len()), (4, 4 * SECTOR_BYTES));
        assert_eq!(&w.out[SECTOR_BYTES..SECTOR_BYTES + 1648], &vec![2u8; 1648][..]);
        assert!(w.out[SECTOR_BYTES + 1648..].iter().all(|b| *b == 0));
    }
}
