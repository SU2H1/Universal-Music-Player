//! ReplayGain (2.5): one loudness for every song, or for every album.  The port of
//! `realhires/replaygain.py`, which explains it; both give the same answers
//! (`tests/python_replaygain.json`).
//!
//! The gain comes from the song's tags (`REPLAYGAIN_*`, or Opus' `R128_*_GAIN`
//! plus 5 dB), else from the loudness the player measured itself with FFmpeg's
//! `ebur128` filter (−18 LUFS minus the integrated loudness; an album's loudness
//! is the duration-weighted mean power of its measured songs).  `choose()` makes
//! the decision, `volume_filter()` is the FFmpeg filter the engine puts first in
//! a song's chain, `row_text()` is the Playback info window's row, and
//! `LoudnessStore` is the table `loudness` of `library.sqlite`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use crate::json::{self, Value};
use crate::musiclib::Track;

pub const OFF: &str = "Off";
pub const TRACK: &str = "Track";
pub const ALBUM: &str = "Album";
/// The choices of the setting `replaygain`.
pub const MODES: [&str; 3] = [OFF, TRACK, ALBUM];
pub const REFERENCE_LUFS: f64 = -18.0;
pub const R128_OFFSET_DB: f64 = 5.0;
pub const SILENCE_LUFS: f64 = -70.0;
pub const MIN_GAIN_DB: f64 = -60.0;
pub const MAX_GAIN_DB: f64 = 24.0;
pub const PREAMP_MIN_DB: f64 = -12.0;
pub const PREAMP_MAX_DB: f64 = 12.0;
pub const MEASURE_VERSION: i64 = 1;

pub const TAGS: &str = "tags";
pub const MEASURED: &str = "measured";
pub const NOT_KNOWN: &str = "No gain known for this song yet";
pub const NOT_PLAYING: &str = "Nothing is playing";
pub const NO_ALBUM_GAIN: &str = "This song has no album gain.";
/// The Bit-perfect line's reason.
pub const CHANGES: &str = "ReplayGain is on, so the samples are changed.";
pub const NO_METER: &str = "This FFmpeg has no ebur128 filter, so the player cannot measure loudness itself.";

pub fn clean_mode(mode: &str) -> &'static str {
    MODES.iter().copied().find(|m| *m == mode).unwrap_or(OFF)
}

fn source_text(source: &str) -> &str {
    match source {
        TAGS => "from the song's tags",
        MEASURED => "measured by the player",
        other => other,
    }
}

// ------------------------------------------------------------------ numbers ---

const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

/// A plain decimal number ("-6.48", "+3", ".5", "−2.1"): an optional sign, digits
/// and at most one point; None for anything else.
pub fn parse_number(text: &str) -> Option<f64> {
    let s = text.trim_matches(&SPACE[..]).replace('−', "-");
    let body = s.strip_prefix('+').or_else(|| s.strip_prefix('-')).unwrap_or(&s);
    if body.is_empty() || body.chars().count() > 24 || body.matches('.').count() > 1 {
        return None;
    }
    if !body.chars().all(|c| c.is_ascii_digit() || c == '.') || !body.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse::<f64>().ok()
}

/// A gain tag in dB: "-6.48 dB", "+3.20dB", "-6.48" (None beyond ±100 dB).
pub fn parse_gain(text: &str) -> Option<f64> {
    let s = text.trim_matches(&SPACE[..]);
    let s = ["dB", "db", "DB", "Db"].iter().find_map(|u| s.strip_suffix(u)).unwrap_or(s);
    parse_number(s).filter(|v| (-100.0..=100.0).contains(v))
}

/// A peak tag (1.0 = full scale; None when it is not a number above 0).
pub fn parse_peak(text: &str) -> Option<f64> {
    parse_number(text).filter(|v| *v > 0.0 && *v <= 100.0)
}

/// An R128_*_GAIN tag (a whole number of 1/256 dB towards −23 LUFS) as a ReplayGain dB.
pub fn parse_r128(text: &str) -> Option<f64> {
    let s = text.trim_matches(&SPACE[..]);
    let body = s.strip_prefix('+').or_else(|| s.strip_prefix('-')).unwrap_or(s);
    if body.is_empty() || body.chars().count() > 6 || !body.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse::<i64>().ok().map(|n| n as f64 / 256.0 + R128_OFFSET_DB)
}

/// Rounded to two decimals (halves up), the same way in both versions.
pub fn round2(x: f64) -> f64 {
    (x * 100.0 + 0.5).floor() / 100.0
}

/// Rounded down to two decimals (after rounding to four).
pub fn floor2(x: f64) -> f64 {
    ((x * 10000.0 + 0.5).floor() / 100.0).floor() / 100.0
}

/// A linear peak (1.0 = full scale) in dBFS.
pub fn db_of_peak(peak: f64) -> f64 {
    20.0 * peak.log10()
}

/// "−6.48 dB", "+2.00 dB", "0.00 dB".
pub fn fmt_db(db: f64) -> String {
    let sign = if db < -0.005 {
        "−"
    } else if db > 0.005 {
        "+"
    } else {
        ""
    };
    format!("{sign}{:.2} dB", db.abs())
}

// --------------------------------------------------------------------- tags ---

/// What a song's tags say (None: not there, or not a number).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TagGain {
    pub track_gain: Option<f64>,
    /// linear, 1.0 = full scale
    pub track_peak: Option<f64>,
    pub album_gain: Option<f64>,
    pub album_peak: Option<f64>,
}

impl TagGain {
    pub fn any(&self) -> bool {
        self.track_gain.is_some() || self.album_gain.is_some()
    }
}

fn lower_map(tags: &[(String, String)]) -> HashMap<String, String> {
    let mut sorted: Vec<&(String, String)> = tags.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = HashMap::new();
    for (k, v) in sorted {
        out.entry(k.to_ascii_lowercase()).or_insert_with(|| v.clone());
    }
    out
}

/// The gains and peaks in a file's tags (and, for what those lack, its audio
/// stream's): the REPLAYGAIN_* tags in any case, else the R128_*_GAIN ones.
pub fn from_tags(tags: &[(String, String)], stream_tags: &[(String, String)]) -> TagGain {
    let maps = [lower_map(tags), lower_map(stream_tags)];
    let find = |name: &str, parse: fn(&str) -> Option<f64>| -> Option<f64> {
        maps.iter().find_map(|m| m.get(name).and_then(|v| parse(v)))
    };
    let gain = |kind: &str| {
        find(&format!("replaygain_{kind}_gain"), parse_gain).or_else(|| find(&format!("r128_{kind}_gain"), parse_r128))
    };
    TagGain {
        track_gain: gain("track"),
        track_peak: find("replaygain_track_peak", parse_peak),
        album_gain: gain("album"),
        album_peak: find("replaygain_album_peak", parse_peak),
    }
}

pub fn tags_args(path: &str) -> Vec<String> {
    ["-v", "error", "-select_streams", "a:0", "-show_entries", "format_tags:stream_tags", "-of", "json", path]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn string_pairs(v: Option<&Value>) -> Vec<(String, String)> {
    v.and_then(Value::as_object)
        .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
        .unwrap_or_default()
}

/// `from_tags()` of what ffprobe printed for `tags_args()`.
pub fn tags_of_probe(text: &str) -> TagGain {
    let Ok(data) = json::parse(text) else { return TagGain::default() };
    if data.as_object().is_none() {
        return TagGain::default();
    }
    let file_tags = string_pairs(data.get("format").filter(|f| f.as_object().is_some()).and_then(|f| f.get("tags")));
    let first = data.get("streams").and_then(Value::as_array).and_then(|a| a.first()).filter(|s| s.as_object().is_some());
    let stream_tags = string_pairs(first.and_then(|s| s.get("tags")));
    from_tags(&file_tags, &stream_tags)
}

/// The ReplayGain tags of a file (ffprobe); nothing when it cannot be read.
pub fn read_tags(path: &str) -> TagGain {
    // 2.28: given up after `TAGS_LIMIT`, so a file that never answers cannot hold up the work
    let mut cmd = crate::probe::command(crate::probe::tool("ffprobe"));
    cmd.args(tags_args(path));
    match crate::probe::output_within(&mut cmd, TAGS_LIMIT) {
        Ok(Some(o)) if o.status.success() => tags_of_probe(&String::from_utf8_lossy(&o.stdout)),
        Ok(None) => {
            crate::applog::warning("loudness", &format!("{path}: its tags could not be read within {} s; skipped.", TAGS_LIMIT.as_secs()));
            TagGain::default()
        }
        _ => TagGain::default(),
    }
}

/// 2.28: how long reading a song's tags may take.
pub const TAGS_LIMIT: Duration = Duration::from_secs(30);

/// 2.28 (the user's report of 2026-12-10, the measurement standing still at one song): how
/// long measuring a song may take before FFmpeg is ended and the song skipped: a minute, plus
/// a quarter of the song's length (FFmpeg measures far faster than the song plays, even at
/// low priority); 30 minutes when the length is not known.
pub fn measure_limit(duration: f64) -> Duration {
    if duration > 0.0 && duration.is_finite() {
        Duration::from_secs_f64(60.0 + duration.min(86_400.0) / 4.0)
    } else {
        Duration::from_secs(1800)
    }
}

// ------------------------------------------------------------- measurements ---

/// What the player measured: the integrated loudness (LUFS), the true peak (dBFS)
/// and the length measured (seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    pub lufs: f64,
    pub peak_db: Option<f64>,
    pub duration: f64,
}

impl Measured {
    pub fn silent(&self) -> bool {
        !(self.lufs > SILENCE_LUFS)
    }
}

/// −18 LUFS minus the loudness; None for silence.
pub fn gain_from_loudness(lufs: f64) -> Option<f64> {
    if !(lufs > SILENCE_LUFS) {
        return None;
    }
    Some(round2(REFERENCE_LUFS - lufs))
}

/// An album from its measured songs: the mean power, each song weighted by its
/// length (songs without a length count as the others' average, silent songs not
/// at all), the highest peak, and the lengths together.
pub fn album_measured(songs: &[Measured]) -> Option<Measured> {
    let good: Vec<&Measured> = songs.iter().filter(|s| !s.silent()).collect();
    if good.is_empty() {
        return None;
    }
    let lengths: Vec<f64> = good.iter().map(|s| s.duration).filter(|d| *d > 0.0).collect();
    let mut sum = 0.0;
    for d in &lengths {
        sum += d;
    }
    let default = if lengths.is_empty() { 1.0 } else { sum / lengths.len() as f64 };
    let (mut total, mut power) = (0.0, 0.0);
    for s in &good {
        let w = if s.duration > 0.0 { s.duration } else { default };
        total += w;
        power += w * 10f64.powf(s.lufs / 10.0);
    }
    let peak = good.iter().filter_map(|s| s.peak_db).fold(None, |m: Option<f64>, p| Some(m.map_or(p, |m| m.max(p))));
    Some(Measured { lufs: round2(10.0 * (power / total).log10()), peak_db: peak, duration: round2(sum) })
}

/// Everything known about a song's loudness.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Known {
    pub tags: TagGain,
    /// the song
    pub measured: Option<Measured>,
    /// its album (`album_measured()`)
    pub album: Option<Measured>,
}

/// The gain a song is played with.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    /// what FFmpeg applies
    pub gain_db: f64,
    /// "track" or "album"
    pub kind: &'static str,
    /// TAGS or MEASURED
    pub source: &'static str,
    /// the pre-amp it includes
    pub preamp_db: f64,
    /// what it was before "Prevent clipping" lowered it
    pub lowered_from: Option<f64>,
    /// Album was asked for, but only a track gain is known
    pub fallback: bool,
}

/// The gain for a song, or None (the setting is off, or nothing is known).
pub fn choose(mode: &str, known: Option<&Known>, preamp_db: f64, prevent_clipping: bool) -> Option<Applied> {
    if mode != TRACK && mode != ALBUM {
        return None;
    }
    let known = known?;
    let t = &known.tags;
    let track_peak = t.track_peak.map(db_of_peak);
    let album_peak = t.album_peak.map(db_of_peak).or(track_peak);
    let mut found: Option<(f64, Option<f64>, &'static str, &'static str)> = None;
    if let (true, Some(g)) = (mode == ALBUM, t.album_gain) {
        found = Some((g, album_peak, "album", TAGS));
    } else if let Some(g) = t.track_gain {
        found = Some((g, track_peak, "track", TAGS));
    } else if let Some(g) = t.album_gain {
        found = Some((g, album_peak, "album", TAGS));
    }
    if found.is_none() {
        let album_gain = known.album.and_then(|a| gain_from_loudness(a.lufs));
        let song_gain = known.measured.and_then(|m| gain_from_loudness(m.lufs));
        if let (true, Some(g)) = (mode == ALBUM, album_gain) {
            found = Some((g, known.album.and_then(|a| a.peak_db), "album", MEASURED));
        } else if let Some(g) = song_gain {
            found = Some((g, known.measured.and_then(|m| m.peak_db), "track", MEASURED));
        }
    }
    let (base, peak_db, kind, source) = found?;
    let pre = if preamp_db.is_nan() { 0.0 } else { PREAMP_MAX_DB.min(preamp_db).max(PREAMP_MIN_DB) };
    let mut gain = round2(MAX_GAIN_DB.min(base + pre).max(MIN_GAIN_DB));
    let mut lowered = None;
    if let (true, Some(peak)) = (prevent_clipping, peak_db) {
        let limit = floor2(-peak);
        if gain > limit {
            lowered = Some(gain);
            gain = limit.max(MIN_GAIN_DB);
        }
    }
    Some(Applied { gain_db: gain, kind, source, preamp_db: round2(pre), lowered_from: lowered, fallback: mode == ALBUM && kind == "track" })
}

/// The FFmpeg filter that applies the gain (in double precision), the first of a
/// song's chain; None when there is nothing to apply (no gain, or exactly 0 dB).
pub fn volume_filter(applied: Option<&Applied>) -> Option<String> {
    let a = applied?;
    if a.gain_db.abs() < 0.005 {
        return None;
    }
    Some(format!("volume={:.2}dB:precision=double", a.gain_db))
}

/// Whether the gain changes the song's samples.
pub fn changes(applied: Option<&Applied>) -> bool {
    volume_filter(applied).is_some()
}

/// The Playback info's ReplayGain row.
pub fn row_text(mode: &str, applied: Option<&Applied>, playing: bool) -> String {
    if mode != TRACK && mode != ALBUM {
        return OFF.into();
    }
    if !playing {
        return NOT_PLAYING.into();
    }
    let Some(a) = applied else { return NOT_KNOWN.into() };
    let head = format!(
        "{} gain {} ({})",
        if a.kind == "album" { "Album" } else { "Track" },
        fmt_db(a.gain_db),
        source_text(a.source)
    );
    let mut more: Vec<String> = vec![];
    if a.fallback {
        more.push(NO_ALBUM_GAIN.into());
    }
    if a.preamp_db.abs() >= 0.005 {
        more.push(format!("The pre-amp of {} is included.", fmt_db(a.preamp_db)));
    }
    if let Some(from) = a.lowered_from {
        more.push(format!("Lowered from {} to prevent clipping.", fmt_db(from)));
    }
    if more.is_empty() {
        head
    } else {
        format!("{head}. {}", more.join(" "))
    }
}

// ----------------------------------------------------------- FFmpeg's meter ---

/// What this FFmpeg's ebur128 filter can do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Meter {
    pub present: bool,
    /// the option peak=true (the true peak)
    pub peak: bool,
    /// framelog=quiet (else "verbose" keeps the per-frame lines away)
    pub quiet: bool,
}

/// `Meter` from what `ffmpeg -h filter=ebur128` prints.
pub fn meter_of_help(text: &str) -> Meter {
    if !text.contains("ebur128 AVOptions") {
        return Meter::default();
    }
    let words: Vec<&str> = text.lines().filter_map(|l| l.split_whitespace().next()).collect();
    let has = |w: &str| words.contains(&w);
    Meter { present: true, peak: has("peak") && has("true"), quiet: has("framelog") && has("quiet") }
}

/// The ebur128 filter of the FFmpeg in use (asked once).
pub fn meter() -> Meter {
    static METER: OnceLock<Meter> = OnceLock::new();
    *METER.get_or_init(|| {
        let out = crate::probe::command(crate::probe::tool("ffmpeg"))
            .args(["-hide_banner", "-h", "filter=ebur128"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output();
        match out {
            Ok(o) => meter_of_help(&String::from_utf8_lossy(&o.stdout)),
            Err(_) => Meter::default(),
        }
    })
}

/// The filter chain that measures a song: a mono song is copied to both channels
/// first (as it is played), then ebur128 with what this FFmpeg has; without its
/// true peak, volumedetect gives the highest sample.
pub fn measure_filter(m: &Meter, channels: u32) -> String {
    let mut parts: Vec<String> = vec![];
    if channels == 1 {
        parts.push("pan=stereo|c0=c0|c1=c0".into());
    }
    let log = format!("framelog={}", if m.quiet { "quiet" } else { "verbose" });
    parts.push(if m.peak { format!("ebur128=peak=true:{log}") } else { format!("ebur128={log}") });
    if !m.peak {
        parts.push("volumedetect".into());
    }
    parts.join(",")
}

pub fn measure_args(path: &str, m: &Meter, channels: u32) -> Vec<String> {
    let filter = measure_filter(m, channels);
    ["-hide_banner", "-nostdin", "-nostats", "-v", "info", "-threads", "1", "-i", path, "-map", "0:a:0", "-vn", "-af", &filter, "-f", "null", "-"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// (integrated loudness in LUFS, peak in dBFS) from FFmpeg's log: the last ebur128
/// "Summary:" with its "I: … LUFS" line and its "Peak: … dBFS" line; without one,
/// volumedetect's "max_volume: … dB".  None when the log holds no summary.
pub fn parse_measurement(log: &str) -> Option<(f64, Option<f64>)> {
    let text = log.replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let start = lines.iter().rposition(|l| l.contains("Summary:"))?;
    let mut lufs: Option<f64> = None;
    let mut have_lufs = false;
    let mut peak: Option<f64> = None;
    for ln in &lines[start + 1..] {
        let words: Vec<&str> = ln.split_whitespace().collect();
        if words.len() >= 3 && words[0] == "I:" && words[2] == "LUFS" && !have_lufs {
            lufs = parse_number(words[1]);
            have_lufs = true;
        } else if words.len() >= 3 && words[0] == "Peak:" && words[2] == "dBFS" && peak.is_none() {
            peak = parse_number(words[1]);
        }
    }
    if !have_lufs {
        return None;
    }
    if peak.is_none() {
        for ln in &lines {
            let words: Vec<&str> = ln.split_whitespace().collect();
            if let Some(at) = words.iter().position(|w| *w == "max_volume:") {
                if at + 2 < words.len() && words[at + 2] == "dB" {
                    peak = parse_number(words[at + 1]);
                }
            }
        }
    }
    let lufs = match lufs {
        Some(l) if l >= SILENCE_LUFS => l,
        _ => SILENCE_LUFS,
    };
    Some((lufs, peak))
}

/// A song could not be measured (the message is a full sentence).
#[derive(Clone, Debug, PartialEq)]
pub struct MeasureError(pub String);

impl std::fmt::Display for MeasureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Measure a whole song with FFmpeg, below normal priority.
pub fn measure(path: &str, duration: f64, channels: u32) -> Result<Measured, MeasureError> {
    let m = meter();
    if !m.present {
        return Err(MeasureError(NO_METER.into()));
    }
    let limit = measure_limit(duration);
    let out = crate::probe::output_within(&mut crate::moods::low_priority_command(&measure_args(path, &m, channels)), limit)
        .map_err(|e| {
            crate::applog::error("loudness", &format!("{path} could not be measured: FFmpeg could not be started: {e}"));
            MeasureError(format!("FFmpeg could not be started: {e}"))
        })?;
    // 2.28: a song FFmpeg did not finish in time is skipped, and the log says which
    let Some(out) = out else {
        let why = format!("FFmpeg did not finish measuring it within {} s, so it was skipped", limit.as_secs());
        crate::applog::warning("loudness", &format!("{path} could not be measured: {why}."));
        return Err(MeasureError(format!("{why}.")));
    };
    let log = String::from_utf8_lossy(&out.stderr);
    let got = if out.status.success() { parse_measurement(&log) } else { None };
    match got {
        Some((lufs, peak_db)) => Ok(Measured { lufs, peak_db, duration: round2(duration.max(0.0)) }),
        None => {
            let last = log.trim().lines().filter(|l| !l.trim().is_empty()).last().map(str::trim).unwrap_or("no result");
            // 2.6 (12): with FFmpeg's whole output
            crate::applog::error(
                "loudness",
                &format!("{path} could not be measured: The song could not be measured: {last}\n{}", log.trim()),
            );
            Err(MeasureError(format!("The song could not be measured: {last}")))
        }
    }
}

// ---------------------------------------------------------------- the table ---

const TABLE: &str = "CREATE TABLE IF NOT EXISTS loudness (path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, \
                     lufs REAL, peak_db REAL, duration REAL, tagged INTEGER, version INTEGER)";

/// The table `loudness` of library.sqlite: one row per song looked at.  A song
/// whose tags hold a gain is not measured: its row has `tagged` 1 and no
/// loudness.  One per thread.
pub struct LoudnessStore {
    db: rusqlite::Connection,
}

impl LoudnessStore {
    pub fn open(path: Option<&Path>) -> rusqlite::Result<LoudnessStore> {
        let path = path.map(Path::to_path_buf).unwrap_or_else(crate::musiclib::default_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let db = rusqlite::Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(30))?;
        db.execute(TABLE, [])?;
        Ok(LoudnessStore { db })
    }

    /// Keep a measurement; `m` None: the song has a gain in its tags and was not measured.
    pub fn put(&self, path: &str, size: i64, mtime_ns: i64, m: Option<&Measured>) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO loudness VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                path,
                size,
                mtime_ns,
                m.map(|m| m.lufs),
                m.and_then(|m| m.peak_db),
                m.map_or(0.0, |m| m.duration),
                if m.is_none() { 1 } else { 0 },
                MEASURE_VERSION
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, path: &str) -> Option<Measured> {
        self.db
            .query_row("SELECT lufs, peak_db, duration FROM loudness WHERE path = ? AND tagged = 0", [path], |r| {
                Ok(measured_of_row(r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .ok()
            .flatten()
    }

    /// Every measured song.
    pub fn all(&self) -> HashMap<String, Measured> {
        let mut out = HashMap::new();
        if let Ok(mut st) = self.db.prepare("SELECT path, lufs, peak_db, duration FROM loudness WHERE tagged = 0") {
            if let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, measured_of_row(r.get(1)?, r.get(2)?, r.get(3)?)))) {
                for (p, m) in rows.flatten() {
                    if let Some(m) = m {
                        out.insert(p, m);
                    }
                }
            }
        }
        out
    }

    /// The tracks not looked at yet, changed since, or looked at by an older
    /// MEASURE_VERSION, in the order given.
    pub fn todo(&self, tracks: &[Track]) -> Vec<Track> {
        let mut known: HashMap<String, (i64, i64, i64)> = HashMap::new();
        if let Ok(mut st) = self.db.prepare("SELECT path, size, mtime_ns, version FROM loudness") {
            if let Ok(rows) = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get::<_, Option<i64>>(1)?.unwrap_or(-1), r.get::<_, Option<i64>>(2)?.unwrap_or(-1), r.get::<_, Option<i64>>(3)?.unwrap_or(0)),
                ))
            }) {
                for (p, k) in rows.flatten() {
                    known.insert(p, k);
                }
            }
        }
        let done = |t: &Track| known.get(&t.path).is_some_and(|(size, mtime, version)| (*size, *mtime) == (t.size, t.mtime_ns) && *version >= MEASURE_VERSION);
        tracks.iter().filter(|t| !done(t)).cloned().collect()
    }

    /// Whether the song was looked at as its file is now: what `todo()` leaves out, asked again
    /// for one song.
    pub fn is_done(&self, t: &Track) -> bool {
        self.db
            .prepare_cached("SELECT 1 FROM loudness WHERE path = ?1 AND size = ?2 AND mtime_ns = ?3 AND version >= ?4")
            .and_then(|mut st| st.exists(rusqlite::params![t.path, t.size, t.mtime_ns, MEASURE_VERSION]))
            .unwrap_or(false)
    }

    /// (songs measured, songs left alone because their tags hold a gain).
    pub fn counts(&self) -> (usize, usize) {
        self.db
            .query_row("SELECT SUM(tagged = 0), SUM(tagged = 1) FROM loudness", [], |r| {
                Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0) as usize, r.get::<_, Option<i64>>(1)?.unwrap_or(0) as usize))
            })
            .unwrap_or((0, 0))
    }

    pub fn forget(&self) -> usize {
        self.db.execute("DELETE FROM loudness", []).unwrap_or(0)
    }
}

fn measured_of_row(lufs: Option<f64>, peak_db: Option<f64>, duration: Option<f64>) -> Option<Measured> {
    lufs.map(|lufs| Measured { lufs, peak_db, duration: duration.unwrap_or(0.0) })
}

// ------------------------------------------------------ the background job ---

/// Between two songs, so the job stays in the background.
pub const PAUSE: Duration = Duration::from_millis(50);

/// Look at the tracks that need it, one at a time: a song whose tags hold a gain is
/// only noted, every other one is measured and its result saved at once.
/// `progress(done, total, path, measured)` after each song (measured None for a
/// tagged song, for one that could not be measured: that one is tried again next time, and for
/// one whose loudness came in from another computer since the start, which is not measured
/// again).  Returns (measured, tagged, failed).
pub fn run_measurement(
    tracks: &[Track],
    store: &LoudnessStore,
    stop: Option<&AtomicBool>,
    progress: &mut dyn FnMut(usize, usize, &str, Option<&Measured>),
    pause: Duration,
    measure_song: &dyn Fn(&str, f64, u32) -> Result<Measured, MeasureError>,
    tags_of: &dyn Fn(&str) -> TagGain,
) -> (usize, usize, usize) {
    let todo = store.todo(tracks);
    let (mut done, mut tagged, mut failed) = (0, 0, 0);
    let stopped = || stop.is_some_and(|s| s.load(Ordering::Relaxed));
    // 2.28: the log says when a measurement starts and ends (the user's report: nothing showed
    // where it stood still); each song that fails or is skipped is logged by `measure()`
    if !todo.is_empty() {
        crate::applog::info("loudness", &format!("Measuring the loudness of {} songs.", todo.len()));
    }
    let started = std::time::Instant::now();
    for (i, t) in todo.iter().enumerate() {
        if stopped() {
            break;
        }
        // 2.50.3: another computer's loudness may have been taken in since (`librarydata`)
        if store.is_done(t) {
            progress(i + 1, todo.len(), &t.path, None);
            continue;
        }
        let mut m: Option<Measured> = None;
        if tags_of(&t.path).any() {
            if store.put(&t.path, t.size, t.mtime_ns, None).is_ok() {
                tagged += 1;
            } else {
                failed += 1;
            }
        } else {
            let channels = if t.channels > 0 { t.channels as u32 } else { 2 };
            match measure_song(&t.path, t.duration.max(0.0), channels) {
                Ok(got) if store.put(&t.path, t.size, t.mtime_ns, Some(&got)).is_ok() => {
                    done += 1;
                    m = Some(got);
                }
                _ => failed += 1,
            }
        }
        progress(i + 1, todo.len(), &t.path, m.as_ref());
        if !pause.is_zero() && !stopped() {
            std::thread::sleep(pause);
        }
    }
    if !todo.is_empty() {
        let how = if stopped() { "Stopped measuring loudness" } else { "Finished measuring loudness" };
        crate::applog::info(
            "loudness",
            &format!(
                "{how} after {} s: {done} measured, {tagged} with ReplayGain tags, {failed} could not be measured.",
                started.elapsed().as_secs()
            ),
        );
    }
    (done, tagged, failed)
}
