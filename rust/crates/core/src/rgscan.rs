//! The ReplayGain scanner (2.18, issue #13 item 5): it measures songs with the meter of
//! 2.5 (`replaygain::measure()`: FFmpeg's EBU R128 meter with the true peak), works out
//! their track and album gains and peaks, and writes them into the files, or removes
//! them, through the tag writers of 2.0.  The audio never changes.
//!
//! The tags are `REPLAYGAIN_TRACK_GAIN` ("-6.48 dB"), `REPLAYGAIN_TRACK_PEAK`
//! ("0.988553", 1.0 = full scale), `REPLAYGAIN_ALBUM_GAIN` and `REPLAYGAIN_ALBUM_PEAK`,
//! towards −18 LUFS as the player's own measurement (ReplayGain 2.0).  Opus files get
//! `R128_TRACK_GAIN` and `R128_ALBUM_GAIN` instead (RFC 7845: a whole number of 1/256 dB
//! towards −23 LUFS) and lose any `REPLAYGAIN_*` tags, which would win over them.
//! FLAC, Ogg Vorbis and Opus (Vorbis comments), MP3 (ID3v2 `TXXX` frames), WAV (an ID3v2
//! tag in an "id3 " chunk, which FFmpeg reads) and MP4/M4A (iTunes "----" items, whose
//! chunk offsets move when the moov atom before the audio grows) are written directly;
//! AIFF, WavPack, Matroska, CAF, TTA and the rest through FFmpeg's stream copy, whose copy
//! must decode to the same samples.  Every file is written to a temporary copy first,
//! and the copy takes the file's place only when its tags read back as the gains written
//! (and, for MP4, when it decodes to exactly the same samples).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::embed::{self, comment_key, Frame};
use crate::musiclib::Track;
use crate::paths::{extension, file_name};
use crate::replaygain::{self, LoudnessStore, MeasureError, Measured, TagGain, R128_OFFSET_DB};
use crate::settings::Settings;
use crate::tagedit::{self, TagError};

pub const TRACK_GAIN: &str = "REPLAYGAIN_TRACK_GAIN";
pub const TRACK_PEAK: &str = "REPLAYGAIN_TRACK_PEAK";
pub const ALBUM_GAIN: &str = "REPLAYGAIN_ALBUM_GAIN";
pub const ALBUM_PEAK: &str = "REPLAYGAIN_ALBUM_PEAK";
pub const REFERENCE: &str = "REPLAYGAIN_REFERENCE_LOUDNESS";
pub const R128_TRACK: &str = "R128_TRACK_GAIN";
pub const R128_ALBUM: &str = "R128_ALBUM_GAIN";
/// Every tag the scanner writes or removes (a written file holds no other ReplayGain tag).
pub const KEYS: [&str; 7] = [TRACK_GAIN, TRACK_PEAK, ALBUM_GAIN, ALBUM_PEAK, REFERENCE, R128_TRACK, R128_ALBUM];
/// Files whose gains are R128 tags.
pub const R128_FILES: [&str; 1] = [".opus"];
/// MP4 files written directly.
pub const MP4: [&str; 5] = [".m4a", ".m4b", ".mp4", ".alac", ".m4r"];

pub const READ_BACK: &str = "Reading the written copy back did not give the ReplayGain values written (another tag in the file may hold other values), so the file was left unchanged.";
pub const NOT_KEPT: &str = "FFmpeg did not keep the ReplayGain tags in this kind of file, so the file was left unchanged.";
pub const BAD_MP4: &str = "The MP4 file's atoms could not be read, so its tags cannot be changed.";
pub const FRAGMENTED: &str = "The MP4 file is fragmented, so its tags cannot be changed directly.";
pub const TOO_BIG: &str = "The MP4 file is too large for its chunk offsets to be moved, so its tags cannot be changed.";
pub const AUDIO_CHANGED: &str = "The changed copy did not decode to exactly the same audio as the original, so the file was left unchanged.";
pub const BAD_WAV: &str = "The WAV file's chunks could not be read, so its tags cannot be changed.";
pub const SILENT: &str = "The song is silent, so it has no ReplayGain.";
pub const LONG_WAV: &str = "The tags are too long for a WAV file.";
/// The core's sentences the app shows (translated through `tr_text()`).
pub const SENTENCES: [&str; 9] = [READ_BACK, NOT_KEPT, BAD_MP4, FRAGMENTED, TOO_BIG, AUDIO_CHANGED, BAD_WAV, SILENT, LONG_WAV];

fn ext_of(path: &str) -> String {
    extension(&file_name(path)).to_lowercase()
}

// ------------------------------------------------------------------ values ---

/// What is written into one file (dB; peaks linear, 1.0 = full scale).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gains {
    pub track_gain: f64,
    pub track_peak: Option<f64>,
    pub album_gain: Option<f64>,
    pub album_peak: Option<f64>,
}

/// A peak in dBFS as a linear value, rounded to six decimals as it is written.
pub fn linear_peak(db: f64) -> f64 {
    (10f64.powf(db / 20.0) * 1e6).round() / 1e6
}

/// A song's gains from its measurement and its album's (`replaygain::album_measured()`);
/// None for a silent song.
pub fn gains(track: &Measured, album: Option<&Measured>) -> Option<Gains> {
    let track_gain = replaygain::gain_from_loudness(track.lufs)?;
    let album = album.and_then(|a| replaygain::gain_from_loudness(a.lufs).map(|g| (g, a.peak_db)));
    Some(Gains {
        track_gain,
        track_peak: track.peak_db.map(linear_peak),
        album_gain: album.map(|a| a.0),
        album_peak: album.and_then(|a| a.1).map(linear_peak),
    })
}

/// "-6.48 dB", "+2.00 dB" (ASCII, as other taggers write it).
pub fn gain_text(db: f64) -> String {
    let r = replaygain::round2(db);
    let r = if r == 0.0 { 0.0 } else { r };
    format!("{r:+.2} dB")
}

/// "0.988553".
pub fn peak_text(peak: f64) -> String {
    format!("{peak:.6}")
}

/// An R128 gain: the ReplayGain gain towards −23 LUFS in 1/256 dB.
pub fn r128_text(gain_db: f64) -> String {
    (((gain_db - R128_OFFSET_DB) * 256.0).round().clamp(-32768.0, 32767.0) as i64).to_string()
}

/// Every tag of `KEYS` with the value to write ("" = removed) for this file.
pub fn tag_values(path: &str, g: Option<&Gains>) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = KEYS.iter().map(|k| (*k, String::new())).collect();
    let mut set = |key: &str, value: String| {
        if let Some(e) = out.iter_mut().find(|(k, _)| *k == key) {
            e.1 = value;
        }
    };
    if let Some(g) = g {
        if R128_FILES.contains(&ext_of(path).as_str()) {
            set(R128_TRACK, r128_text(g.track_gain));
            if let Some(a) = g.album_gain {
                set(R128_ALBUM, r128_text(a));
            }
        } else {
            set(TRACK_GAIN, gain_text(g.track_gain));
            if let Some(p) = g.track_peak {
                set(TRACK_PEAK, peak_text(p));
            }
            if let Some(a) = g.album_gain {
                set(ALBUM_GAIN, gain_text(a));
            }
            if let Some(p) = g.album_peak.filter(|_| g.album_gain.is_some()) {
                set(ALBUM_PEAK, peak_text(p));
            }
        }
    }
    out
}

/// What the player reads from a file holding `tag_values()`.
pub fn expected(path: &str, g: Option<&Gains>) -> TagGain {
    let pairs: Vec<(String, String)> =
        tag_values(path, g).into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_string(), v)).collect();
    replaygain::from_tags(&pairs, &[])
}

/// Whether two readings agree (gains within 0.01 dB, R128's 1/256 dB included; peaks
/// within a millionth).
pub fn same_gains(a: &TagGain, b: &TagGain) -> bool {
    let near = |x: Option<f64>, y: Option<f64>, tol: f64| match (x, y) {
        (None, None) => true,
        (Some(x), Some(y)) => (x - y).abs() <= tol,
        _ => false,
    };
    near(a.track_gain, b.track_gain, 0.01)
        && near(a.album_gain, b.album_gain, 0.01)
        && near(a.track_peak, b.track_peak, 2e-6)
        && near(a.album_peak, b.album_peak, 2e-6)
}

// ----------------------------------------------------------------- albums ---

/// The album each track counts in: one for all with `one_album`, else the library's
/// album (by its tags: the album and its artist); a song without an album name has none.
pub fn album_groups(tracks: &[Track], one_album: bool) -> Vec<Option<usize>> {
    let mut keys: HashMap<String, usize> = HashMap::new();
    tracks
        .iter()
        .map(|t| {
            if one_album {
                return Some(0);
            }
            if t.album.trim().is_empty() {
                return None;
            }
            let n = keys.len();
            Some(*keys.entry(t.song().album_key()).or_insert(n))
        })
        .collect()
}

/// The gains of every track: its own measurement, and its album's from the measured songs
/// of that album (a song that could not be measured is left out of its album, and gets
/// None, as a silent song does).
pub fn plan(tracks: &[Track], measured: &[Option<Measured>], one_album: bool) -> Vec<Option<Gains>> {
    let groups = album_groups(tracks, one_album);
    let mut members: HashMap<usize, Vec<Measured>> = HashMap::new();
    for (g, m) in groups.iter().zip(measured) {
        if let (Some(g), Some(m)) = (g, m) {
            members.entry(*g).or_default().push(*m);
        }
    }
    let albums: HashMap<usize, Measured> =
        members.into_iter().filter_map(|(g, ms)| replaygain::album_measured(&ms).map(|a| (g, a))).collect();
    groups
        .iter()
        .zip(measured)
        .map(|(g, m)| m.as_ref().and_then(|m| gains(m, g.and_then(|g| albums.get(&g)))))
        .collect()
}

// ------------------------------------------------------------- measuring ---

/// Measure the tracks with up to `jobs` threads (a measurement the library holds for an
/// unchanged song is used again, a new one is kept in it); `done(index, result)` after
/// each.  Songs not started when `stop` is set are left out.
pub fn measure_all(
    tracks: &[Track],
    jobs: usize,
    stop: &AtomicBool,
    done: &(dyn Fn(usize, Result<Measured, String>) + Sync),
    measure_song: &(dyn Fn(&str, f64, u32) -> Result<Measured, MeasureError> + Sync),
) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..jobs.clamp(1, tracks.len().max(1)) {
            s.spawn(|| {
                let store = LoudnessStore::open(None).ok();
                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(t) = tracks.get(i) else { break };
                    let fresh = store.as_ref().filter(|st| st.todo(std::slice::from_ref(t)).is_empty()).and_then(|st| st.get(&t.path));
                    let result = match fresh {
                        Some(m) => Ok(m),
                        None => {
                            let channels = if t.channels > 0 { t.channels as u32 } else { 2 };
                            let got = measure_song(&t.path, t.duration.max(0.0), channels).map_err(|e| e.0);
                            if let (Ok(m), Some(st)) = (&got, &store) {
                                let _ = st.put(&t.path, t.size, t.mtime_ns, Some(m));
                            }
                            got
                        }
                    };
                    done(i, result);
                }
            });
        }
    });
}

// ---------------------------------------------------------------- writing ---

fn put_comments(comments: Vec<Vec<u8>>, pairs: &[(&str, String)]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = comments.into_iter().filter(|c| !KEYS.contains(&comment_key(c).as_str())).collect();
    for (k, v) in pairs.iter().filter(|(_, v)| !v.is_empty()) {
        out.push(format!("{k}={v}").into_bytes());
    }
    out
}

/// The description of a TXXX frame.
fn txxx_description(body: &[u8]) -> Option<String> {
    let (&e, rest) = body.split_first()?;
    match e {
        0 | 3 => {
            let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
            Some(if e == 0 { rest[..end].iter().map(|&b| b as char).collect() } else { String::from_utf8_lossy(&rest[..end]).into_owned() })
        }
        1 | 2 => {
            let mut end = rest.len();
            let mut i = 0;
            while i + 1 < rest.len() {
                if rest[i] == 0 && rest[i + 1] == 0 {
                    end = i;
                    break;
                }
                i += 2;
            }
            Some(embed::decode_utf16(&rest[..end], e == 2))
        }
        _ => None,
    }
}

fn is_key(name: &str) -> bool {
    KEYS.iter().any(|k| k.eq_ignore_ascii_case(name.trim()))
}

/// ID3v2 frames without ReplayGain TXXX frames, with the new ones (Latin-1, as the values are).
fn put_frames(frames: Vec<Frame>, pairs: &[(&str, String)]) -> Vec<Frame> {
    let mut out: Vec<Frame> =
        frames.into_iter().filter(|f| !(&f.0 == b"TXXX" && txxx_description(&f.2).is_some_and(|d| is_key(&d)))).collect();
    for (k, v) in pairs.iter().filter(|(_, v)| !v.is_empty()) {
        let mut body = vec![0u8];
        body.extend_from_slice(k.as_bytes());
        body.push(0);
        body.extend_from_slice(v.as_bytes());
        out.push((*b"TXXX", [0, 0], body));
    }
    out
}

fn le32(b: &[u8]) -> usize {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize
}

/// The WAV file with the ReplayGain tags in its ID3v2 tag (an "id3 " chunk, added at the
/// end of its chunks when it has none); every other chunk stays as it is.
pub fn wav_with_tags(data: &[u8], pairs: &[(&str, String)]) -> Result<Vec<u8>, TagError> {
    let bad = || TagError(BAD_WAV.into());
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(bad());
    }
    let (mut pos, mut found) = (12usize, None);
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        if !id.iter().all(|b| (0x20..0x7f).contains(b)) {
            break;
        }
        let end = pos + 8 + le32(&data[pos + 4..pos + 8]);
        if end > data.len() {
            return Err(bad());
        }
        if found.is_none() && id.eq_ignore_ascii_case(b"id3 ") {
            found = Some((pos, end));
        }
        pos = end + (end - pos) % 2;
    }
    let chunks_end = pos.min(data.len());
    let old_tag = found.map_or(&[][..], |(s, e)| &data[s + 8..e]);
    let edit = |_major: u8, frames: Vec<Frame>| put_frames(frames, pairs);
    let mut tag = embed::mp3_rewrite(old_tag, edit, LONG_WAV).map_err(|e| TagError(e.to_string()))?;
    let id = found.map_or(*b"id3 ", |(s, _)| [data[s], data[s + 1], data[s + 2], data[s + 3]]);
    let mut chunk = id.to_vec();
    chunk.extend_from_slice(&(tag.len() as u32).to_le_bytes());
    if tag.len() % 2 == 1 {
        tag.push(0);
    }
    chunk.extend_from_slice(&tag);
    let mut out = Vec::with_capacity(data.len() + chunk.len());
    let riff_end = match found {
        Some((s, e)) => {
            let e = (e + (e - s) % 2).min(chunks_end);
            out.extend_from_slice(&data[..s]);
            out.extend_from_slice(&chunk);
            out.extend_from_slice(&data[e..chunks_end]);
            out.len()
        }
        None => {
            out.extend_from_slice(&data[..chunks_end]);
            if out.len() % 2 == 1 {
                out.push(0);
            }
            out.extend_from_slice(&chunk);
            out.len()
        }
    };
    out.extend_from_slice(&data[chunks_end..]);
    let size = u32::try_from(riff_end - 8).map_err(|_| TagError(LONG_WAV.into()))?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Ok(out)
}

// -------------------------------------------------------------------- MP4 ---

#[derive(Clone, Copy, Debug)]
struct Atom {
    start: usize,
    body: usize,
    end: usize,
    kind: [u8; 4],
}

fn be32(b: &[u8]) -> u64 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as u64
}

/// The atoms between `from` and `to` (a few bytes left at the end, as QuickTime's
/// zero terminator, are not atoms).
fn atoms_in(data: &[u8], from: usize, to: usize) -> Result<Vec<Atom>, TagError> {
    let bad = || TagError(BAD_MP4.into());
    let mut out = vec![];
    let mut pos = from;
    while pos + 8 <= to {
        let small = be32(&data[pos..pos + 4]);
        let kind = [data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]];
        let (size, head) = match small {
            0 => ((to - pos) as u64, 8),
            1 => {
                if pos + 16 > to {
                    return Err(bad());
                }
                ((be32(&data[pos + 8..pos + 12]) << 32) | be32(&data[pos + 12..pos + 16]), 16)
            }
            n => (n, 8),
        };
        if size < head as u64 || size > (to - pos) as u64 {
            if small == 0 && kind == [0; 4] {
                break; // a terminator
            }
            return Err(bad());
        }
        out.push(Atom { start: pos, body: pos + head, end: pos + size as usize, kind });
        pos += size as usize;
    }
    Ok(out)
}

pub(crate) fn atom(kind: &[u8; 4], body: &[u8]) -> Result<Vec<u8>, TagError> {
    let size = u32::try_from(8 + body.len()).map_err(|_| TagError(TOO_BIG.into()))?;
    let mut out = size.to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    Ok(out)
}

/// An iTunes freeform item ("----" with mean "com.apple.iTunes", its name and UTF-8 data).
pub(crate) fn freeform(name: &str, value: &str) -> Result<Vec<u8>, TagError> {
    let mut mean = vec![0u8; 4];
    mean.extend_from_slice(b"com.apple.iTunes");
    let mut nm = vec![0u8; 4];
    nm.extend_from_slice(name.as_bytes());
    let mut d = vec![0, 0, 0, 1, 0, 0, 0, 0];
    d.extend_from_slice(value.as_bytes());
    let mut body = atom(b"mean", &mean)?;
    body.extend(atom(b"name", &nm)?);
    body.extend(atom(b"data", &d)?);
    atom(b"----", &body)
}

fn freeform_name(data: &[u8], a: &Atom) -> Option<String> {
    atoms_in(data, a.body, a.end)
        .ok()?
        .into_iter()
        .find(|c| &c.kind == b"name" && c.end >= c.body + 4)
        .map(|c| String::from_utf8_lossy(&data[c.body + 4..c.end]).into_owned())
}

/// The handler of an iTunes metadata atom.
fn hdlr_mdir() -> Result<Vec<u8>, TagError> {
    let mut b = vec![0u8; 8];
    b.extend_from_slice(b"mdir");
    b.extend_from_slice(b"appl");
    b.extend_from_slice(&[0u8; 9]);
    atom(b"hdlr", &b)
}

fn looks_like_kind(b: &[u8]) -> bool {
    b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ' || *c == 0xA9)
}

/// The bytes of a meta atom before its children: its version and flags (ISO and iTunes),
/// or none (QuickTime).
fn meta_skip(data: &[u8], a: &Atom) -> usize {
    if a.end >= a.body + 12 && data[a.body..a.body + 4] == [0, 0, 0, 0] && looks_like_kind(&data[a.body + 8..a.body + 12]) {
        4
    } else {
        0
    }
}

/// The body of the container `[body, end)` (whose first `skip` bytes are its own) with its
/// child `kind` replaced by `edit(Some(child))`, or `edit(None)` added after its children.
fn edit_child(
    data: &[u8],
    body: usize,
    end: usize,
    skip: usize,
    kind: &[u8; 4],
    edit: impl FnOnce(Option<Atom>) -> Result<Vec<u8>, TagError>,
) -> Result<Vec<u8>, TagError> {
    let kids = atoms_in(data, body + skip, end)?;
    let mut out = data[body..body + skip].to_vec();
    let mut edit = Some(edit);
    for k in &kids {
        if &k.kind == kind {
            if let Some(f) = edit.take() {
                out.extend(f(Some(*k))?);
                continue;
            }
        }
        out.extend_from_slice(&data[k.start..k.end]);
    }
    if let Some(f) = edit.take() {
        out.extend(f(None)?);
    }
    out.extend_from_slice(&data[kids.last().map_or(body + skip, |k| k.end)..end]);
    Ok(out)
}

/// Where the chunk offset tables (stco, co64) of every track are in a moov atom's bytes.
fn offset_tables(buf: &[u8], from: usize, to: usize, out: &mut Vec<Atom>) -> Result<(), TagError> {
    for a in atoms_in(buf, from, to)? {
        match &a.kind {
            b"trak" | b"mdia" | b"minf" | b"stbl" => offset_tables(buf, a.body, a.end, out)?,
            b"stco" | b"co64" => out.push(a),
            _ => {}
        }
    }
    Ok(())
}

/// Move every chunk offset at or after `from` by `delta` bytes.
fn shift_offsets(buf: &mut [u8], from: u64, delta: i64) -> Result<(), TagError> {
    let mut tables = vec![];
    offset_tables(buf, 8, buf.len(), &mut tables)?;
    for t in tables {
        let wide = &t.kind == b"co64";
        let width = if wide { 8 } else { 4 };
        if t.end < t.body + 8 {
            return Err(TagError(BAD_MP4.into()));
        }
        let n = be32(&buf[t.body + 4..t.body + 8]) as usize;
        if t.body + 8 + n * width > t.end {
            return Err(TagError(BAD_MP4.into()));
        }
        for i in 0..n {
            let at = t.body + 8 + i * width;
            let old = if wide { (be32(&buf[at..at + 4]) << 32) | be32(&buf[at + 4..at + 8]) } else { be32(&buf[at..at + 4]) };
            if old < from {
                continue;
            }
            let new = u64::try_from(old as i64 + delta).map_err(|_| TagError(BAD_MP4.into()))?;
            if wide {
                buf[at..at + 8].copy_from_slice(&new.to_be_bytes());
            } else {
                let v = u32::try_from(new).map_err(|_| TagError(TOO_BIG.into()))?;
                buf[at..at + 4].copy_from_slice(&v.to_be_bytes());
            }
        }
    }
    Ok(())
}

/// The MP4 file with the ReplayGain tags as iTunes freeform items.
pub fn mp4_with_tags(data: &[u8], pairs: &[(&str, String)]) -> Result<Vec<u8>, TagError> {
    mp4_edit(data, false, |mut items| {
        items.retain(|(kind, bytes)| {
            let whole = Atom { start: 0, body: 8, end: bytes.len(), kind: *kind };
            !(kind == b"----" && freeform_name(bytes, &whole).is_some_and(|n| is_key(&n)))
        });
        for (k, v) in pairs.iter().filter(|(_, v)| !v.is_empty()) {
            items.push((*b"----", freeform(&k.to_ascii_lowercase(), v)?));
        }
        Ok(items)
    })
}

/// An item of an ilst atom: its kind and all its bytes.
pub(crate) type Item = ([u8; 4], Vec<u8>);

/// The kind of metadata a meta atom holds ("mdir" iTunes', "mdta" QuickTime's keys).
fn meta_handler(data: &[u8], m: &Atom) -> Option<[u8; 4]> {
    let h = atoms_in(data, m.body + meta_skip(data, m), m.end).ok()?.into_iter().find(|a| &a.kind == b"hdlr")?;
    data.get(h.body + 8..h.body + 12).filter(|_| h.body + 12 <= h.end).map(|b| [b[0], b[1], b[2], b[3]])
}

/// The MP4 file with the items of its moov/udta/meta/ilst (made when missing) replaced by
/// `edit(items)`; the media data stays where it is and every chunk offset after the moov atom
/// moves with its new size.  `itunes`: only in a file whose metadata is iTunes' kind, as an
/// item called by its name means nothing in another (2.38.1).
pub(crate) fn mp4_edit(
    data: &[u8],
    itunes: bool,
    edit: impl FnOnce(Vec<Item>) -> Result<Vec<Item>, TagError>,
) -> Result<Vec<u8>, TagError> {
    let top = atoms_in(data, 0, data.len())?;
    if top.iter().any(|a| &a.kind == b"moof") {
        return Err(TagError(FRAGMENTED.into()));
    }
    let moovs: Vec<&Atom> = top.iter().filter(|a| &a.kind == b"moov").collect();
    let [moov] = moovs[..] else { return Err(TagError(BAD_MP4.into())) };
    let ilst = |old: Option<Atom>| -> Result<Vec<u8>, TagError> {
        let items = match old {
            Some(a) => atoms_in(data, a.body, a.end)?.iter().map(|i| (i.kind, data[i.start..i.end].to_vec())).collect(),
            None => vec![],
        };
        atom(b"ilst", &edit(items)?.into_iter().flat_map(|(_, bytes)| bytes).collect::<Vec<u8>>())
    };
    let meta = |old: Option<Atom>| -> Result<Vec<u8>, TagError> {
        match old {
            Some(m) if itunes && meta_handler(data, &m).is_some_and(|h| &h != b"mdir") => Err(TagError(BAD_MP4.into())),
            Some(m) => atom(b"meta", &edit_child(data, m.body, m.end, meta_skip(data, &m), b"ilst", ilst)?),
            None => {
                let mut b = vec![0u8; 4];
                b.extend(hdlr_mdir()?);
                b.extend(ilst(None)?);
                atom(b"meta", &b)
            }
        }
    };
    let udta = |old: Option<Atom>| -> Result<Vec<u8>, TagError> {
        match old {
            Some(u) => atom(b"udta", &edit_child(data, u.body, u.end, 0, b"meta", meta)?),
            None => atom(b"udta", &meta(None)?),
        }
    };
    let mut new_moov = atom(b"moov", &edit_child(data, moov.body, moov.end, 0, b"udta", udta)?)?;
    let delta = new_moov.len() as i64 - (moov.end - moov.start) as i64;
    if delta != 0 {
        shift_offsets(&mut new_moov, moov.end as u64, delta)?;
    }
    let mut out = Vec::with_capacity(data.len() + new_moov.len());
    out.extend_from_slice(&data[..moov.start]);
    out.extend_from_slice(&new_moov);
    out.extend_from_slice(&data[moov.end..]);
    Ok(out)
}

// ----------------------------------------------------------------- a file ---

/// Write `data` next to the file, let `check(copy)` look at it, and put it in the file's
/// place (keeping the file's permissions); the copy is removed on any failure.
pub(crate) fn replace_checked(path: &str, data: &[u8], check: impl FnOnce(&str) -> Result<(), TagError>) -> Result<(), TagError> {
    let folder = crate::paths::parent(&crate::paths::abspath(path));
    static N: AtomicUsize = AtomicUsize::new(0);
    let tmp = Path::new(&folder)
        .join(format!(".realhires-rg-{}-{}{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed), extension(&file_name(path))))
        .to_string_lossy()
        .into_owned();
    let res = (|| -> Result<(), TagError> {
        crate::keepfile::create(Path::new(&tmp), data).map_err(|e| TagError(e.to_string()))?;
        if let Ok(meta) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        check(&tmp)?;
        embed::rename_retrying(Path::new(&tmp), path).map_err(|e| TagError(e.to_string()))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// The arguments (after the program) that copy `src` to `dst` with the ReplayGain tags
/// set (and those with "" removed).
pub fn ffmpeg_args(src: &str, dst: &str, pairs: &[(&str, String)]) -> Vec<String> {
    let ext = ext_of(src);
    let spec = if tagedit::STREAM_TAGS.contains(&ext.as_str()) { "-metadata:s:a:0" } else { "-metadata" };
    let mut args: Vec<String> = [
        "-v", "error", "-nostdin", "-y", "-i", src, "-map", "0", "-c", "copy", "-map_metadata", "0", "-map_chapters",
        "0", "-fflags", "+bitexact",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (k, v) in pairs {
        args.push(spec.into());
        args.push(format!("{k}={v}"));
    }
    if tagedit::ID3_CHUNK.contains(&ext.as_str()) {
        args.extend(["-write_id3v2".to_string(), "1".to_string()]);
    }
    args.push(dst.into());
    args
}

/// Write the gains into the file (None: remove its ReplayGain tags); returns "native" or
/// "ffmpeg".  The file is replaced only when the written copy reads back right.
pub fn write_gains(path: &str, g: Option<&Gains>) -> Result<&'static str, TagError> {
    let pairs = tag_values(path, g);
    let want = expected(path, g);
    let reads_back = |copy: &str, why: &str| {
        if same_gains(&replaygain::read_tags(copy), &want) {
            Ok(())
        } else {
            Err(TagError(why.into()))
        }
    };
    let ext = ext_of(path);
    let native: Option<Result<Vec<u8>, TagError>> = {
        let read = || std::fs::read(path).map_err(|e| TagError(e.to_string()));
        match ext.as_str() {
            ".flac" => Some(read().and_then(|d| {
                embed::flac_rewrite(&d, |c| put_comments(c, &pairs), "The tags are too long for a FLAC file.").map_err(|e| TagError(e.to_string()))
            })),
            ".ogg" | ".oga" | ".opus" => read().map(|d| tagedit::ogg_rewrite(&d, |c| put_comments(c, &pairs)).ok()).transpose(),
            ".mp3" => read()
                .map(|d| embed::mp3_rewrite(&d, |_, f| put_frames(f, &pairs), "The tags are too long for an ID3 tag.").ok())
                .transpose(),
            ".wav" => Some(read().and_then(|d| wav_with_tags(&d, &pairs))),
            e if MP4.contains(&e) => Some(read().and_then(|d| mp4_with_tags(&d, &pairs))),
            _ => None,
        }
    };
    match native {
        Some(new) => {
            let new = new?;
            let mp4 = MP4.contains(&ext.as_str());
            replace_checked(path, &new, |copy| {
                if mp4 && tagedit::pcm_digest(copy)? != tagedit::pcm_digest(path)? {
                    return Err(TagError(AUDIO_CHANGED.into()));
                }
                reads_back(copy, READ_BACK)
            })?;
            Ok("native")
        }
        None => {
            let why = tagedit::cannot_edit(path);
            if !why.is_empty() {
                return Err(TagError(why));
            }
            tagedit::ffmpeg_replace_checked(path, |tmp| ffmpeg_args(path, tmp, &pairs), "ReplayGain", |copy| reads_back(copy, NOT_KEPT))?;
            Ok("ffmpeg")
        }
    }
}

/// One file written (or not).
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub path: String,
    pub ok: bool,
    /// the reason it failed (a full sentence), "" when written
    pub message: String,
}

/// Write each file's gains (None: remove them), keep the saved quality results and the
/// loudness the library knows (`measured`) for its new size and time, and update the
/// library.  Never fails; one outcome per file.  `progress(done, total, path)`.
pub fn write_all(
    items: &[(String, Option<Gains>, Option<Measured>)],
    cfg: Option<&Settings>,
    mut progress: impl FnMut(usize, usize, &str),
) -> Vec<Written> {
    let store = cfg.and_then(crate::store::open_store);
    let lib = crate::musiclib::Library::open(None).ok();
    let loud = LoudnessStore::open(None).ok();
    let n = items.len();
    let mut out = vec![];
    for (i, (path, g, m)) in items.iter().enumerate() {
        progress(i, n, path);
        let before = crate::store::stat(path).map_err(|e| TagError(e.to_string())).and_then(|st| {
            write_gains(path, g.as_ref())?;
            Ok(st)
        });
        match before {
            Ok((size, mtime)) => {
                let tags = crate::probe::probe(path).map(|i| i.tags).unwrap_or_default();
                if let Some(st) = &store {
                    st.retag_with(path, size, mtime, Some(&tags));
                }
                if let Some(lib) = &lib {
                    lib.retag(path, size, mtime);
                    lib.update_file(path);
                }
                // the loudness stays known under the file's new size and time (a file whose
                // tags were removed without a measurement is measured again when it is needed)
                if let (Some(loud), Some(m), Ok((size, mtime))) = (&loud, m, crate::store::stat(path)) {
                    let _ = loud.put(path, size, mtime, Some(m));
                }
                out.push(Written { path: path.clone(), ok: true, message: String::new() });
            }
            Err(e) => out.push(Written { path: path.clone(), ok: false, message: e.0 }),
        }
    }
    progress(n, n, "");
    out
}
