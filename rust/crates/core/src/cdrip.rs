//! Ripping audio CDs (2.26, issue #13 item 3, `docs/player-spec.md` "### 3. Ripping audio
//! CDs…"): the disc is read on each system, looked up on MusicBrainz by its disc id, each
//! track is checked with AccurateRip, and the tracks are written through the converter of
//! 2.19 (`convert::convert_one`) with their tags and the cover.
//!
//! * The table of contents (`Toc`): the tracks' first sectors (LBA, sector 0 = the first
//!   after the 2-second lead-in) and the lead-out; data tracks are kept so that the disc ids
//!   come out as other programs compute them.  On a CD-Extra disc (data in a second session
//!   after the audio) the audio ends 11,400 sectors before the data starts.
//! * Disc ids: MusicBrainz's (as libdiscid computes it: SHA-1 of the first and last track
//!   numbers, the lead-out and 99 track offsets, base64 with `._-`), its `toc` parameter for
//!   the fuzzy lookup, the FreeDB/CDDB id and AccurateRip's three ids
//!   (`004-0002189a-00087f33-1f02e004`) with the address of its checksum file.
//! * AccurateRip: the checksum file lists, per pressing of the disc, a checksum and a
//!   confidence (how many people got it) for each track; `ArSum` computes a rip's v1 and v2
//!   checksums (the first track leaves out its first 2,939 samples and the last its last 2,940,
//!   which drives cannot all read), and `check()` compares.  Drives read a few samples early
//!   or late; `parse_offsets()` reads AccurateRip's list of drives and their read offsets, and
//!   the ripper shifts by that offset (samples beyond the disc are silence).
//! * Reading: `Disc` is a drive with a disc.  Linux asks the kernel's CD-ROM driver
//!   (`/dev/sr*`: CDROMREADTOCENTRY, CDROMREADAUDIO), Windows the CD-ROM class driver
//!   (`\\.\D:`: IOCTL_CDROM_READ_TOC, IOCTL_CDROM_RAW_READ), macOS reads the disc that the
//!   system mounts in /Volumes (its `.TOC.plist` and one AIFF file per track).  A part that
//!   cannot be read is tried again `RETRIES` times, then sector by sector; a sector that still
//!   fails becomes silence and is counted.  `$REALHIRES_CD_SIM` points at a simulated disc
//!   (a folder with `disc.toc`, `disc.pcm`, `drive.txt` and optionally `bad.txt`): neither the
//!   machine that built this nor CI has a drive.
//!
//! AccurateRip (accuraterip.com, run by Illustrate) is asked once per disc for its checksum
//! file and at most once a month for its list of drives (kept in the data folder), one
//! request at a time, with the app's User-Agent; only the disc's ids go out, never a path.
//! `$REALHIRES_ACCURATERIP` points tests at a fake server.  Written for Universal Music Player
//! from the published descriptions of these formats; it contains no code of other rippers.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::convert::{self, Encoder};
use crate::lyrics::{self, TransportError};
use crate::musicbrainz::{self, MbError, MusicBrainzClient, ReleaseDetail};
use crate::tagedit::{self, Changes};

/// Bytes of one CD-DA sector: 588 stereo samples of 16 bits.
pub const SECTOR_BYTES: usize = 2352;
pub const SECTOR_SAMPLES: u32 = 588;
/// The lead-in before sector 0 (2 seconds).
pub const LEAD_IN: u32 = 150;
/// Sectors between the audio and the data session of a CD-Extra disc.
pub const EXTRA_GAP: u32 = 11_400;
/// Sectors asked of the drive at a time (Linux takes at most 75, Windows about 27).
pub const CHUNK: u32 = 20;
/// Times a part that could not be read is tried again.
pub const RETRIES: u32 = 5;
/// Read offsets beyond this many samples are refused (AccurateRip's list stays well within).
pub const MAX_OFFSET: i32 = 5880;
/// Samples AccurateRip leaves out at the start of the first track and the end of the last.
pub const AR_SKIP: u32 = 5 * SECTOR_SAMPLES;
pub const SIM_ENV: &str = "REALHIRES_CD_SIM";
pub const AR_SERVER_ENV: &str = "REALHIRES_ACCURATERIP";
pub const AR_DEFAULT_SERVER: &str = "https://www.accuraterip.com";
/// AccurateRip's files are small; anything larger is not taken.
pub const AR_MAX_BYTES: usize = 4 << 20;
pub const AR_TIMEOUT_S: f64 = 20.0;
/// The list of drives is downloaded again after this many days.
pub const OFFSETS_MAX_AGE_DAYS: u64 = 30;
pub const OFFSETS_FILE: &str = "accuraterip-drives.bin";

pub const NO_DRIVE: &str = "No CD or DVD drive was found.";
pub const NO_DISC: &str = "There is no disc in the drive.";
pub const NOT_READY: &str = "The drive is not ready yet. Wait a moment and read the disc again.";
pub const NO_AUDIO: &str = "The disc has no audio tracks.";
pub const UNSUPPORTED: &str = "Reading audio CDs is not available on this system.";
pub const BAD_TOC: &str = "The disc's table of contents could not be understood.";
pub const STOPPED: &str = "Stopped before the track was ripped.";
pub const AR_BUSY: &str = "AccurateRip is busy and asked to slow down. Try again in a few minutes.";

pub const DISC_CHANGED: &str = "The disc in the drive is not the one that was read. Read the disc again.";
pub const TAGS_NOT_WRITTEN: &str = "Ripped, but its tags could not all be written.";

pub const SENTENCES: [&str; 10] =
    [NO_DRIVE, NO_DISC, NOT_READY, NO_AUDIO, UNSUPPORTED, BAD_TOC, STOPPED, AR_BUSY, DISC_CHANGED, TAGS_NOT_WRITTEN];

pub const ABOUT_CREDIT: &str = "Rip checks: AccurateRip (accuraterip.com), by Illustrate.";

// ------------------------------------------------------------------- TOC ---

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TocTrack {
    pub number: u32,
    /// the first sector (LBA: 0 is the first sector after the lead-in)
    pub start: u32,
    pub audio: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toc {
    pub tracks: Vec<TocTrack>,
    /// the lead-out's sector (LBA)
    pub leadout: u32,
}

/// The sum of a number's decimal digits (CDDB).
fn digit_sum(mut n: u32) -> u32 {
    let mut s = 0;
    while n > 0 {
        s += n % 10;
        n /= 10;
    }
    s
}

impl Toc {
    /// A table of contents that makes sense: 1 to 99 tracks in order before the lead-out,
    /// at least one of them audio.
    pub fn new(tracks: Vec<TocTrack>, leadout: u32) -> Result<Toc, String> {
        let ok = !tracks.is_empty()
            && tracks.len() <= 99
            && tracks.iter().all(|t| (1..=99).contains(&t.number) && t.start < leadout)
            && tracks.windows(2).all(|w| w[0].start < w[1].start && w[0].number < w[1].number);
        if !ok {
            return Err(BAD_TOC.into());
        }
        if !tracks.iter().any(|t| t.audio) {
            return Err(NO_AUDIO.into());
        }
        Ok(Toc { tracks, leadout })
    }

    /// A CDTOC text (`4+96+2D2B+6256+B327+D84A`: the audio track count, the sectors with the
    /// lead-in in hex, the lead-out last; a data track after the audio comes before the
    /// lead-out, one before it is written first with an `X`).
    pub fn from_cdtoc(text: &str) -> Option<Toc> {
        let parts: Vec<&str> = text.trim().split('+').collect();
        let count = u32::from_str_radix(parts.first()?, 16).ok()? as usize;
        let rest = &parts[1..];
        let hex = |s: &str| u32::from_str_radix(s, 16).ok().filter(|v| *v >= LEAD_IN).map(|v| v - LEAD_IN);
        let mut tracks = vec![];
        let mut items: Vec<&str> = rest.to_vec();
        // a data track before the audio is written with an X (usually last)
        let data_first = items.iter().position(|s| s.starts_with(['X', 'x']));
        if let Some(i) = data_first {
            let d = items.remove(i);
            tracks.push(TocTrack { number: 1, start: hex(&d[1..])?, audio: false });
        }
        let leadout = hex(items.pop()?)?;
        if items.len() == count + 1 && data_first.is_none() {
            let d = items.pop()?;
            for (k, s) in items.iter().enumerate() {
                tracks.push(TocTrack { number: k as u32 + 1, start: hex(s)?, audio: true });
            }
            tracks.push(TocTrack { number: count as u32 + 1, start: hex(d)?, audio: false });
        } else if items.len() == count {
            let base = tracks.len() as u32;
            for (k, s) in items.iter().enumerate() {
                tracks.push(TocTrack { number: base + k as u32 + 1, start: hex(s)?, audio: true });
            }
        } else {
            return None;
        }
        Toc::new(tracks, leadout).ok()
    }

    pub fn to_cdtoc(&self) -> String {
        let mut out = vec![format!("{:X}", self.audio_count())];
        let data_first = self.tracks.first().filter(|t| !t.audio);
        for t in self.tracks.iter().skip(usize::from(data_first.is_some())) {
            out.push(format!("{:X}", t.start + LEAD_IN));
        }
        out.push(format!("{:X}", self.leadout + LEAD_IN));
        if let Some(d) = data_first {
            out.push(format!("X{:X}", d.start + LEAD_IN));
        }
        out.join("+")
    }

    /// The indexes (into `tracks`) of the audio tracks.
    pub fn audio_indexes(&self) -> Vec<usize> {
        (0..self.tracks.len()).filter(|i| self.tracks[*i].audio).collect()
    }

    pub fn audio_count(&self) -> usize {
        self.tracks.iter().filter(|t| t.audio).count()
    }

    fn last_audio(&self) -> usize {
        self.tracks.iter().rposition(|t| t.audio).unwrap_or(0)
    }

    /// The sector after the audio: the lead-out, or on a CD-Extra disc 11,400 sectors before
    /// the data session.
    pub fn audio_leadout(&self) -> u32 {
        let last = self.last_audio();
        match self.tracks.get(last + 1) {
            Some(d) => d.start.saturating_sub(EXTRA_GAP).max(self.tracks[last].start + 1),
            None => self.leadout,
        }
    }

    /// The sectors of the track at `i`: [first, end).
    pub fn span(&self, i: usize) -> (u32, u32) {
        let start = self.tracks[i].start;
        let end = match self.tracks.get(i + 1) {
            Some(n) if n.audio || !self.tracks[i].audio => n.start,
            _ if self.tracks[i].audio => self.audio_leadout(),
            _ => self.leadout,
        };
        (start, end.max(start))
    }

    /// The audio area: [the first audio sector, the audio lead-out).
    pub fn audio_area(&self) -> (u32, u32) {
        let first = self.tracks.iter().find(|t| t.audio).map_or(0, |t| t.start);
        (first, self.audio_leadout())
    }

    pub fn seconds(&self, i: usize) -> f64 {
        let (s, e) = self.span(i);
        (e - s) as f64 / 75.0
    }

    /// The first and last track numbers, the lead-out and the offsets MusicBrainz takes
    /// (as libdiscid: data tracks after the audio are left out and the audio lead-out used).
    fn musicbrainz_parts(&self) -> (u32, u32, u32, Vec<u32>) {
        let last = self.last_audio();
        let offsets = self.tracks[..=last].iter().map(|t| t.start + LEAD_IN).collect();
        (self.tracks[0].number, self.tracks[last].number, self.audio_leadout() + LEAD_IN, offsets)
    }

    /// The MusicBrainz disc id (28 characters).
    pub fn musicbrainz_id(&self) -> String {
        use sha1::{Digest, Sha1};
        let (first, last, leadout, offsets) = self.musicbrainz_parts();
        let mut text = format!("{first:02X}{last:02X}{leadout:08X}");
        for i in 0..99 {
            text.push_str(&format!("{:08X}", offsets.get(i).copied().unwrap_or(0)));
        }
        let digest = Sha1::digest(text.as_bytes());
        tagedit::b64encode(&digest).replace('+', ".").replace('/', "_").replace('=', "-")
    }

    /// The `toc` parameter of a MusicBrainz disc id lookup ("1+12+267257+150+…").
    pub fn musicbrainz_toc(&self) -> String {
        let (first, last, leadout, offsets) = self.musicbrainz_parts();
        let mut parts = vec![first.to_string(), last.to_string(), leadout.to_string()];
        parts.extend(offsets.iter().map(u32::to_string));
        parts.join("+")
    }

    /// The FreeDB/CDDB disc id.
    pub fn cddb_id(&self) -> u32 {
        let n: u32 = self.tracks.iter().map(|t| digit_sum((t.start + LEAD_IN) / 75)).sum();
        let len = (self.leadout + LEAD_IN) / 75 - (self.tracks[0].start + LEAD_IN) / 75;
        ((n % 255) << 24) | ((len & 0xFFFF) << 8) | (self.tracks.len() as u32 & 0xFF)
    }

    /// AccurateRip's ids of the disc.
    pub fn accuraterip(&self) -> ArId {
        let mut id1: u32 = 0;
        let mut id2: u32 = 0;
        let audio: Vec<&TocTrack> = self.tracks.iter().filter(|t| t.audio).collect();
        for (k, t) in audio.iter().enumerate() {
            id1 = id1.wrapping_add(t.start);
            id2 = id2.wrapping_add(t.start.max(1).wrapping_mul(k as u32 + 1));
        }
        id1 = id1.wrapping_add(self.leadout);
        id2 = id2.wrapping_add(self.leadout.max(1).wrapping_mul(audio.len() as u32 + 1));
        ArId { tracks: audio.len() as u8, id1, id2, cddb: self.cddb_id() }
    }
}

// ----------------------------------------------------------- AccurateRip ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArId {
    pub tracks: u8,
    pub id1: u32,
    pub id2: u32,
    pub cddb: u32,
}

impl ArId {
    /// "004-0002189a-00087f33-1f02e004"
    pub fn text(&self) -> String {
        format!("{:03}-{:08x}-{:08x}-{:08x}", self.tracks, self.id1, self.id2, self.cddb)
    }

    /// The 13 bytes each entry of the checksum file starts with.
    pub fn bytes(&self) -> [u8; 13] {
        let mut b = [0u8; 13];
        b[0] = self.tracks;
        b[1..5].copy_from_slice(&self.id1.to_le_bytes());
        b[5..9].copy_from_slice(&self.id2.to_le_bytes());
        b[9..13].copy_from_slice(&self.cddb.to_le_bytes());
        b
    }

    /// The checksum file's address on `server`.
    pub fn url(&self, server: &str) -> String {
        format!(
            "{}/accuraterip/{:x}/{:x}/{:x}/dBAR-{}.bin",
            server.trim_end_matches('/'),
            self.id1 & 0xF,
            (self.id1 >> 4) & 0xF,
            (self.id1 >> 8) & 0xF,
            self.text()
        )
    }
}

/// One checksum of a track in AccurateRip: the checksum and how many rips gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArEntry {
    pub crc: u32,
    pub confidence: u32,
}

/// The checksums of each audio track from AccurateRip's file (None when it holds no entry
/// for this disc).  The same checksum in several pressings adds up its confidence.
pub fn parse_checksums(bin: &[u8], id: &ArId) -> Option<Vec<Vec<ArEntry>>> {
    let n = id.tracks as usize;
    if n == 0 {
        return None;
    }
    let size = 13 + 9 * n;
    let head = id.bytes();
    let mut out: Vec<Vec<ArEntry>> = vec![vec![]; n];
    let mut any = false;
    for chunk in bin.chunks_exact(size) {
        if chunk[..13] != head {
            continue;
        }
        any = true;
        for (k, e) in chunk[13..].chunks_exact(9).enumerate() {
            let confidence = e[0] as u32;
            let crc = u32::from_le_bytes([e[1], e[2], e[3], e[4]]);
            if crc == 0 || confidence == 0 {
                continue;
            }
            match out[k].iter_mut().find(|x| x.crc == crc) {
                Some(x) => x.confidence += confidence,
                None => out[k].push(ArEntry { crc, confidence }),
            }
        }
    }
    any.then_some(out)
}

/// AccurateRip's v1 and v2 checksums of one track, fed with its samples in order (each
/// stereo sample as a little-endian u32: left in the low half).
#[derive(Clone, Debug)]
pub struct ArSum {
    mul: u32,
    from: u32,
    to: u32,
    lo: u32,
    hi: u32,
}

impl ArSum {
    /// `samples`: the track's length; `first`/`last`: whether it is the disc's first or last
    /// audio track.
    pub fn new(samples: u32, first: bool, last: bool) -> ArSum {
        let from = if first { AR_SKIP } else { 0 };
        let to = if last { samples.saturating_sub(AR_SKIP) } else { samples };
        ArSum { mul: 1, from, to, lo: 0, hi: 0 }
    }

    pub fn add(&mut self, samples: &[u32]) {
        for &s in samples {
            if self.mul >= self.from && self.mul <= self.to {
                let p = s as u64 * self.mul as u64;
                self.lo = self.lo.wrapping_add(p as u32);
                self.hi = self.hi.wrapping_add((p >> 32) as u32);
            }
            self.mul = self.mul.wrapping_add(1);
        }
    }

    pub fn add_bytes(&mut self, pcm: &[u8]) {
        let v: Vec<u32> = pcm.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        self.add(&v);
    }

    /// (v1, v2)
    pub fn finish(&self) -> (u32, u32) {
        (self.lo, self.lo.wrapping_add(self.hi))
    }
}

/// What AccurateRip says about a ripped track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArCheck {
    /// AccurateRip was not asked or could not be reached (the reason, "" when not asked)
    Unknown(String),
    /// the disc is not in AccurateRip's database
    NotInDatabase,
    /// the rip has a checksum of the database; `confidence` rips agree; `v2` which version
    Accurate { confidence: u32, v2: bool },
    /// the database knows the disc, but not this checksum; `best`: the largest confidence
    /// of the track's checksums there
    NotAccurate { best: u32 },
}

/// Compare a track's (v1, v2) with its entries in the database.  2.30 (issue #13 1bl): a
/// track the database has no checksum of (none, or only entries no rip agreed with) is not in
/// AccurateRip, rather than "not accurate".
pub fn check(sums: (u32, u32), entries: &[ArEntry]) -> ArCheck {
    if entries.iter().all(|e| e.confidence == 0) && !entries.iter().any(|e| e.crc == sums.0 || e.crc == sums.1) {
        return ArCheck::NotInDatabase;
    }
    if let Some(e) = entries.iter().find(|e| e.crc == sums.1) {
        return ArCheck::Accurate { confidence: e.confidence, v2: true };
    }
    if let Some(e) = entries.iter().find(|e| e.crc == sums.0) {
        return ArCheck::Accurate { confidence: e.confidence, v2: false };
    }
    ArCheck::NotAccurate { best: entries.iter().map(|e| e.confidence).max().unwrap_or(0) }
}

/// 2.30 (issue #13 1bl): the log's line for a track's check: its number, the read offset,
/// the rip's v1 and v2 checksums, every checksum AccurateRip has for the track with how many
/// rips agree, and the result.
pub fn check_log(k: usize, offset: i32, tracks: usize, sums: (u32, u32), entries: Option<&[ArEntry]>, c: &ArCheck) -> String {
    let edge = match (k == 0, k + 1 == tracks) {
        (true, true) => " (the only track: its first 2,939 and last 2,940 samples are left out)",
        (true, false) => " (the first track: its first 2,939 samples are left out)",
        (false, true) => " (the last track: its last 2,940 samples are left out)",
        _ => "",
    };
    let db = match entries {
        None => "no checksums of the disc".to_string(),
        Some([]) => "no checksum of this track".to_string(),
        Some(list) => list.iter().map(|e| format!("{:08X} ({})", e.crc, e.confidence)).collect::<Vec<_>>().join(", "),
    };
    let result = match c {
        ArCheck::Accurate { confidence, v2 } => format!("accurate, v{} matches ({confidence})", if *v2 { 2 } else { 1 }),
        ArCheck::NotAccurate { best } => format!("not accurate (the best checksum there has {best} rips)"),
        ArCheck::NotInDatabase => "not in AccurateRip".to_string(),
        ArCheck::Unknown(why) if why.is_empty() => "not checked".to_string(),
        ArCheck::Unknown(why) => format!("not checked: {why}"),
    };
    format!(
        "AccurateRip, track {}{edge}: read offset {offset:+}, rip v1 {:08X} v2 {:08X}; AccurateRip has {db}; {result}.",
        k + 1,
        sums.0,
        sums.1
    )
}

/// A sentence for a track's check.
pub fn check_text(c: &ArCheck) -> String {
    match c {
        ArCheck::Unknown(why) if why.is_empty() => String::new(),
        ArCheck::Unknown(why) => format!("Not checked with AccurateRip: {}", why),
        ArCheck::NotInDatabase => "AccurateRip does not know this disc yet, so it could not be checked.".into(),
        ArCheck::Accurate { confidence, .. } => format!("Accurately ripped: {confidence} other rips agree."),
        ArCheck::NotAccurate { best } => {
            format!("Not the same as AccurateRip's rips of this disc ({best} other rips agree with each other): read errors are likely.")
        }
    }
}

/// AccurateRip's list of drives and their read offsets (in samples): (vendor, model, offset).
pub fn parse_offsets(bin: &[u8]) -> Vec<(String, String, i32)> {
    let mut out = vec![];
    for block in bin.chunks_exact(69) {
        let offset = i16::from_le_bytes([block[0], block[1]]) as i32;
        let name: String = block[2..34].iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
        if !name.is_ascii() {
            continue;
        }
        let (vendor, model) = match name.strip_prefix("- ") {
            Some(m) => (String::new(), m.trim().to_string()),
            None => match name.split_once(" - ") {
                Some((v, m)) => (v.trim().to_string(), m.trim().to_string()),
                None => (name.trim().to_string(), String::new()),
            },
        };
        if !model.is_empty() && offset.abs() <= MAX_OFFSET {
            out.push((vendor, model, offset));
        }
    }
    out
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase()
}

/// The read offset of a drive in AccurateRip's list.
pub fn offset_of(list: &[(String, String, i32)], vendor: &str, model: &str) -> Option<i32> {
    let (v, m) = (squash(vendor), squash(model));
    if m.is_empty() {
        return None;
    }
    list.iter().find(|(lv, lm, _)| squash(lm) == m && (squash(lv) == v || lv.is_empty())).map(|x| x.2)
}

/// AccurateRip's address: `$REALHIRES_ACCURATERIP` (tests), else the real one.
pub fn ar_server() -> String {
    std::env::var(AR_SERVER_ENV)
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| AR_DEFAULT_SERVER.to_string())
}

static AR_GATE: Mutex<()> = Mutex::new(());

/// GET one of AccurateRip's files (None: HTTP 404).
fn ar_get(url: &str) -> Result<Option<Vec<u8>>, String> {
    let _one = AR_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let ua = musicbrainz::user_agent();
    let headers = [("User-Agent", ua.as_str())];
    let host = {
        let n = lyrics::netloc(url);
        if n.is_empty() { url.to_string() } else { n.to_string() }
    };
    let mut transport = lyrics::http_transport_limited(AR_MAX_BYTES as u64 + 1);
    let (status, _, body) = match transport(url, &headers, AR_TIMEOUT_S) {
        Ok(a) => a,
        Err(TransportError::Invalid(e)) => return Err(format!("The address {} is not valid: {e}.", lyrics::repr(url))),
        Err(TransportError::Certificate(e)) => {
            return Err(format!("Could not connect to {host} securely: the certificate of the server could not be verified ({e})."))
        }
        Err(TransportError::Network(e)) => return Err(format!("Could not reach {host}: {e}.")),
    };
    match status {
        200 if body.len() <= AR_MAX_BYTES => Ok(Some(body)),
        200 => Err(format!("{host} sent more than was expected.")),
        404 => Ok(None),
        429 | 503 => Err(AR_BUSY.into()),
        _ => Err(format!("{host} could not send the checksums (HTTP {status}).")),
    }
}

/// The disc's checksums in AccurateRip (Ok(None): it does not know the disc).
pub fn fetch_checksums(id: &ArId) -> Result<Option<Vec<Vec<ArEntry>>>, String> {
    let got = ar_get(&id.url(&ar_server()));
    if let Err(e) = &got {
        crate::applog::error("accuraterip", e);
    }
    Ok(got?.and_then(|bin| parse_checksums(&bin, id)))
}

/// The read offset of a drive from AccurateRip's list (downloaded at most once a month into
/// the data folder; a test server's list is never kept).  Ok(None): not in the list.
pub fn fetch_offset(vendor: &str, model: &str) -> Result<Option<i32>, String> {
    let testing = std::env::var(AR_SERVER_ENV).is_ok_and(|s| !s.trim().is_empty());
    let cache = crate::store::data_dir().join(OFFSETS_FILE);
    let fresh = !testing
        && std::fs::metadata(&cache)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() < OFFSETS_MAX_AGE_DAYS * 86_400);
    let bin = if fresh {
        std::fs::read(&cache).map_err(|e| e.to_string())?
    } else {
        let url = format!("{}/accuraterip/DriveOffsets.bin", ar_server());
        match ar_get(&url) {
            Ok(Some(bin)) => {
                if !testing && !parse_offsets(&bin).is_empty() {
                    let _ = std::fs::create_dir_all(crate::store::data_dir());
                    let tmp = cache.with_extension("tmp");
                    if std::fs::write(&tmp, &bin).is_ok() {
                        let _ = std::fs::rename(&tmp, &cache);
                    }
                }
                bin
            }
            Ok(None) => return Ok(None),
            Err(e) => {
                crate::applog::error("accuraterip", &e);
                // an older list is better than none
                match std::fs::read(&cache) {
                    Ok(b) if !testing => b,
                    _ => return Err(e),
                }
            }
        }
    };
    Ok(offset_of(&parse_offsets(&bin), vendor, model))
}

// ---------------------------------------------------------------- drives ---

/// A CD drive: its device (`/dev/sr0`, `D:`, the disc's folder in /Volumes, or the folder
/// of a simulated disc), and what it says it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    pub path: String,
    pub vendor: String,
    pub model: String,
}

impl Drive {
    /// "HL-DT-ST DVDRAM GH24NSD1 (/dev/sr0)"
    pub fn label(&self) -> String {
        let name = squash_keep_case(&format!("{} {}", self.vendor, self.model));
        if name.is_empty() {
            self.path.clone()
        } else {
            format!("{name} ({})", self.path)
        }
    }

    /// The key of a read offset set by hand ("VENDOR - MODEL", else the device).
    pub fn key(&self) -> String {
        if self.model.trim().is_empty() {
            self.path.clone()
        } else {
            format!("{} - {}", squash_keep_case(&self.vendor), squash_keep_case(&self.model))
        }
    }
}

fn squash_keep_case(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A drive with a disc in it.
pub trait Disc: Send {
    fn toc(&mut self) -> Result<Toc, String>;
    /// `count` CD-DA sectors from `lba` into `out` (`count` × 2352 bytes of little-endian
    /// 16-bit stereo).
    fn read(&mut self, lba: u32, count: u32, out: &mut [u8]) -> Result<(), String>;
}

fn sim_folder() -> Option<PathBuf> {
    std::env::var_os(SIM_ENV).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The drives of this computer (the simulated one only, while `$REALHIRES_CD_SIM` is set).
pub fn drives() -> Vec<Drive> {
    if let Some(dir) = sim_folder() {
        let text = std::fs::read_to_string(dir.join("drive.txt")).unwrap_or_default();
        let mut lines = text.lines();
        return vec![Drive {
            path: dir.to_string_lossy().into_owned(),
            vendor: lines.next().unwrap_or("").trim().to_string(),
            model: lines.next().unwrap_or("").trim().to_string(),
        }];
    }
    sys::drives()
}

/// Open a drive's disc.
pub fn open(d: &Drive) -> Result<Box<dyn Disc>, String> {
    if let Some(dir) = sim_folder() {
        return Ok(Box::new(SimDisc::open(&dir)?));
    }
    sys::open(d)
}

/// A simulated disc (tests): `disc.toc` (a CDTOC text), `disc.pcm` (the audio area as the
/// drive gives it, from the first audio sector), `bad.txt` (lines "sector times": a read
/// including the sector fails that many times; "never" for always), `out.txt` (a sector: the
/// disc is taken out when a read comes to it).
pub struct SimDisc {
    toc: Toc,
    pcm: File,
    bad: Vec<(u32, u32)>,
    out_at: Option<u32>,
    gone: bool,
    /// sectors read (tests)
    pub reads: u32,
}

impl SimDisc {
    pub fn open(dir: &Path) -> Result<SimDisc, String> {
        let text = std::fs::read_to_string(dir.join("disc.toc")).map_err(|_| NO_DISC.to_string())?;
        let toc = Toc::from_cdtoc(&text).ok_or_else(|| BAD_TOC.to_string())?;
        let pcm = File::open(dir.join("disc.pcm")).map_err(|_| NO_DISC.to_string())?;
        let bad = std::fs::read_to_string(dir.join("bad.txt"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                let s = it.next()?.parse().ok()?;
                let n = match it.next()? {
                    "never" => u32::MAX,
                    n => n.parse().ok()?,
                };
                Some((s, n))
            })
            .collect();
        let out_at = std::fs::read_to_string(dir.join("out.txt")).ok().and_then(|t| t.trim().parse().ok());
        Ok(SimDisc { toc, pcm, bad, out_at, gone: false, reads: 0 })
    }
}

impl Disc for SimDisc {
    fn toc(&mut self) -> Result<Toc, String> {
        if self.gone { Err(NO_DISC.into()) } else { Ok(self.toc.clone()) }
    }

    fn read(&mut self, lba: u32, count: u32, out: &mut [u8]) -> Result<(), String> {
        self.gone |= self.out_at.is_some_and(|s| lba + count > s);
        if self.gone {
            return Err("there is no medium".into());
        }
        let (first, end) = self.toc.audio_area();
        if lba < first || lba + count > end {
            return Err("the sectors are outside the audio".into());
        }
        for b in self.bad.iter_mut() {
            if (lba..lba + count).contains(&b.0) && b.1 > 0 {
                if b.1 != u32::MAX {
                    b.1 -= 1;
                }
                return Err("a read error".into());
            }
        }
        self.reads += count;
        let n = count as usize * SECTOR_BYTES;
        self.pcm.seek(SeekFrom::Start((lba - first) as u64 * SECTOR_BYTES as u64)).map_err(|e| e.to_string())?;
        let mut got = 0;
        while got < n {
            match self.pcm.read(&mut out[got..n]) {
                Ok(0) => break,
                Ok(k) => got += k,
                Err(e) => return Err(e.to_string()),
            }
        }
        out[got..n].fill(0);
        Ok(())
    }
}

// --------------------------------------------------------------- reading ---

/// One track read: its v1/v2 checksums and the sectors that could not be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadStats {
    pub sums: (u32, u32),
    pub bad_sectors: u32,
}

/// 2.38.1: an error unless the disc of `toc` is still in the drive.  Asked again for two
/// seconds, because a drive that struggles with a scratch may not answer at once.
pub fn still_there(disc: &mut dyn Disc, toc: &Toc, stop: &AtomicBool) -> Result<(), String> {
    let mut tries = 5;
    loop {
        let why = match disc.toc() {
            Ok(t) if t == *toc => return Ok(()),
            Ok(_) => DISC_CHANGED.to_string(),
            Err(why) => why,
        };
        tries -= 1;
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        if tries == 0 {
            return Err(why);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// Read sectors, trying again on errors.
fn try_sectors(disc: &mut dyn Disc, lba: u32, out: &mut [u8], stop: &AtomicBool) -> Result<Option<String>, String> {
    let mut last = String::new();
    for _ in 0..=RETRIES {
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        match disc.read(lba, (out.len() / SECTOR_BYTES) as u32, out) {
            Ok(()) => return Ok(None),
            Err(e) => last = e,
        }
    }
    Ok(Some(last))
}

/// Read sectors, trying again on errors, then one at a time; a sector that still fails is
/// silence.  Returns the number of such sectors.  2.38.1: only while the disc of `toc` is in
/// the drive; without it (it was taken out in the middle) this is an error, where the rest of
/// the disc became silent files.
fn read_sectors(disc: &mut dyn Disc, toc: &Toc, lba: u32, count: u32, out: &mut [u8], stop: &AtomicBool) -> Result<u32, String> {
    let out = &mut out[..count as usize * SECTOR_BYTES];
    if try_sectors(disc, lba, out, stop)?.is_none() {
        return Ok(0);
    }
    still_there(disc, toc, stop)?;
    let mut bad = 0;
    for (k, one) in out.chunks_exact_mut(SECTOR_BYTES).enumerate() {
        let sector = lba + k as u32;
        if let Some(why) = try_sectors(disc, sector, one, stop)? {
            crate::applog::warning("cdrip", &format!("sector {sector} could not be read: {why}"));
            one.fill(0);
            bad += 1;
        }
    }
    if bad > 0 {
        still_there(disc, toc, stop)?;
    }
    Ok(bad)
}

/// Read the audio track at `index` of `toc`, shifted by the drive's read `offset` (samples),
/// handing its PCM to `sink` in order; `progress` gets the part done (0..1).
pub fn read_track(
    disc: &mut dyn Disc,
    toc: &Toc,
    index: usize,
    offset: i32,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<ReadStats, String> {
    let (s, e) = toc.span(index);
    let audio = toc.audio_indexes();
    let first = audio.first() == Some(&index);
    let last = audio.last() == Some(&index);
    let total = (e - s) as u64 * SECTOR_SAMPLES as u64;
    let (area_lo, area_hi) = toc.audio_area();
    let (area_lo, area_hi) = (area_lo as i64 * SECTOR_SAMPLES as i64, area_hi as i64 * SECTOR_SAMPLES as i64);
    let start = s as i64 * SECTOR_SAMPLES as i64 + offset.clamp(-MAX_OFFSET, MAX_OFFSET) as i64;
    let mut sum = ArSum::new(total as u32, first, last);
    let mut bad = 0;
    let block = (CHUNK * SECTOR_SAMPLES) as u64;
    let mut buf = vec![0u8; (CHUNK as usize + 1) * SECTOR_BYTES];
    let mut out = vec![0u8; block as usize * 4];
    let mut done: u64 = 0;
    while done < total {
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let len = block.min(total - done);
        let out = &mut out[..len as usize * 4];
        out.fill(0);
        // the raw samples wanted, within what can be read
        let lo = start + done as i64;
        let hi = lo + len as i64;
        let (rlo, rhi) = (lo.max(area_lo), hi.min(area_hi));
        if rlo < rhi {
            let first_sector = rlo.div_euclid(SECTOR_SAMPLES as i64);
            let end_sector = (rhi + SECTOR_SAMPLES as i64 - 1).div_euclid(SECTOR_SAMPLES as i64);
            let count = (end_sector - first_sector) as u32;
            bad += read_sectors(disc, toc, first_sector as u32, count, &mut buf, stop)?;
            let skip = (rlo - first_sector * SECTOR_SAMPLES as i64) as usize * 4;
            let into = (rlo - lo) as usize * 4;
            let n = (rhi - rlo) as usize * 4;
            out[into..into + n].copy_from_slice(&buf[skip..skip + n]);
        }
        sum.add_bytes(out);
        sink(out)?;
        done += len;
        progress(done as f32 / total.max(1) as f32);
    }
    Ok(ReadStats { sums: sum.finish(), bad_sectors: bad })
}

/// A 16-bit 44.1 kHz stereo WAV header for `samples` stereo samples.
pub fn wav_header(samples: u64) -> Vec<u8> {
    let data = (samples * 4).min(u32::MAX as u64 - 36) as u32;
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&44_100u32.to_le_bytes());
    h.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
    h.extend_from_slice(&4u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

// ------------------------------------------------------------ MusicBrainz ---

/// A release MusicBrainz has for the disc, and which of its discs it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscRelease {
    pub detail: ReleaseDetail,
    /// the medium's position (1 = the first disc)
    pub disc: i64,
    pub label: String,
}

impl DiscRelease {
    /// The release's tracks on this disc, in order.
    pub fn tracks(&self) -> Vec<&musicbrainz::ReleaseTrack> {
        let mut t: Vec<_> = self.detail.tracks.iter().filter(|t| t.disc == self.disc).collect();
        t.sort_by_key(|t| t.number);
        t
    }

    /// "Title — Artist (2001, JP, 2×CD)"
    pub fn describe(&self) -> String {
        let r = &self.detail.release;
        let year = r.date.get(..4).unwrap_or(r.date.as_str());
        let facts: Vec<&str> = [year, r.country.as_str(), self.label.as_str(), r.formats.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
        let head = if r.artist.is_empty() { r.title.clone() } else { format!("{} — {}", r.title, r.artist) };
        if facts.is_empty() {
            head
        } else {
            format!("{head} ({})", facts.join(", "))
        }
    }
}

pub const DISC_INC: &str = "recordings+artist-credits+release-groups+labels";

/// The releases MusicBrainz has for the disc (by its id, else by its table of contents).
pub fn lookup(client: &mut MusicBrainzClient, toc: &Toc) -> Result<Vec<DiscRelease>, MbError> {
    let id = toc.musicbrainz_id();
    let params = [("toc".to_string(), toc.musicbrainz_toc()), ("inc".to_string(), DISC_INC.to_string())];
    let data = client.request(&format!("discid/{id}"), &params)?;
    Ok(data.as_ref().map(|d| disc_releases(d, &id, toc.audio_count())).unwrap_or_default())
}

/// The releases of a disc id answer (`{"releases": […]}`).
pub fn disc_releases(answer: &crate::json::Value, disc_id: &str, tracks: usize) -> Vec<DiscRelease> {
    let mut out = vec![];
    for r in answer.get("releases").and_then(|v| v.as_array()).into_iter().flatten() {
        let media: Vec<&crate::json::Value> = r.get("media").and_then(|v| v.as_array()).into_iter().flatten().collect();
        let has_id = |m: &crate::json::Value| {
            m.get("discs").and_then(|d| d.as_array()).into_iter().flatten().any(|d| d.get("id").and_then(|i| i.as_str()) == Some(disc_id))
        };
        let fits = |m: &crate::json::Value| m.get("track-count").and_then(|c| c.as_i64()) == Some(tracks as i64);
        let at = media.iter().position(|m| has_id(m)).or_else(|| media.iter().position(|m| fits(m)));
        let disc = at.map_or(1, |i| media[i].get("position").and_then(|p| p.as_i64()).filter(|p| *p > 0).unwrap_or(i as i64 + 1));
        let label = r
            .get("label-info")
            .and_then(|l| l.as_array())
            .into_iter()
            .flatten()
            .find_map(|l| l.get("label").and_then(|x| x.get("name")).and_then(|n| n.as_str()).map(tagedit::clean_value))
            .unwrap_or_default();
        out.push(DiscRelease { detail: musicbrainz::parse_detail(r), disc, label });
    }
    out
}

// --------------------------------------------------------------- ripping ---

/// The disc's information as the user sees and edits it before ripping.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscInfo {
    pub album: String,
    pub album_artist: String,
    pub date: String,
    pub genre: String,
    pub disc: u32,
    pub discs: u32,
    /// per audio track: (title, artist)
    pub tracks: Vec<(String, String)>,
}

impl DiscInfo {
    /// Empty fields ("Track 1"…) for a disc MusicBrainz does not know.
    pub fn blank(audio_tracks: usize) -> DiscInfo {
        DiscInfo {
            album: "Audio CD".into(),
            disc: 1,
            discs: 1,
            tracks: (1..=audio_tracks).map(|n| (format!("Track {n}"), String::new())).collect(),
            ..Default::default()
        }
    }

    /// The fields from a MusicBrainz release.
    pub fn of(r: &DiscRelease, audio_tracks: usize) -> DiscInfo {
        let mut info = DiscInfo::blank(audio_tracks);
        info.album = r.detail.release.title.clone();
        info.album_artist = r.detail.release.artist.clone();
        info.date = r.detail.date();
        info.genre = r.detail.genre.clone();
        info.disc = r.disc.max(1) as u32;
        info.discs = (r.detail.release.disc_count.max(1) as u32).max(info.disc);
        for (k, t) in r.tracks().into_iter().take(audio_tracks).enumerate() {
            info.tracks[k] = (t.title.clone(), if t.artist == info.album_artist { String::new() } else { t.artist.clone() });
        }
        info
    }

    /// The tags of the `k`-th audio track.
    pub fn tags(&self, k: usize) -> Changes {
        let (title, artist) = self.tracks.get(k).cloned().unwrap_or_default();
        let artist = if artist.trim().is_empty() { self.album_artist.clone() } else { artist };
        let mut c: Changes = vec![
            ("title".into(), title),
            ("artist".into(), artist),
            ("album".into(), self.album.clone()),
            ("album_artist".into(), self.album_artist.clone()),
            ("date".into(), self.date.clone()),
            ("genre".into(), self.genre.clone()),
            ("track".into(), format!("{}/{}", k + 1, self.tracks.len())),
        ];
        if self.discs > 1 {
            c.push(("disc".into(), format!("{}/{}", self.disc, self.discs)));
        }
        c.into_iter()
            .map(|(f, v)| (f, tagedit::clean_value(&v).chars().take(tagedit::MAX_VALUE).collect::<String>()))
            .filter(|(_, v)| !v.is_empty())
            .collect()
    }

    /// Where the `k`-th track goes: `folder/Album Artist/Album/NN Title.ext` ("D-NN" on a
    /// set of discs); a taken name gets " (2)"…
    pub fn path(&self, folder: &str, k: usize, ext: &str, taken: &mut Vec<PathBuf>) -> PathBuf {
        let name = |s: &str, fallback: &str| {
            let n = crate::tagformat::safe_file_name(s);
            if n.is_empty() { fallback.to_string() } else { n }
        };
        let artist = name(&self.album_artist, "Unknown Artist");
        let album = name(&self.album, "Audio CD");
        let dir = Path::new(folder).join(artist).join(album);
        let (title, _) = self.tracks.get(k).cloned().unwrap_or_default();
        let number = if self.discs > 1 { format!("{}-{:02}", self.disc, k + 1) } else { format!("{:02}", k + 1) };
        let stem = format!("{number} {}", name(&title, &format!("Track {}", k + 1)));
        let mut n = 1;
        loop {
            let file = if n == 1 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") };
            let p = dir.join(file);
            if !p.exists() && !taken.contains(&p) {
                taken.push(p.clone());
                return p;
            }
            n += 1;
        }
    }
}

/// One track ripped (or not).
#[derive(Clone, Debug, PartialEq)]
pub struct Ripped {
    /// the new file ("" when it failed)
    pub dst: String,
    /// why it failed (a full sentence), "" when ripped
    pub message: String,
    /// ripped, with this to say (`TAGS_NOT_WRITTEN`, or the sectors that could not be read)
    pub note: String,
    pub check: ArCheck,
    pub bad_sectors: u32,
}

impl Ripped {
    fn failed(message: String) -> Ripped {
        Ripped { dst: String::new(), message, note: String::new(), check: ArCheck::Unknown(String::new()), bad_sectors: 0 }
    }
}

/// Rip the `k`-th audio track: read it into a WAV beside `dst`, check it, write it with
/// `encoder` into `dst` with `tags` and `cover`.  `ar`: AccurateRip's entries of the disc's
/// tracks (Err: why there are none).
#[allow(clippy::too_many_arguments)]
pub fn rip_track(
    disc: &mut dyn Disc,
    toc: &Toc,
    k: usize,
    offset: i32,
    encoder: &Encoder,
    tags: &Changes,
    cover: Option<&[u8]>,
    dst: &Path,
    ar: &Result<Option<Vec<Vec<ArEntry>>>, String>,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Ripped {
    let Some(&index) = toc.audio_indexes().get(k) else { return Ripped::failed(NO_AUDIO.into()) };
    let folder = dst.parent().map(Path::to_path_buf).unwrap_or_default();
    if let Err(e) = std::fs::create_dir_all(&folder) {
        return Ripped::failed(format!("The folder {} could not be made: {e}.", folder.display()));
    }
    static N: AtomicUsize = AtomicUsize::new(0);
    let wav = folder.join(format!(".realhires-rip-{}-{}.wav", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let res = (|| -> Result<Ripped, String> {
        let (s, e) = toc.span(index);
        let mut f = File::create(&wav).map_err(|e| format!("The track could not be written: {e}."))?;
        f.write_all(&wav_header((e - s) as u64 * SECTOR_SAMPLES as u64)).map_err(|e| e.to_string())?;
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        let stats = read_track(disc, toc, index, offset, stop, progress, &mut |pcm| {
            w.write_all(pcm).map_err(|e| format!("The track could not be written: {e}."))
        })?;
        w.flush().map_err(|e| e.to_string())?;
        drop(w);
        let entries = match ar {
            Ok(Some(all)) => all.get(k).map(Vec::as_slice),
            _ => None,
        };
        let check = match ar {
            Ok(Some(_)) => check(stats.sums, entries.unwrap_or(&[])),
            Ok(None) => ArCheck::NotInDatabase,
            Err(why) => ArCheck::Unknown(why.clone()),
        };
        // 2.30 (issue #13 1bl): the checksums compared, so a track that is "not accurate" can
        // be told apart from a pressing the database lacks or a read offset that is off
        crate::applog::info("cd", &check_log(k, offset, toc.audio_indexes().len(), stats.sums, entries, &check));
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let mut note = convert::convert_one(encoder, &wav.to_string_lossy(), dst)?;
        let path = dst.to_string_lossy().into_owned();
        if !tags.is_empty() {
            let ok = tagedit::cannot_edit(&path).is_empty() && tagedit::write_tags(&path, tags).is_ok();
            if !ok {
                note = TAGS_NOT_WRITTEN.into();
            }
        }
        if let Some(c) = cover {
            if tagedit::cannot_hold_cover(&path).is_empty() {
                let _ = tagedit::write_cover(&path, Some(c));
            }
        }
        if stats.bad_sectors > 0 {
            let more = format!(
                "{} sectors could not be read and were filled with silence.",
                stats.bad_sectors
            );
            note = if note.is_empty() { more } else { format!("{note} {more}") };
        }
        Ok(Ripped { dst: path, message: String::new(), note, check, bad_sectors: stats.bad_sectors })
    })();
    let _ = std::fs::remove_file(&wav);
    res.unwrap_or_else(Ripped::failed)
}

// --------------------------------------------------------------- systems ---

#[cfg(target_os = "linux")]
mod sys {
    use super::*;
    use std::os::raw::{c_int, c_ulong};
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;

    extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    }

    const O_NONBLOCK: i32 = 0o4000;
    const CDROMREADTOCHDR: c_ulong = 0x5305;
    const CDROMREADTOCENTRY: c_ulong = 0x5306;
    const CDROMREADAUDIO: c_ulong = 0x530e;
    const CDROM_DRIVE_STATUS: c_ulong = 0x5326;
    const CDSL_CURRENT: c_int = c_int::MAX;
    const CDS_NO_DISC: c_int = 1;
    const CDS_TRAY_OPEN: c_int = 2;
    const CDS_DRIVE_NOT_READY: c_int = 3;
    const CDROM_LBA: u8 = 0x01;
    const CDROM_LEADOUT: u8 = 0xAA;
    const CDROM_DATA_TRACK: u8 = 0x04;

    #[repr(C)]
    #[derive(Default)]
    struct TocHeader {
        first: u8,
        last: u8,
    }

    #[repr(C)]
    #[derive(Default)]
    struct TocEntry {
        track: u8,
        /// bit fields: the ADR in the low four bits, the control in the high four
        adr_ctrl: u8,
        format: u8,
        lba: i32,
        datamode: u8,
    }

    #[repr(C)]
    struct ReadAudio {
        lba: i32,
        addr_format: u8,
        nframes: i32,
        buf: *mut u8,
    }

    fn read_line(p: &Path) -> String {
        std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
    }

    pub fn drives() -> Vec<Drive> {
        let mut out = vec![];
        if let Ok(dir) = std::fs::read_dir("/sys/block") {
            for e in dir.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !name.starts_with("sr") {
                    continue;
                }
                let dev = e.path().join("device");
                out.push(Drive { path: format!("/dev/{name}"), vendor: read_line(&dev.join("vendor")), model: read_line(&dev.join("model")) });
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    pub struct LinuxDisc {
        file: File,
    }

    pub fn open(d: &Drive) -> Result<Box<dyn Disc>, String> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(O_NONBLOCK)
            .open(&d.path)
            .map_err(|e| format!("The drive {} could not be opened: {e}.", d.path))?;
        Ok(Box::new(LinuxDisc { file }))
    }

    impl Disc for LinuxDisc {
        fn toc(&mut self) -> Result<Toc, String> {
            let fd = self.file.as_raw_fd();
            let status = unsafe { ioctl(fd, CDROM_DRIVE_STATUS, CDSL_CURRENT) };
            match status {
                CDS_NO_DISC | CDS_TRAY_OPEN => return Err(NO_DISC.into()),
                CDS_DRIVE_NOT_READY => return Err(NOT_READY.into()),
                _ => {}
            }
            let mut hdr = TocHeader::default();
            if unsafe { ioctl(fd, CDROMREADTOCHDR, &mut hdr as *mut TocHeader) } < 0 {
                let e = std::io::Error::last_os_error();
                return Err(match e.raw_os_error() {
                    Some(123) => NO_DISC.into(),
                    _ => format!("The disc's table of contents could not be read: {e}."),
                });
            }
            let mut tracks = vec![];
            let entry = |t: u8| -> Result<TocEntry, String> {
                let mut e = TocEntry { track: t, format: CDROM_LBA, ..Default::default() };
                if unsafe { ioctl(fd, CDROMREADTOCENTRY, &mut e as *mut TocEntry) } < 0 {
                    return Err(format!("The disc's table of contents could not be read: {}.", std::io::Error::last_os_error()));
                }
                Ok(e)
            };
            for t in hdr.first..=hdr.last {
                let e = entry(t)?;
                tracks.push(TocTrack { number: t as u32, start: e.lba.max(0) as u32, audio: (e.adr_ctrl >> 4) & CDROM_DATA_TRACK == 0 });
            }
            let lead = entry(CDROM_LEADOUT)?;
            Toc::new(tracks, lead.lba.max(0) as u32)
        }

        fn read(&mut self, lba: u32, count: u32, out: &mut [u8]) -> Result<(), String> {
            let mut ra = ReadAudio { lba: lba as i32, addr_format: CDROM_LBA, nframes: count as i32, buf: out.as_mut_ptr() };
            if unsafe { ioctl(self.file.as_raw_fd(), CDROMREADAUDIO, &mut ra as *mut ReadAudio) } < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(())
        }
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    type Handle = *mut c_void;

    extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *mut c_void, disposition: u32, flags: u32, template: Handle) -> Handle;
        fn DeviceIoControl(
            h: Handle,
            code: u32,
            inbuf: *mut c_void,
            insize: u32,
            outbuf: *mut c_void,
            outsize: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(h: Handle) -> i32;
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
    }

    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const OPEN_EXISTING: u32 = 3;
    const DRIVE_CDROM: u32 = 5;
    const IOCTL_CDROM_READ_TOC: u32 = 0x0002_4000;
    const IOCTL_CDROM_RAW_READ: u32 = 0x0002_403E;
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const CDDA: u32 = 2;
    const ERROR_NOT_READY: i32 = 21;

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    struct Device(Handle);

    impl Device {
        fn open(letter: &str, access: u32) -> Result<Device, std::io::Error> {
            let name = wide(&format!("\\\\.\\{}", letter.trim_end_matches('\\')));
            let h = unsafe {
                CreateFileW(name.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null_mut(), OPEN_EXISTING, 0, std::ptr::null_mut())
            };
            if h as isize == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Device(h))
        }

        fn ioctl(&self, code: u32, input: &mut [u8], output: &mut [u8]) -> Result<u32, std::io::Error> {
            let mut got = 0u32;
            let inp = if input.is_empty() { std::ptr::null_mut() } else { input.as_mut_ptr() as *mut c_void };
            let ok = unsafe {
                DeviceIoControl(
                    self.0,
                    code,
                    inp,
                    input.len() as u32,
                    output.as_mut_ptr() as *mut c_void,
                    output.len() as u32,
                    &mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(got)
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    unsafe impl Send for Device {}

    fn c_string(buf: &[u8], at: usize) -> String {
        if at == 0 || at >= buf.len() {
            return String::new();
        }
        buf[at..].iter().take_while(|b| **b != 0).map(|b| *b as char).collect::<String>().trim().to_string()
    }

    fn names(letter: &str) -> (String, String) {
        let Ok(dev) = Device::open(letter, 0) else { return Default::default() };
        // STORAGE_PROPERTY_QUERY: StorageDeviceProperty, PropertyStandardQuery
        let mut query = [0u8; 12];
        let mut out = vec![0u8; 1024];
        if dev.ioctl(IOCTL_STORAGE_QUERY_PROPERTY, &mut query, &mut out).is_err() {
            return Default::default();
        }
        let at = |i: usize| u32::from_le_bytes([out[i], out[i + 1], out[i + 2], out[i + 3]]) as usize;
        (c_string(&out, at(12)), c_string(&out, at(16)))
    }

    pub fn drives() -> Vec<Drive> {
        let mask = unsafe { GetLogicalDrives() };
        let mut out = vec![];
        for i in 0..26u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = format!("{}:", (b'A' + i as u8) as char);
            let root = wide(&format!("{letter}\\"));
            if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_CDROM {
                continue;
            }
            let (vendor, model) = names(&letter);
            out.push(Drive { path: letter, vendor, model });
        }
        out
    }

    pub struct WinDisc {
        dev: Device,
    }

    pub fn open(d: &Drive) -> Result<Box<dyn Disc>, String> {
        let dev = Device::open(&d.path, GENERIC_READ).map_err(|e| format!("The drive {} could not be opened: {e}.", d.path))?;
        Ok(Box::new(WinDisc { dev }))
    }

    impl Disc for WinDisc {
        fn toc(&mut self) -> Result<Toc, String> {
            // CDROM_TOC: length, first, last, then 8-byte TRACK_DATA entries (MSF addresses)
            let mut out = vec![0u8; 4 + 100 * 8];
            self.dev.ioctl(IOCTL_CDROM_READ_TOC, &mut [], &mut out).map_err(|e| match e.raw_os_error() {
                Some(ERROR_NOT_READY) => NO_DISC.to_string(),
                _ => format!("The disc's table of contents could not be read: {e}."),
            })?;
            let (first, last) = (out[2], out[3]);
            if first == 0 || last < first {
                return Err(BAD_TOC.into());
            }
            let mut tracks = vec![];
            let mut leadout = 0;
            for k in 0..=(last - first) as usize + 1 {
                let e = &out[4 + k * 8..4 + k * 8 + 8];
                let control = e[1] & 0x0F;
                let lba = ((e[5] as u32 * 60 + e[6] as u32) * 75 + e[7] as u32).saturating_sub(LEAD_IN);
                if e[2] == 0xAA || k == (last - first) as usize + 1 {
                    leadout = lba;
                    break;
                }
                tracks.push(TocTrack { number: e[2] as u32, start: lba, audio: control & 0x04 == 0 });
            }
            Toc::new(tracks, leadout)
        }

        fn read(&mut self, lba: u32, count: u32, out: &mut [u8]) -> Result<(), String> {
            // RAW_READ_INFO: DiskOffset (bytes of 2048-byte sectors), SectorCount, TrackMode
            let mut info = [0u8; 16];
            info[..8].copy_from_slice(&(lba as u64 * 2048).to_le_bytes());
            info[8..12].copy_from_slice(&count.to_le_bytes());
            info[12..16].copy_from_slice(&CDDA.to_le_bytes());
            // a 4-byte aligned buffer for the drive's DMA
            let mut buf = vec![0u32; count as usize * SECTOR_BYTES / 4];
            let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 4) };
            let got = self.dev.ioctl(IOCTL_CDROM_RAW_READ, &mut info, bytes).map_err(|e| e.to_string())?;
            if (got as usize) < bytes.len() {
                return Err("the drive gave less than was asked for".into());
            }
            out[..bytes.len()].copy_from_slice(bytes);
            Ok(())
        }
    }
}

#[cfg(target_os = "macos")]
mod sys {
    use super::*;

    /// The audio CDs the system mounted (folders in /Volumes with a `.TOC.plist`).
    pub fn drives() -> Vec<Drive> {
        let mut out = vec![];
        if let Ok(dir) = std::fs::read_dir("/Volumes") {
            for e in dir.flatten() {
                if e.path().join(".TOC.plist").is_file() {
                    out.push(Drive { path: e.path().to_string_lossy().into_owned(), ..Default::default() });
                }
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        // which drive it is: `drutil info` names the (first) drive
        if out.len() == 1 {
            if let Some((v, m)) = drutil_names() {
                out[0].vendor = v;
                out[0].model = m;
            }
        }
        out
    }

    /// " Vendor   Product           Rev " and the line under it.
    fn drutil_names() -> Option<(String, String)> {
        let out = crate::probe::command("/usr/bin/drutil").arg("info").output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let lines: Vec<&str> = text.lines().collect();
        let h = lines.iter().position(|l| l.contains("Vendor") && l.contains("Product"))?;
        let (head, row) = (lines[h], *lines.get(h + 1)?);
        let (v, p) = (head.find("Vendor")?, head.find("Product")?);
        let r = head.find("Rev").unwrap_or(row.len()).min(row.len());
        let cut = |a: usize, b: usize| row.get(a.min(row.len())..b.min(row.len())).unwrap_or("").trim().to_string();
        let names = (cut(v, p), cut(p, r));
        (!names.1.is_empty()).then_some(names)
    }

    pub struct MacDisc {
        toc: Toc,
        /// per track of `toc`: its AIFF file and where its samples start
        files: Vec<Option<(PathBuf, u64)>>,
    }

    pub fn open(d: &Drive) -> Result<Box<dyn Disc>, String> {
        let dir = Path::new(&d.path);
        let text = std::fs::read_to_string(dir.join(".TOC.plist")).map_err(|_| NO_DISC.to_string())?;
        let toc = toc_of_plist(&text)?;
        let mut aiffs: Vec<(u32, PathBuf)> = vec![];
        for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.to_lowercase().ends_with(".aiff") || name.starts_with('.') {
                continue;
            }
            let digits: String = name.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<u32>() {
                aiffs.push((n, e.path()));
            }
        }
        let files = toc
            .tracks
            .iter()
            .map(|t| aiffs.iter().find(|(n, _)| *n == t.number).and_then(|(_, p)| Some((p.clone(), sound_data(p)?))))
            .collect();
        Ok(Box::new(MacDisc { toc, files }))
    }

    /// Where the samples of an AIFF file start (its SSND chunk).
    fn sound_data(p: &Path) -> Option<u64> {
        let mut f = File::open(p).ok()?;
        let mut head = vec![0u8; 64 * 1024];
        let n = f.read(&mut head).ok()?;
        let head = &head[..n];
        if head.get(..4)? != b"FORM" {
            return None;
        }
        let mut at = 12;
        while at + 8 <= head.len() {
            let id = &head[at..at + 4];
            let size = u32::from_be_bytes([head[at + 4], head[at + 5], head[at + 6], head[at + 7]]) as usize;
            if id == b"SSND" {
                let off = u32::from_be_bytes([head[at + 8], head[at + 9], head[at + 10], head[at + 11]]) as u64;
                return Some(at as u64 + 16 + off);
            }
            at += 8 + size + (size & 1);
        }
        None
    }

    impl Disc for MacDisc {
        fn toc(&mut self) -> Result<Toc, String> {
            Ok(self.toc.clone())
        }

        fn read(&mut self, lba: u32, count: u32, out: &mut [u8]) -> Result<(), String> {
            for k in 0..count {
                let sector = lba + k;
                let i = self
                    .toc
                    .tracks
                    .iter()
                    .enumerate()
                    .position(|(i, t)| t.audio && (t.start..self.toc.span(i).1).contains(&sector))
                    .ok_or_else(|| "the sector is outside the audio".to_string())?;
                let (path, data) = self.files[i].clone().ok_or_else(|| "the track's file is missing".to_string())?;
                let mut f = File::open(&path).map_err(|e| e.to_string())?;
                f.seek(SeekFrom::Start(data + (sector - self.toc.tracks[i].start) as u64 * SECTOR_BYTES as u64)).map_err(|e| e.to_string())?;
                let o = &mut out[k as usize * SECTOR_BYTES..(k as usize + 1) * SECTOR_BYTES];
                f.read_exact(o).map_err(|e| e.to_string())?;
                // AIFF is big-endian
                for s in o.chunks_exact_mut(2) {
                    s.swap(0, 1);
                }
            }
            Ok(())
        }
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod sys {
    use super::*;

    pub fn drives() -> Vec<Drive> {
        vec![]
    }

    pub fn open(_: &Drive) -> Result<Box<dyn Disc>, String> {
        Err(UNSUPPORTED.into())
    }
}

/// The table of contents in macOS's `.TOC.plist` (its blocks count the lead-in).
pub fn toc_of_plist(text: &str) -> Result<Toc, String> {
    // the file starts with Apple's plist DOCTYPE
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opts).map_err(|_| BAD_TOC.to_string())?;
    let root = doc.descendants().find(|n| n.has_tag_name("dict")).ok_or_else(|| BAD_TOC.to_string())?;
    // the element after a <key> in a <dict>
    fn value<'a, 'i>(dict: roxmltree::Node<'a, 'i>, key: &str) -> Option<roxmltree::Node<'a, 'i>> {
        let mut it = dict.children().filter(|c| c.is_element());
        while let Some(k) = it.next() {
            let v = it.next()?;
            if k.has_tag_name("key") && k.text().map(str::trim) == Some(key) {
                return Some(v);
            }
        }
        None
    }
    let int = |n: Option<roxmltree::Node>| n.and_then(|n| n.text()).and_then(|t| t.trim().parse::<i64>().ok());
    let sessions = value(root, "Sessions").ok_or_else(|| BAD_TOC.to_string())?;
    let mut tracks = vec![];
    let mut leadout = 0;
    for s in sessions.children().filter(|c| c.has_tag_name("dict")) {
        if let Some(l) = int(value(s, "Leadout Block")) {
            leadout = leadout.max(l);
        }
        let Some(list) = value(s, "Track Array") else { continue };
        for t in list.children().filter(|c| c.has_tag_name("dict")) {
            let (Some(n), Some(b)) = (int(value(t, "Point")), int(value(t, "Start Block"))) else { continue };
            let data = value(t, "Data").is_some_and(|d| d.has_tag_name("true"));
            if (1..=99).contains(&n) && b >= LEAD_IN as i64 {
                tracks.push(TocTrack { number: n as u32, start: b as u32 - LEAD_IN, audio: !data });
            }
        }
    }
    tracks.sort_by_key(|t| t.number);
    if leadout < LEAD_IN as i64 {
        return Err(BAD_TOC.into());
    }
    Toc::new(tracks, leadout as u32 - LEAD_IN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_of_known_discs() {
        let toc = Toc::from_cdtoc("4+96+2D2B+6256+B327+D84A").unwrap();
        assert_eq!(toc.musicbrainz_id(), "nljDXdC8B_pDwbdY1vZJvdrAZI4-");
        assert_eq!(toc.accuraterip().text(), "004-0002189a-00087f33-1f02e004");
        assert_eq!(
            toc.accuraterip().url(AR_DEFAULT_SERVER),
            "https://www.accuraterip.com/accuraterip/a/9/8/dBAR-004-0002189a-00087f33-1f02e004.bin"
        );
        assert_eq!(toc.accuraterip().bytes(), [4, 154, 24, 2, 0, 51, 127, 8, 0, 4, 224, 2, 31]);
        assert_eq!(format!("{:08x}", toc.cddb_id()), "1f02e004");
        assert_eq!(toc.to_cdtoc(), "4+96+2D2B+6256+B327+D84A");
        assert_eq!(toc.musicbrainz_toc(), "1+4+55370+150+11563+25174+45863");
    }
}
