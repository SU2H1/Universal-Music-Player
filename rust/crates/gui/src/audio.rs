//! The player's audio engine (2.0), as `docs/player-spec.md` describes it.
//!
//! FFmpeg decodes each song to 32-bit float stereo at the output rate; a
//! decoder thread keeps about two seconds of it in `Buffer`, and the output
//! callback (cpal, or a timer thread for the "null" output that tests and
//! machines without a sound device use) takes it from there, runs the
//! equalizer (`realhires::eq::EqProcessor`) and the volume, and reports when a
//! song's first and last samples are heard.  For gapless playback the decoder
//! goes straight on with the next song (`set_next`) when it has the same output
//! rate, so no silence comes between them.
//!
//! Bit-perfect playback (`set_bit_perfect`, 2.1): FFmpeg decodes without `-ar`
//! and without filters (only `pan` copies a mono song to both channels), the
//! gain is exactly 1, and the device is opened at the song's rate in the format
//! `realhires::bitperfect::plan()` picks from what it offers: WASAPI exclusive
//! mode (`audio_wasapi.rs`) on Windows, the ALSA hardware device through cpal on
//! Linux, and on macOS the device at the song's rate (cpal's CoreAudio backend
//! sets the device's nominal rate).  The floats become the device's integers
//! exactly (`bitperfect::int_sample`, in `render_ints()`).  On Windows (2.38) an
//! ASIO driver chosen as the output device ("ASIO: <driver>", `audio_asio`) is used
//! instead of WASAPI, for the normal path and for bit-perfect playback alike.  Since 2.3 the
//! equalizer is not bypassed: when it is on, `render_ints()` runs it in 64-bit
//! float and turns the result into the device's integers with TPDF dither of
//! ±1 LSB (`bitperfect::dithered_int_sample`), clamped; with the equalizer off
//! the output stays bit-exact.  When the device cannot be had, the song plays
//! through the normal path and `OutputInfo::bit_perfect` says why.  Gapless
//! joins only songs with the same rate and format.
//!
//! ReplayGain, resampling, the output format and dither (2.5): `filter_chain()`
//! assembles a song's FFmpeg filters in the order of the spec (ReplayGain, mono
//! to stereo, the resampler; the equalizer runs in the callback, and the DSP
//! chain of item 11 comes after the equalizer), `set_replaygain()`,
//! `set_resampling()`, `set_output_format()` and `set_dither()` take the
//! settings, and for an integer device `render_ints()` rounds exactly the
//! samples that are still the file's own and dithers every other one
//! (`realhires::dither::Dither`), also with bit-perfect playback when the device's
//! format does not hold the song.  A ReplayGain change works out the gain of the
//! song playing in a thread (`start_regain()`: ffprobe may read its tags), and
//! `Engine::poll()`, which the player calls every frame, restarts the song at its
//! position when its level changes.
//!
//! The DSP chain (2.5, item 11a): `set_dsp()` takes the chain the app built from its
//! components (`realhires::dspchain::Active`); it runs inside the song's FFmpeg decode
//! after the equalizer, so while it is on the equalizer runs in FFmpeg too, before it
//! (`Stages::eq`, `Segment::eq_ffmpeg`: the callback then leaves those frames to FFmpeg's
//! equalizer), and natively in the callback as before otherwise.  A change of the chain,
//! or of the equalizer while the chain is on, restarts the song at its position once the
//! changes stop for `RESTART_DELAY` (`poll()`).  A chain FFmpeg refuses plays the song
//! without it and says why (`OutputInfo::dsp_error`).
//!
//! The VST plugins (2.5, item 11c): `set_vst()` takes the app's `realhires::vsthost::Rack`;
//! the plugins that are on process each decoded block in the decoder thread, after FFmpeg's
//! chain and before the callback's volume and dither (`decode_from()`).  While one is on, the
//! equalizer runs in FFmpeg (as for the DSP chain), so that it comes before them, and the
//! samples count as changed (dither for an integer device; the Bit-perfect line names them).
//!
//! Writing the songs it plays (2.5): FFmpeg keeps the song it decodes open while it
//! waits for the buffer to empty (a paused song: for as long as it is paused), and the
//! next song too once the decoder has gone on with it for a gapless join.  On Windows such
//! a file cannot be replaced or renamed, so the engine registers a release hook with
//! `realhires::embed::add_release_hook()`: a write that is refused because the file is in
//! use asks it to let go (`release_file()`, in the writer's thread), the engine stops
//! every FFmpeg that reads the file (`Files`), starts none for it until the write is over,
//! and then takes it up again: `Engine::poll()` starts the song heard at the position
//! heard, paused or playing as before, with the next song set to follow again (`Retake`;
//! the window is woken for it through `set_waker()`).
//!
//! A transition to another song at a chosen second (2.42): `audio/transition.rs`.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Read};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use realhires::audioout;
use realhires::bitperfect::{self, Access, Format, Mode, Plan, Song};
use realhires::dither::{self, Dither};
use realhires::dspchain::{self, Active};
use realhires::eq::{EqProcessor, EqState};
use realhires::replaygain::{self, Applied, Measured, TagGain};
use realhires::playerror;
use realhires::vsthost::{self, Rack};
use realhires::probe::{command, tool};
use realhires::{n_, tr};

mod transition; // 2.42: going over to another song at a chosen second
use transition::Transition;

/// The engine always works in stereo.
pub const CHANNELS: usize = 2;
const BLOCK_FRAMES: usize = 4096;
const AHEAD_SECONDS: f64 = 2.0;
/// The longest a decoder waits for a write that asked the engine to let go of its file.
const HOLD_MAX: Duration = Duration::from_secs(30);
/// 2.5: changes of the DSP chain (or of the equalizer while it runs in FFmpeg) within this
/// time restart FFmpeg once (Python `EQ_RESTART_DELAY_S`).
const RESTART_DELAY: Duration = Duration::from_millis(80);
/// `REALHIRES_AUDIO_BACKEND=null` plays into a timer instead of a sound device.
pub const BACKEND_ENV: &str = "REALHIRES_AUDIO_BACKEND";

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The first sample of a song (not of a seek within it) was heard.
    Started { token: u64, path: String },
    /// Its last sample was heard; `chained` when the next song follows gaplessly.  `end`
    /// (2.38.2): how its decoder ended, for a song that may have ended early.
    Ended { token: u64, path: String, chained: bool, end: End },
    /// The song could not be played (2.6, 1z): `message` is one of `playerror::SENTENCES`
    /// (English; the LCD translates it), `entry` the time of its log entry ("" when nothing
    /// was logged), which a click on the message opens.
    Failed { token: u64, path: String, message: String, entry: String },
    /// The output device failed (unplugged, taken away).
    OutputError(String),
    /// 2.50.2: the output device chosen in Settings (`chosen`) isn't connected, so the sound goes
    /// to `to` (`missing`); or it is there again and the sound goes to it.
    OutputDevice { chosen: String, to: String, missing: bool },
    /// 2.42: the song of a transition (its token) cannot be played, so the song playing goes on:
    /// `message` and `entry` as for `Failed`.
    TransitionFailed { token: u64, message: String, entry: String },
}

/// 2.38.2: how a song's decoder ended (the player knows the song's length and says so when it
/// ended early, which was silent).
#[derive(Clone, Debug, PartialEq)]
pub struct End {
    /// the second of the song its last sample is at
    pub at: f64,
    /// FFmpeg ended without an error
    pub ok: bool,
    /// what FFmpeg said
    pub errors: String,
    /// sound effects ran in FFmpeg, which may change a song's length
    pub effects: bool,
}

impl Default for End {
    fn default() -> End {
        End { at: f64::INFINITY, ok: true, errors: String::new(), effects: false }
    }
}

/// What the Playback info window shows about the output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputInfo {
    pub device: String,
    /// 2.50.2: the device chosen in Settings when it isn't connected, so that the sound goes to
    /// `device` instead ("": it does, or the system's default is chosen)
    pub missing: String,
    /// 2.50.2: a TV or monitor, which stays at one rate (`steady_rate_of()`)
    pub steady: bool,
    pub rate: u32,
    pub channels: u16,
    /// what the device gets: "32-bit float", "24-bit integer in 32-bit"
    pub format: String,
    /// 2.34.1: with bit-perfect playback on the device for this app alone, the integer bits
    /// of the song playing (0: float, lossy, or the normal path), so Playback info can say
    /// that a 16-bit song sent in 32-bit words is padded with zeros
    pub song_bits: u32,
    /// The song's rate when FFmpeg converts it to `rate`.
    pub resampled_from: Option<u32>,
    pub soxr: bool,
    /// the sample format the device is opened with
    pub sample_format: Format,
    /// the Playback info's "Bit-perfect" line ("Off", "Yes: …", "No: …")
    pub bit_perfect: String,
    /// 2.5: the ReplayGain row (`replaygain::row_text()`), and the gain applied in dB
    pub replaygain: String,
    pub replaygain_db: Option<f64>,
    /// the Resampling row (`audioout::resampling_text()`)
    pub resampling: String,
    /// why the device does not get the format `output_format` asks for ("" when it does)
    pub format_note: String,
    /// the setting `dither` in use
    pub dither: String,
    /// 2.5: what FFmpeg said when it refused the DSP chain ("" when it did not)
    pub dsp_error: String,
    /// 2.6 (1e): the song being heard ("" when none), whose own equalizer the row names
    pub path: String,
    /// 2.15 (item 14): the path the song takes, for the fidelity score (`fidelity::Facts`; the
    /// app adds the volume, the song's format and its Quality Check verdict)
    pub facts: realhires::fidelity::Facts,
}

/// 2.15 (item 14): what processes the sound of the song playing (`Engine::processing()`).
#[derive(Clone)]
pub struct Processing {
    /// the rate the stages run at (the output's)
    pub rate: u32,
    /// the equalizer heard (None: off)
    pub eq: Option<EqState>,
    /// the DSP chain's FFmpeg filter (None: off, or refused)
    pub dsp: Option<String>,
    /// the engine's VST plugins and their version (`Rack::version()`, changed by every change)
    pub vst: Option<(Arc<Rack>, u64)>,
    /// the add-ons that process the sound, by name
    pub addons: Vec<String>,
}

impl PartialEq for Processing {
    fn eq(&self, other: &Self) -> bool {
        let same_vst = match (&self.vst, &other.vst) {
            (None, None) => true,
            (Some((a, va)), Some((b, vb))) => Arc::ptr_eq(a, b) && va == vb,
            _ => false,
        };
        self.rate == other.rate && self.eq == other.eq && self.dsp == other.dsp && same_vst && self.addons == other.addons
    }
}

impl Processing {
    /// Whether anything that can be measured is on (the equalizer, the chain, the plugins).
    pub fn measurable(&self) -> bool {
        self.eq.is_some() || self.dsp.is_some() || self.vst.is_some()
    }
}

/// The measured loudness of a song and of its album, for songs without ReplayGain
/// tags (given by the app; the decoder thread calls it).
pub type LoudnessSource = Arc<dyn Fn(&str) -> (Option<Measured>, Option<Measured>) + Send + Sync>;

/// The 2.5 settings the engine plays with (the settings' defaults).
#[derive(Clone, Debug, PartialEq)]
struct AudioSettings {
    replaygain: String,
    preamp_db: f64,
    prevent_clipping: bool,
    quality: String,
    resample_to: String,
    output_format: String,
}

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings {
            replaygain: replaygain::OFF.into(),
            preamp_db: 0.0,
            prevent_clipping: true,
            quality: audioout::DEFAULT_QUALITY.into(),
            resample_to: audioout::RESAMPLE_AUTO.into(),
            output_format: audioout::FLOAT32.into(),
        }
    }
}

pub(crate) enum Item {
    Begin(u64),
    Audio(Vec<f32>, usize),
    Finish(u64, bool, End),
    /// a song that could not be played: its sentence and the time of its log entry (1z)
    Fail(u64, String, String),
}

#[derive(Default)]
pub(crate) struct Buffer {
    items: VecDeque<Item>,
    frames: usize,
    gen: u64,
}

/// Songs with the same key play one after the other on the open device:
/// rate, sample format, device channels, and whether bit-perfect playback has
/// the device for itself.
type OutKey = (u32, Format, u16, bool);

#[derive(Clone)]
struct Segment {
    id: u64,
    token: u64,
    path: String,
    start: f64,
    rate: u32,
    song: Song,
    /// the bit-perfect decision for this song (None: the setting is off)
    plan: Option<Plan>,
    /// decoded without -ar (bit-perfect at the song's own rate)
    native: bool,
    announce: bool,
    /// 2.5: the ReplayGain it is played with (set by the decoder thread before it decodes)
    gain: Option<Applied>,
    /// its samples are no longer the file's own when they reach the callback (ReplayGain,
    /// resampling, or integers that do not fit the device's format): dithered for an integer device
    changed: bool,
    /// the rate `resample_to` asked for when it was opened (0: none)
    fixed: u32,
    /// the ReplayGain settings (`Shared::rg_version`) `gain` was worked out for (None: not yet)
    rg_version: Option<u64>,
    /// 2.5: the equalizer runs in FFmpeg before the DSP chain (the callback leaves it out)
    eq_ffmpeg: bool,
}

/// 2.5: the gain of the song playing after a ReplayGain change, worked out in a thread
/// (ffprobe may read the song's tags, which must never happen on the window's thread);
/// `Engine::poll()` applies it.
struct Regain {
    /// the ReplayGain settings it is for (`Shared::rg_version`)
    version: u64,
    /// the segment it is for
    seg: u64,
    gain: Option<Applied>,
}

/// The threads working out a ReplayGain change, and the answer of the last one.
#[derive(Default)]
struct Regains {
    busy: usize,
    answer: Option<Regain>,
}

#[derive(Clone)]
struct Next {
    path: String,
    song: Song,
    /// how the open output would play it (it chains only when equal to the output's)
    key: OutKey,
    plan: Option<Plan>,
    native: bool,
    /// 2.42: crossfade into it instead (`transition::Crossfade`; None: gaplessly)
    crossfade: Option<transition::Crossfade>,
}

pub(crate) struct Shared {
    buf: Mutex<Buffer>,
    paused: AtomicBool,
    gain_bits: AtomicU32,
    eq: Mutex<(u64, EqState)>,
    /// bit-perfect playback: gain exactly 1 (0 when muted); the equalizer is dithered (2.3)
    bit_perfect: AtomicBool,
    heard_seg: AtomicU64,
    heard_frames: AtomicU64,
    segments: Mutex<Vec<Segment>>,
    events: Mutex<Vec<Event>>,
    next: Mutex<Option<Next>>,
    gapless: AtomicBool,
    ids: AtomicU64,
    /// 2.5: ReplayGain, the resampler's quality, the fixed rate and the output format
    settings: Mutex<AudioSettings>,
    /// the setting `dither`: 0 Off, 1 TPDF, 2 Noise shaping
    dither_mode: AtomicU8,
    /// the seed of the next output's dither (0: from the clock; tests set one)
    dither_seed: AtomicU64,
    loudness: Mutex<Option<LoudnessSource>>,
    /// the ReplayGain tags read so far: path → ((modification time, size), tags)
    tag_cache: Mutex<HashMap<String, ((u128, u64), TagGain)>>,
    /// whether the samples being taken now were changed on their way (`Segment::changed`)
    heard_changed: AtomicBool,
    /// whether FFmpeg ran the equalizer on the samples being taken now (`Segment::eq_ffmpeg`)
    heard_eq_ffmpeg: AtomicBool,
    /// 2.5: the DSP chain, and what FFmpeg said when it refused it
    dsp: Mutex<DspSlot>,
    /// 2.5 (11c): the VST plugins (None: off)
    vst: Mutex<Option<Arc<Rack>>>,
    /// 2.7 (item 6, second batch): the add-ons that process the sound, after the VST plugins (None: none)
    addon_audio: Mutex<Option<Arc<realhires::addons::AudioChain>>>,
    /// 2.56: the samples decoded last, for the add-ons that show the sound
    tap: crate::soundtap::SoundTap,
    /// 2.6 (1e): the songs with an equalizer of their own: path -> None (Off) or the preset
    song_eq: Mutex<HashMap<String, Option<EqState>>>,
    /// bumped by every change of the ReplayGain settings
    rg_version: AtomicU64,
    regains: Mutex<Regains>,
    /// 2.5: the FFmpeg processes decoding now, and the files a write asked the engine to let go of
    files: Mutex<Files>,
    files_changed: Condvar,
    /// the segment `Engine::start()` began last (the song heard before its first sample is taken)
    started_seg: AtomicU64,
    /// the song to take up again after a write let go of it (`Engine::poll()` starts it)
    retake: Mutex<Option<Retake>>,
    /// wakes the window, so that `Engine::poll()` runs (`Engine::set_waker()`)
    waker: Mutex<Option<Waker>>,
    /// how often a write made the engine let go of a song (tests)
    releases: AtomicU64,
    /// 2.30 (issue #13 1bt): the buffer underruns and overruns the output reported, which only
    /// go into the log (`stream_error()`)
    glitches: Mutex<Glitches>,
    /// Android (issue #13 item 9): an output that went away is opened again on the device music
    /// plays on now (`stream_error()`, `Engine::reroute()`), instead of stopping the song
    reroute: AtomicBool,
    /// when the output reported that its device went away (`Engine::poll()` reroutes after
    /// `REROUTE_AFTER`)
    lost: Mutex<Option<Instant>>,
    /// 2.42: the transition to another song asked for (None: none)
    transition: Mutex<Option<Transition>>,
    /// 2.38.2: the open output has failed (`output_failed()`), so it takes no more audio and the
    /// next song opens a new one (`Engine::open_for()`)
    dead: AtomicBool,
    /// 2.50.2: when the system moved the open output to another device (`Engine::follow_default()`)
    moved: Mutex<Option<Instant>>,
}

/// 2.50.2: how long after the system moved the output to another device the song is opened again
/// on it: a device plugged in or taken away makes several such changes in a row.
const MOVED_AFTER: Duration = Duration::from_millis(500);

/// Android (issue #13 item 9): how long the engine waits before it opens an output that went
/// away again, so that the pause Android asks for when headphones are pulled out
/// (`PlaybackService`, ACTION_AUDIO_BECOMING_NOISY) comes first and the song does not blare from
/// the speaker for a moment.
const REROUTE_AFTER: Duration = Duration::from_millis(400);

/// Android: an output that goes away again after `REROUTE_MOST` reroutes within `REROUTE_WITHIN`
/// has failed for good (a device that cannot be opened), and the song stops with the output's
/// error.
const REROUTE_WITHIN: Duration = Duration::from_secs(10);
const REROUTE_MOST: usize = 3;

/// 2.30 (1bt): the output's hiccups so far, and when the log was told last.
#[derive(Default)]
pub(crate) struct Glitches {
    pub(crate) count: u64,
    /// those since the last log entry
    unlogged: u64,
    logged: Option<Instant>,
}

/// 2.30 (1bt): the least time between two log entries about the output's hiccups.
const GLITCH_LOG_EVERY: Duration = Duration::from_secs(60);

/// Wakes the window (egui's `request_repaint`).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// 2.5: the DSP chain the engine runs (None: off or empty), and FFmpeg's words when it
/// refused it (the songs then play without it until the chain is changed).
#[derive(Default)]
struct DspSlot {
    active: Option<Active>,
    refused: String,
}

impl DspSlot {
    /// The chain FFmpeg runs: not one it refused.
    fn used(&self) -> Option<&Active> {
        self.active.as_ref().filter(|_| self.refused.is_empty())
    }
}

/// 2.5: an FFmpeg process decoding `path` (`key`: `file_key()`).
struct Decoding {
    id: u64,
    key: String,
    #[cfg_attr(not(test), allow(dead_code))]
    path: String,
    child: Arc<Mutex<Child>>,
}

#[derive(Default)]
struct Files {
    decoding: Vec<Decoding>,
    /// file key → the writes that asked the engine to let go of it and are not over yet
    held: HashMap<String, usize>,
}

/// The song heard when a write made the engine let go of it, to go on with once the file
/// is written (`release_file()`, `Engine::poll()`).
struct Retake {
    /// the generation the release made (a newer one: the window played something else)
    gen: u64,
    path: String,
    pos: f64,
    token: u64,
    song: Song,
    /// the song the decoder had already gone on with gaplessly (it follows again)
    chained: Option<(String, Song)>,
}

/// How the engine compares the path of a song it decodes with a path being written.
fn file_key(path: &str) -> String {
    let p = realhires::paths::abspath(path);
    if cfg!(windows) {
        p.to_lowercase()
    } else {
        p
    }
}

/// The release hook (`realhires::embed::add_release_hook()`), called in the thread of a
/// write that was refused because `path` is in use: stop every FFmpeg of the engine that
/// reads it, start none for it until the write is over, and return what takes it up again
/// then.  The song heard (whether it, or the next song the decoder went on with, has the
/// file) stops in a new generation at the position heard; once the file is written it is
/// read again (Fix changes it) and `Engine::poll()` starts it there, paused or playing as
/// before, with the next song set to follow.  None when no decoder has the file open.
fn release_file(shared: &Arc<Shared>, path: &str) -> Option<realhires::embed::FileRelease> {
    let key = file_key(path);
    let victims: Vec<Arc<Mutex<Child>>> = {
        let mut files = shared.files.lock().unwrap();
        let v: Vec<_> = files.decoding.iter().filter(|d| d.key == key).map(|d| d.child.clone()).collect();
        if v.is_empty() {
            return None;
        }
        *files.held.entry(key.clone()).or_insert(0) += 1;
        v
    };
    shared.releases.fetch_add(1, Ordering::Relaxed);
    let retake = {
        let mut buf = shared.buf.lock().unwrap();
        let heard = shared.heard_seg.load(Ordering::Relaxed);
        let base = if heard != 0 { heard } else { shared.started_seg.load(Ordering::Relaxed) };
        let crossing = |token: u64| shared.transition.lock().unwrap().as_ref().is_some_and(|t| t.token == token);
        let retake = {
            let segs = shared.segments.lock().unwrap();
            segs.iter().position(|s| s.id == base && base != 0).map(|i| {
                let s = &segs[i];
                let pos = if heard == s.id && s.rate > 0 {
                    s.start + shared.heard_frames.load(Ordering::Relaxed) as f64 / s.rate as f64
                } else {
                    s.start
                };
                // (segments after the song heard were chained from it by its decoder)
                // (2.42: not the song of a transition, which is still set and comes again)
                let chained = segs[i + 1..].iter().find(|n| n.token != s.token).filter(|_| !crossing(s.token)).map(|n| (n.path.clone(), n.song));
                Retake { gen: 0, path: s.path.clone(), pos, token: s.token, song: s.song, chained }
            })
        };
        buf.gen += 1;
        buf.items.clear();
        buf.frames = 0;
        retake.map(|r| Retake { gen: buf.gen, ..r })
    };
    for child in &victims {
        let mut c = child.lock().unwrap();
        let _ = c.kill();
        let _ = c.wait();
    }
    let weak = Arc::downgrade(shared);
    Some(Box::new(move || {
        let Some(shared) = weak.upgrade() else { return };
        {
            let mut files = shared.files.lock().unwrap();
            match files.held.get_mut(&key) {
                Some(n) if *n > 1 => *n -= 1,
                _ => {
                    files.held.remove(&key);
                }
            }
        }
        shared.files_changed.notify_all();
        let Some(mut r) = retake else { return };
        if shared.buf.lock().unwrap().gen != r.gen {
            return; // something else was played meanwhile
        }
        r.path = realhires::embed::where_now(&r.path); // 2.63: Fix may have made a .m4a of it
        let probed = song_of_file(&r.path); // read again: the write may have changed it (Fix)
        if probed.rate > 0 {
            r.song = probed;
        }
        *shared.retake.lock().unwrap() = Some(r);
        let waker = shared.waker.lock().unwrap().clone();
        if let Some(wake) = waker {
            wake();
        }
    }))
}

impl Shared {
    fn new_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The open output has failed (`e`: its words): the window stops the song and says so
    /// (`Event::OutputError`), and the next song opens the output again.
    pub(crate) fn output_failed(&self, e: &str) {
        self.dead.store(true, Ordering::Relaxed);
        self.events.lock().unwrap().push(Event::OutputError(tr!("The audio output failed: {e}.", e = e.trim().trim_end_matches('.'))));
    }

    /// Whether the song is paused (the output then plays silence).
    #[cfg(windows)]
    pub(crate) fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    fn dither(&self) -> dither::Mode {
        match self.dither_mode.load(Ordering::Relaxed) {
            0 => dither::Mode::Off,
            2 => dither::Mode::Shaped,
            _ => dither::Mode::Tpdf,
        }
    }

    /// The ReplayGain tags of a file (ffprobe, remembered until the file changes).
    fn tags(&self, path: &str) -> TagGain {
        let Ok(meta) = std::fs::metadata(path) else { return TagGain::default() };
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let stamp = (mtime, meta.len());
        if let Some((s, tags)) = self.tag_cache.lock().unwrap().get(path) {
            if *s == stamp {
                return *tags;
            }
        }
        #[cfg(test)]
        tests::TAG_READS.lock().unwrap().push((std::thread::current().id(), path.to_string()));
        let tags = replaygain::read_tags(path);
        let mut cache = self.tag_cache.lock().unwrap();
        if cache.len() > 512 {
            cache.clear();
        }
        cache.insert(path.to_string(), (stamp, tags));
        tags
    }

    /// The ReplayGain `path` is played with as the settings are now (None: none): from
    /// its tags, else from what the app measured (the song's and its album's loudness).
    fn gain_for(&self, path: &str) -> Option<Applied> {
        let (mode, preamp, prevent) = {
            let s = self.settings.lock().unwrap();
            (s.replaygain.clone(), s.preamp_db, s.prevent_clipping)
        };
        if mode == replaygain::OFF {
            return None;
        }
        let tags = self.tags(path);
        let (mut measured, mut album) = (None, None);
        if !tags.any() {
            let source = self.loudness.lock().unwrap().clone();
            if let Some(f) = source {
                (measured, album) = f(path);
            }
        }
        replaygain::choose(&mode, Some(&replaygain::Known { tags, measured, album }), preamp, prevent)
    }

    fn segment(&self, id: u64) -> Option<Segment> {
        self.segments.lock().unwrap().iter().find(|s| s.id == id).cloned()
    }

    /// 2.5 (11c): the VST plugins that process the songs (None: off, or none is on and loaded).
    fn vst_used(&self) -> Option<Arc<Rack>> {
        let rack = self.vst.lock().unwrap().clone()?;
        rack.active().then_some(rack)
    }

    /// 2.7 (item 6, second batch): whether add-ons process the songs.
    fn addons_used(&self) -> bool {
        self.addon_audio.lock().unwrap().as_ref().is_some_and(|c| !c.names().is_empty())
    }

    /// The decoded samples outside FFmpeg: the VST plugins, then the add-ons.
    fn outside_ffmpeg(&self) -> bool {
        self.vst_used().is_some() || self.addons_used()
    }
}

/// Work out in a thread the gain the segment `seg` (playing `path`) gets with the
/// ReplayGain settings of `version`; `Engine::poll()` applies the answer.
fn start_regain(shared: &Arc<Shared>, seg: u64, path: String, version: u64) {
    shared.regains.lock().unwrap().busy += 1;
    let worker = shared.clone();
    let started = std::thread::Builder::new().name("player-replaygain".into()).spawn(move || {
        let gain = worker.gain_for(&path); // ffprobe may read the tags
        let mut r = worker.regains.lock().unwrap();
        r.busy -= 1;
        if worker.rg_version.load(Ordering::SeqCst) == version {
            r.answer = Some(Regain { version, seg, gain });
        }
    });
    if started.is_err() {
        shared.regains.lock().unwrap().busy -= 1;
    }
}

/// What the output callback keeps between calls.
pub(crate) struct RenderState {
    eq: EqProcessor,
    eq_version: u64,
    scratch: Vec<f32>,
    /// the samples in 64-bit float, after the equalizer and the volume, before they become integers
    wide: Vec<f64>,
    /// per frame of `scratch`: 0 no audio (silence), 1 the file's own samples, 2 changed on the way
    flags: Vec<u8>,
    /// per frame of `scratch`: FFmpeg ran the equalizer on it already (2.5, the DSP chain is on)
    eq_done: Vec<bool>,
    /// the dither of this output (2.5: TPDF or noise shaping, `realhires::dither`)
    dither: Dither,
}

impl RenderState {
    pub(crate) fn new(shared: &Shared, rate: u32) -> RenderState {
        let (version, state) = shared.eq.lock().unwrap().clone();
        let seed = match shared.dither_seed.load(Ordering::Relaxed) {
            0 => std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) ^ 0x5DEE_CE66_D1CE_4E5B,
            seed => seed,
        };
        RenderState {
            eq: EqProcessor::new(&state, rate as f64, CHANNELS),
            eq_version: version,
            scratch: vec![],
            wide: vec![],
            flags: vec![],
            eq_done: vec![],
            dither: Dither::new(seed, CHANNELS),
        }
    }

    /// The equalizer as it is set now (taken over between callbacks, never waited for).
    fn update_eq(&mut self, shared: &Shared) {
        if let Ok(eq) = shared.eq.try_lock() {
            if eq.0 != self.eq_version {
                self.eq.set(&eq.1);
                self.eq_version = eq.0;
            }
        }
    }
}

/// Take the stereo frames that are due into `st.scratch` (silence where nothing is).
fn take_due(shared: &Shared, st: &mut RenderState, frames: usize) {
    st.scratch.clear();
    st.scratch.resize(frames * CHANNELS, 0.0);
    st.flags.clear();
    st.flags.resize(frames, 0);
    st.eq_done.clear();
    st.eq_done.resize(frames, shared.heard_eq_ffmpeg.load(Ordering::Relaxed));
    if !shared.paused.load(Ordering::Relaxed) {
        let mut filled = 0usize;
        let mut buf = shared.buf.lock().unwrap();
        while filled < frames {
            let Some(item) = buf.items.front_mut() else { break };
            match item {
                Item::Audio(data, pos) => {
                    let n = ((data.len() - *pos) / CHANNELS).min(frames - filled);
                    st.scratch[filled * CHANNELS..(filled + n) * CHANNELS]
                        .copy_from_slice(&data[*pos..*pos + n * CHANNELS]);
                    *pos += n * CHANNELS;
                    let flag = if shared.heard_changed.load(Ordering::Relaxed) { 2 } else { 1 };
                    st.flags[filled..filled + n].fill(flag);
                    st.eq_done[filled..filled + n].fill(shared.heard_eq_ffmpeg.load(Ordering::Relaxed));
                    filled += n;
                    shared.heard_frames.fetch_add(n as u64, Ordering::Relaxed);
                    if *pos >= data.len() {
                        buf.items.pop_front();
                    }
                    buf.frames = buf.frames.saturating_sub(n);
                }
                _ => {
                    let item = buf.items.pop_front().unwrap();
                    marker(shared, item);
                }
            }
        }
        // markers right after the last sample (a song's end) are due now too
        while matches!(buf.items.front(), Some(Item::Finish(..)) | Some(Item::Fail(..))) {
            let item = buf.items.pop_front().unwrap();
            marker(shared, item);
        }
    }
}

/// Run the equalizer in the callback on the frames FFmpeg has not run it on (2.5: while
/// the DSP chain is on, FFmpeg runs it before the chain).
fn native_eq<T>(eq: &mut EqProcessor, eq_done: &[bool], samples: &mut [T], run: impl Fn(&mut EqProcessor, &mut [T])) {
    if !eq_done.iter().any(|d| *d) {
        run(eq, samples);
        return;
    }
    let mut f = 0;
    while f < eq_done.len() {
        let skip = eq_done[f];
        let mut end = f;
        while end < eq_done.len() && eq_done[end] == skip {
            end += 1;
        }
        if !skip {
            run(eq, &mut samples[f * CHANNELS..end * CHANNELS]);
        }
        f = end;
    }
}

/// The gain of what is due: the volume, or with bit-perfect playback exactly 1 (0 when muted).
fn render_gain(shared: &Shared) -> f32 {
    let gain = f32::from_bits(shared.gain_bits.load(Ordering::Relaxed));
    if shared.bit_perfect.load(Ordering::Relaxed) {
        if gain > 0.0 {
            1.0
        } else {
            0.0
        }
    } else {
        gain
    }
}

/// Fill `out` (interleaved, `dev_channels` per frame; channels after the first
/// two stay silent) with what is due, as floats: the equalizer and the gain (with
/// bit-perfect playback a gain of exactly 1, and the equalizer only when it is on).
pub(crate) fn render(shared: &Shared, st: &mut RenderState, out: &mut [f32], dev_channels: usize) {
    let dev_channels = dev_channels.max(1);
    let frames = out.len() / dev_channels;
    take_due(shared, st, frames);
    let gain = render_gain(shared);
    st.update_eq(shared);
    native_eq(&mut st.eq, &st.eq_done, &mut st.scratch, |eq, x| eq.process(x));
    for (f, frame) in out.chunks_exact_mut(dev_channels).enumerate() {
        let l = (st.scratch[f * 2] * gain).clamp(-1.0, 1.0);
        let r = (st.scratch[f * 2 + 1] * gain).clamp(-1.0, 1.0);
        if dev_channels == 1 {
            frame[0] = 0.5 * (l + r);
        } else {
            frame[0] = l;
            frame[1] = r;
            for x in frame[2..].iter_mut() {
                *x = 0.0;
            }
        }
    }
}

/// Fill `out` with what is due as the integers of `format` (I16, I24 or I32 at the
/// container's scale): the equalizer (in 64-bit float), then the gain (the spec's order:
/// ReplayGain, equalizer, DSP chain, VST, volume, dither, as in `render()`), then the
/// rounding.  Samples that are still the file's own (no ReplayGain, resampling or
/// equalizer, full volume, a format that holds them) are rounded exactly
/// (`dither::round_sample`, as `bitperfect::int_sample`), so the device gets the
/// file's integers; every other sample gets the dither of the setting (`Shared::dither`:
/// TPDF or noise shaping, rounding alone when it is off).  Silence is never dithered.
pub(crate) fn render_ints(shared: &Shared, st: &mut RenderState, out: &mut [i32], dev_channels: usize, format: Format) {
    let dev_channels = dev_channels.max(1);
    let frames = out.len() / dev_channels;
    take_due(shared, st, frames);
    let gain = render_gain(shared) as f64;
    st.update_eq(shared);
    let eq_on = st.eq.is_active() && gain > 0.0;
    st.wide.clear();
    st.wide.extend(st.scratch.iter().map(|x| *x as f64));
    if eq_on {
        native_eq(&mut st.eq, &st.eq_done, &mut st.wide, |eq, x| eq.process_f64(x));
    }
    if gain != 1.0 {
        for x in st.wide.iter_mut() {
            *x *= gain;
        }
    }
    let bits = format.container_bits();
    let mode = shared.dither();
    for (f, frame) in out.chunks_exact_mut(dev_channels).enumerate() {
        let flag = st.flags[f];
        // every sample of audio was changed here: by the equalizer, or by the volume
        let all = (eq_on && !st.eq_done[f]) || gain != 1.0;
        let dithered = mode != dither::Mode::Off && gain > 0.0 && (flag == 2 || (flag == 1 && all));
        let mut lr = [0i32; 2];
        for (c, v) in lr.iter_mut().enumerate() {
            let x = st.wide[f * CHANNELS + c];
            *v = if dithered { st.dither.sample(x, c, bits, mode) } else { dither::round_sample(x, bits) };
        }
        if dev_channels == 1 {
            frame[0] = ((lr[0] as i64 + lr[1] as i64) / 2) as i32;
        } else {
            frame[0] = lr[0];
            frame[1] = lr[1];
            for x in frame[2..].iter_mut() {
                *x = 0;
            }
        }
    }
}

fn marker(shared: &Shared, item: Item) {
    let event = match item {
        Item::Begin(id) => {
            shared.heard_seg.store(id, Ordering::Relaxed);
            shared.heard_frames.store(0, Ordering::Relaxed);
            let seg = shared.segment(id);
            shared.heard_changed.store(seg.as_ref().is_some_and(|s| s.changed), Ordering::Relaxed);
            shared.heard_eq_ffmpeg.store(seg.as_ref().is_some_and(|s| s.eq_ffmpeg), Ordering::Relaxed);
            match seg {
                Some(s) if s.announce => Some(Event::Started { token: s.token, path: s.path }),
                _ => None,
            }
        }
        Item::Finish(id, chained, end) => {
            shared.segment(id).map(|s| Event::Ended { token: s.token, path: s.path, chained, end })
        }
        Item::Fail(id, message, entry) => {
            shared.segment(id).map(|s| Event::Failed { token: s.token, path: s.path, message, entry })
        }
        Item::Audio(..) => None,
    };
    if let Some(e) = event {
        shared.events.lock().unwrap().push(e);
    }
}

pub fn has_soxr() -> bool {
    realhires::fix::has_soxr()
}

/// The first line of `ffmpeg -version`, for the Playback info.
pub fn ffmpeg_version() -> String {
    static V: OnceLock<String> = OnceLock::new();
    V.get_or_init(|| {
        command(tool("ffmpeg"))
            .arg("-version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .and_then(|o| String::from_utf8_lossy(&o.stdout).lines().next().map(str::to_string))
            .unwrap_or_default()
    })
    .clone()
}

/// What bit-perfect playback needs to know about a file (ffprobe; rate 0 when unreadable).
pub fn song_of_file(path: &str) -> Song {
    match realhires::probe::probe(path) {
        Ok(i) => Song {
            rate: i.sample_rate,
            channels: i.channels,
            bits: i.claimed_bits.unwrap_or(0),
            is_float: i.is_float,
            is_lossy: i.is_lossy,
        },
        Err(_) => Song::default(),
    }
}

/// What a song's FFmpeg decode is given: everything `filter_chain()` needs.
#[derive(Clone, Debug, Default)]
pub struct Stages {
    /// a mono song (it is copied to both channels)
    pub mono: bool,
    pub song_rate: u32,
    pub out_rate: u32,
    /// bit-perfect at the song's own rate: no `-ar`, the samples as they are
    pub native: bool,
    /// the ReplayGain the song is played with (2.5)
    pub gain: Option<Applied>,
    /// the setting `resampler_quality`
    pub quality: String,
    /// 2.5: the equalizer's FFmpeg filters, while the DSP chain is on (it runs before it)
    pub eq: Option<String>,
    /// 2.5: the DSP chain's filter text (`dspchain::Active::filter()`)
    pub dsp: Option<String>,
    /// 2.5 (11c): VST plugins process the decoded samples (outside FFmpeg)
    pub vst: bool,
}

impl Stages {
    /// The stages of a song without ReplayGain, at the default quality.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn plain(song_rate: u32, out_rate: u32, mono: bool, native: bool) -> Stages {
        Stages { mono, song_rate, out_rate, native, gain: None, quality: audioout::DEFAULT_QUALITY.into(), eq: None, dsp: None, vst: false }
    }

    fn resampled(&self) -> bool {
        !self.native && self.song_rate != 0 && self.song_rate != self.out_rate
    }

    /// Whether the song's samples are changed on their way (ReplayGain, the resampler, the
    /// equalizer, the DSP chain or the VST plugins; a mono song's copy to both channels is not).
    pub fn changes(&self) -> bool {
        replaygain::changes(self.gain.as_ref()) || self.resampled() || self.eq.is_some() || self.dsp.is_some() || self.vst
    }
}

/// A song's `-af` chain.  This is the one place where the stages of the signal path
/// that run inside FFmpeg are put together, in the order of the spec:
///
/// 1. ReplayGain (`replaygain::volume_filter()`, the song's first filter);
/// 2. a mono song copied to both channels;
/// 3. the resampler, when the output runs at another rate (`audioout::resample_filter()`);
/// 4. the equalizer: in this app it runs natively in the output callback
///    (`render()`/`render_ints()`), except while the DSP chain is on: then it runs
///    here (`Stages::eq`, `dspchain::eq_filter()`), before the chain;
/// 5. the DSP chain (2.5 item 11a, `Stages::dsp`);
/// 6. (item 11c: the VST plugins come after the chain, in the decoder thread: `decode_from()`.)
///
/// The output conversion follows outside FFmpeg's filters: `decode_args_for()` asks for
/// 32-bit float stereo, and the callback applies the volume and, for an integer
/// device, the dither (`render_ints()`).
pub fn filter_chain(st: &Stages) -> Vec<String> {
    let mut filters: Vec<String> = vec![];
    if let Some(f) = replaygain::volume_filter(st.gain.as_ref()) {
        filters.push(f);
    }
    if st.mono {
        filters.push("pan=stereo|c0=c0|c1=c0".into());
    }
    if st.resampled() {
        filters.push(audioout::resample_filter(st.out_rate, &st.quality, has_soxr()));
    }
    if let Some(eq) = &st.eq {
        filters.push("aformat=sample_fmts=dbl".into());
        filters.push(eq.clone());
    }
    if let Some(dsp) = &st.dsp {
        filters.push(dsp.clone());
    }
    filters
}

/// The FFmpeg arguments that decode `path` from `start` seconds for the engine.
pub fn decode_args_for(path: &str, start: f64, st: &Stages) -> Vec<String> {
    let mut args: Vec<String> =
        ["-nostdin", "-hide_banner", "-v", "error"].iter().map(|s| s.to_string()).collect();
    if start > 0.0 {
        args.extend(["-ss".into(), format!("{start:.3}")]);
    }
    args.extend(["-i".into(), path.into(), "-map".into(), "0:a:0".into(), "-vn".into()]);
    let filters = filter_chain(st);
    if !filters.is_empty() {
        args.extend(["-af".into(), filters.join(",")]);
    }
    args.extend(["-ac".to_string(), "2".to_string()]);
    if !st.native {
        args.extend(["-ar".to_string(), st.out_rate.to_string()]);
    }
    args.extend(["-f", "f32le", "-acodec", "pcm_f32le", "pipe:1"].iter().map(|s| s.to_string()));
    args
}

/// `decode_args_for()` without ReplayGain, at the default resampling quality.
/// `native` (bit-perfect at the song's own rate): no `-ar`, the samples as they are.
#[cfg_attr(not(test), allow(dead_code))]
pub fn decode_args(path: &str, start: f64, song_rate: u32, out_rate: u32, mono: bool, native: bool) -> Vec<String> {
    decode_args_for(path, start, &Stages::plain(song_rate, out_rate, mono, native))
}

struct Job {
    seg: Segment,
    gen: u64,
    mono: bool,
    key: OutKey,
}

impl Job {
    /// How this song is processed (called in the decoder thread before it decodes: the
    /// ReplayGain comes from the tags, which ffprobe reads).  It also notes on the
    /// segment what the Playback info and the dither need to know.
    fn stages(&mut self, shared: &Shared) -> Stages {
        // taken before the settings: a ReplayGain change in between is seen as one (`Engine::poll`)
        let version = shared.rg_version.load(Ordering::SeqCst);
        let quality = shared.settings.lock().unwrap().quality.clone();
        // 2.5: the DSP chain, and the equalizer before it in FFmpeg while it (or a VST plugin) is on
        let dsp = shared.dsp.lock().unwrap().used().and_then(|a| a.filter(self.seg.rate as f64));
        // (2.7: add-ons that process the sound work outside FFmpeg as the VST plugins do)
        let vst = shared.outside_ffmpeg();
        // 2.6 (1e): a song with an equalizer of its own (a preset, or Off) has it run in FFmpeg
        // from its first sample (also after a gapless join), and the callback leaves its frames alone
        let own = shared.song_eq.lock().unwrap().get(&self.seg.path).cloned();
        let eq = match (&own, dsp.is_some() || vst) {
            (Some(Some(state)), _) => dspchain::eq_filter(state, self.seg.rate as f64),
            (Some(None), _) => None,
            (None, true) => dspchain::eq_filter(&shared.eq.lock().unwrap().1, self.seg.rate as f64),
            (None, false) => None,
        };
        let st = Stages {
            mono: self.mono,
            song_rate: self.seg.song.rate,
            out_rate: self.seg.rate,
            native: self.seg.native,
            gain: shared.gain_for(&self.seg.path),
            quality,
            eq,
            dsp,
            vst,
        };
        let format = self.key.1;
        // an integer device: only a song whose own integers fit its format stays exact; a 24-bit song on a
        // 16-bit device, or a lossy or float one, is dithered, with bit-perfect playback too
        let misfit = format != Format::F32 && !audioout::exact_fit(&self.seg.song, format);
        self.seg.gain = st.gain.clone();
        self.seg.changed = st.changes() || misfit;
        self.seg.rg_version = Some(version);
        self.seg.eq_ffmpeg = st.dsp.is_some() || st.vst || own.is_some();
        if let Some(seg) = shared.segments.lock().unwrap().iter_mut().find(|s| s.id == self.seg.id) {
            seg.gain = self.seg.gain.clone();
            seg.changed = self.seg.changed;
            seg.rg_version = self.seg.rg_version;
            seg.eq_ffmpeg = self.seg.eq_ffmpeg;
        }
        // a song decoded again (a refused chain) whose Begin the callback has taken already
        if shared.heard_seg.load(Ordering::Relaxed) == self.seg.id {
            shared.heard_changed.store(self.seg.changed, Ordering::Relaxed);
            shared.heard_eq_ffmpeg.store(self.seg.eq_ffmpeg, Ordering::Relaxed);
        }
        st
    }
}

fn spawn_decoder(shared: Arc<Shared>, job: Job) {
    std::thread::Builder::new()
        .name("player-decoder".into())
        .spawn(move || decode_loop(shared, job))
        .expect("decoder thread");
}

enum Decoded<'a> {
    /// frames pushed, whether FFmpeg ended well, its error text
    Done(usize, bool, String),
    Cancelled,
    /// FFmpeg could not be started: why
    Failed(String),
    /// 2.42: a transition went over to another song, whose decoder goes on from here
    Crossed(Box<transition::Crossed<'a>>),
}

/// A song cannot be played (2.6, 1z): its sentence (`playerror::classify()` of what FFmpeg
/// or the sound output said), logged with that whole output; returns (sentence, the time
/// of the log entry or "").  Called outside the buffer's lock (it writes a file).
fn failure(path: &str, output: &str, stage: &str) -> (String, String) {
    // 2.13 (item 10): a song of another computer is not a file here
    let network = realhires::upnp::is_network_path(path);
    let exists = network || std::path::Path::new(path).is_file();
    let kind = playerror::classify(output, exists, stage);
    let mut text = playerror::log_text(path, kind, output, stage);
    let mut sentence = playerror::sentence(kind);
    if network && stage != playerror::STAGE_DEVICE && playerror::is_network_failure(kind) {
        text = text.replacen(sentence, playerror::NETWORK_SENTENCE, 1);
        sentence = playerror::NETWORK_SENTENCE;
    }
    let entry = realhires::applog::log_entry(realhires::applog::ERROR, "playback", &text);
    (sentence.to_string(), entry)
}

/// An FFmpeg process decoding a song, and its samples (interleaved stereo floats at the
/// output's rate).  It is listed in `Files` while it lives and stopped when it is dropped.
struct Source<'a> {
    shared: &'a Shared,
    id: u64,
    child: Arc<Mutex<Child>>,
    out: std::process::ChildStdout,
    stderr: Option<std::thread::JoinHandle<String>>,
    /// frames still to drop at the start
    skip: usize,
    /// samples read from FFmpeg and not taken yet
    left: Vec<f32>,
    /// FFmpeg gave its last sample
    ended: bool,
}

enum Opening<'a> {
    Running(Source<'a>),
    Cancelled,
    /// FFmpeg could not be started: why
    Failed(String),
}

impl<'a> Source<'a> {
    /// Run FFmpeg for the song of `seg` from `start` seconds, dropping the first `skip` frames.
    fn open(shared: &'a Shared, path: &str, stages: &Stages, gen: u64, start: f64, skip: usize) -> Opening<'a> {
        let key = file_key(path);
        let alive = || shared.buf.lock().unwrap().gen == gen;
        // 2.5: listed in `Files` while it runs; while a write has asked the engine to let go of the
        // file, it waits until the write is over (so the file is free when it is replaced)
        let mut files = shared.files.lock().unwrap();
        let end = Instant::now() + HOLD_MAX;
        while files.held.contains_key(&key) && Instant::now() < end {
            if !alive() {
                return Opening::Cancelled;
            }
            files = shared.files_changed.wait_timeout(files, Duration::from_millis(50)).unwrap().0;
        }
        if !alive() {
            return Opening::Cancelled;
        }
        // 2.63: Fix may have given it another name meanwhile (a .flac turned back into AAC)
        let path = &realhires::embed::where_now(path);
        let key = file_key(path);
        let spawned = command(tool("ffmpeg"))
            .args(decode_args_for(path, start, stages))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child: Child = match spawned {
            Ok(c) => c,
            Err(e) => return Opening::Failed(e.to_string()),
        };
        let stderr = child.stderr.take().map(|err| {
            std::thread::spawn(move || {
                std::io::BufReader::new(err).lines().map_while(Result::ok).collect::<Vec<String>>().join("\n")
            })
        });
        let out = child.stdout.take().unwrap();
        let child = Arc::new(Mutex::new(child));
        let id = shared.new_id();
        files.decoding.push(Decoding { id, key, path: path.to_string(), child: child.clone() });
        drop(files);
        Opening::Running(Source { shared, id, child, out, stderr, skip, left: vec![], ended: false })
    }

    /// The next `frames` frames; fewer only at the end of the song.
    fn read(&mut self, frames: usize) -> Vec<f32> {
        let want = frames * CHANNELS;
        while !self.ended && self.left.len() < want {
            let need = (want - self.left.len()).max(self.skip.min(BLOCK_FRAMES) * CHANNELS) * 4;
            let mut bytes = vec![0u8; need];
            let mut have = 0;
            while have < need {
                match self.out.read(&mut bytes[have..]) {
                    Ok(0) | Err(_) => {
                        self.ended = true;
                        break;
                    }
                    Ok(n) => have += n,
                }
            }
            let whole = have - have % (CHANNELS * 4);
            let drop = self.skip.min(whole / (CHANNELS * 4));
            self.skip -= drop;
            let new = bytes[drop * CHANNELS * 4..whole].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            self.left.extend(new);
        }
        let rest = self.left.split_off(want.min(self.left.len()));
        std::mem::replace(&mut self.left, rest)
    }

    /// Samples `read()` gave that were not used after all: the next `read()` gives them again.
    fn unread(&mut self, mut samples: Vec<f32>) {
        samples.append(&mut self.left);
        self.left = samples;
    }

    /// After the last sample: whether FFmpeg ended well, and what it said.
    fn finish(mut self) -> (bool, String) {
        let ok = self.child.lock().unwrap().wait().map(|s| s.success()).unwrap_or(false);
        (ok, self.stderr.take().and_then(|h| h.join().ok()).unwrap_or_default())
    }
}

impl Drop for Source<'_> {
    fn drop(&mut self) {
        {
            let mut c = self.child.lock().unwrap();
            let _ = c.kill();
            let _ = c.wait();
        }
        self.shared.files.lock().unwrap().decoding.retain(|d| d.id != self.id);
    }
}

/// Wait while enough is buffered (false: the generation is no longer wanted).
fn wait_room(shared: &Shared, gen: u64, rate: u32) -> bool {
    let ahead = (AHEAD_SECONDS * rate as f64) as usize;
    loop {
        let (frames, g) = {
            let b = shared.buf.lock().unwrap();
            (b.frames, b.gen)
        };
        if g != gen {
            return false;
        }
        if frames < ahead {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Decoded samples on their way into the buffer (false: the generation is no longer wanted).
/// `at`: the song and the second of it the samples begin at.
fn emit(shared: &Shared, gen: u64, rate: u32, at: (&str, f64), mut samples: Vec<f32>) -> bool {
    let frames = samples.len() / CHANNELS;
    if frames == 0 {
        return true;
    }
    // 2.5 (11c): the VST plugins, after FFmpeg's chain (never for a generation no longer wanted)
    let rack = shared.vst.lock().unwrap().clone();
    if let Some(rack) = rack.filter(|_| shared.buf.lock().unwrap().gen == gen) {
        rack.process(&mut samples, rate as f64);
    }
    // 2.7 (item 6, second batch): then the add-ons that process the sound
    let chain = shared.addon_audio.lock().unwrap().clone();
    if let Some(chain) = chain.filter(|_| shared.buf.lock().unwrap().gen == gen) {
        chain.at(at.0, at.1);
        chain.process(&mut samples, CHANNELS as u32, rate);
    }
    shared.tap.keep(at.0, at.1, rate, &samples); // 2.56
    let mut buf = shared.buf.lock().unwrap();
    if buf.gen != gen {
        return false;
    }
    buf.frames += frames;
    buf.items.push_back(Item::Audio(samples, 0));
    true
}

/// Run FFmpeg for `job` from `start` seconds, dropping the first `skip`
/// frames, and push its audio into the buffer while it is not cancelled.
fn run_decoder<'a>(shared: &'a Shared, job: &Job, stages: &Stages, gen: u64, start: f64, skip: usize) -> Decoded<'a> {
    match Source::open(shared, &job.seg.path, stages, gen, start, skip) {
        Opening::Running(source) => decode_from(shared, job, gen, source),
        Opening::Cancelled => Decoded::Cancelled,
        Opening::Failed(why) => Decoded::Failed(why),
    }
}

/// `run_decoder()` once FFmpeg runs: push its audio while the generation lives, up to the
/// second a transition to another song begins (`transition::cross()`).
fn decode_from<'a>(shared: &'a Shared, job: &Job, gen: u64, mut source: Source<'a>) -> Decoded<'a> {
    let rate = job.seg.rate;
    // the frame of the song the next sample is at
    let begin = (job.seg.start * rate as f64).round() as usize;
    let mut decoded = 0usize;
    // the last samples pushed (`transition::cross()` warms up an equalizer with them)
    let mut last: Vec<f32> = vec![];
    loop {
        if !wait_room(shared, gen, rate) {
            return Decoded::Cancelled;
        }
        let at = begin + decoded;
        let mut samples = source.read(BLOCK_FRAMES);
        let ended = source.ended && source.left.is_empty();
        let mut frames = samples.len() / CHANNELS;
        // a song FFmpeg gave nothing of is decoded again from its start, or has failed
        if let Some(t) = transition::due(shared, job, at, frames, ended && at + frames > begin) {
            let before = t.first.saturating_sub(at).min(frames);
            source.unread(samples.split_off(before * CHANNELS));
            frames = before;
            if frames > 0 {
                last.clone_from(&samples);
            }
            if !emit(shared, gen, rate, (&job.seg.path, (begin + decoded) as f64 / rate as f64), samples) {
                return Decoded::Cancelled;
            }
            decoded += frames;
            match transition::cross(shared, job, gen, &mut source, begin + decoded, &last, t) {
                transition::Crossing::Crossed(c) => return Decoded::Crossed(c),
                transition::Crossing::Cancelled => return Decoded::Cancelled,
                transition::Crossing::Left => {
                    if source.ended && source.left.is_empty() {
                        break;
                    }
                    continue; // the other song cannot be played: this one goes on
                }
            }
        }
        if frames > 0 {
            last.clone_from(&samples);
            if !emit(shared, gen, rate, (&job.seg.path, (begin + decoded) as f64 / rate as f64), samples) {
                return Decoded::Cancelled;
            }
            decoded += frames;
        }
        if ended {
            break;
        }
    }
    let (ok, errors) = source.finish();
    Decoded::Done(decoded, ok, errors)
}

fn decode_loop(shared: Arc<Shared>, mut job: Job) {
    let shared: &Shared = &shared;
    // 2.42: the song a transition went over to, already decoding
    let mut crossed: Option<(Source, Stages)> = None;
    loop {
        let gen = job.gen;
        let alive = |s: &Shared| s.buf.lock().unwrap().gen == gen;
        if !alive(shared) {
            return;
        }
        let (going, mut stages) = match crossed.take() {
            Some((source, stages)) => (Some(source), stages), // `transition::cross()` began it
            None => (None, job.stages(shared)), // before Begin: the callback reads the segment's `changed` there
        };
        if going.is_none() {
            let mut buf = shared.buf.lock().unwrap();
            if buf.gen != gen {
                return;
            }
            buf.items.push_back(Item::Begin(job.seg.id));
        }
        let decode = |job: &Job, stages: &Stages| {
            let mut result = run_decoder(shared, job, stages, gen, job.seg.start, 0);
            // FFmpeg cannot seek in some short files (FLAC without a seek table) and
            // then gives nothing: decode from the start and drop the audio before
            if matches!(result, Decoded::Done(0, true, _)) && job.seg.start > 0.0 {
                let skip = (job.seg.start * job.seg.rate as f64).round() as usize;
                result = run_decoder(shared, job, stages, gen, 0.0, skip);
            }
            result
        };
        let mut result = match going {
            Some(source) => decode_from(shared, &job, gen, source),
            None => decode(&job, &stages),
        };
        // 2.5: FFmpeg refused the DSP chain: the song plays without it, and the engine says why
        // (a decoder stopped by a write or a song change is no refused chain: 2.6, 1z)
        if let Decoded::Done(0, false, errors) = &result {
            if stages.dsp.is_some() && alive(shared) && refuse_dsp(shared, errors) {
                stages = job.stages(shared);
                result = decode(&job, &stages);
                if matches!(result, Decoded::Done(0, false, _)) {
                    shared.dsp.lock().unwrap().refused.clear(); // not the chain's fault: the song cannot be played
                }
            }
        }
        let (decoded, ok, errors) = match result {
            Decoded::Done(d, ok, e) => (d, ok, e),
            Decoded::Cancelled => return,
            Decoded::Crossed(c) => {
                job = c.job;
                crossed = Some((c.source, c.stages));
                continue;
            }
            Decoded::Failed(why) => {
                if alive(shared) {
                    let (message, entry) = failure(&job.seg.path, &why, playerror::START);
                    let mut buf = shared.buf.lock().unwrap();
                    if buf.gen == gen {
                        buf.items.push_back(Item::Fail(job.seg.id, message, entry));
                    }
                }
                return;
            }
        };
        let failed = decoded == 0 && !ok;
        if failed {
            // 2.6 (1z): one sentence for the LCD, FFmpeg's whole output in the log (12); nothing
            // for a song that was stopped meanwhile (a seek, a skip, another song, quit)
            if !alive(shared) {
                return;
            }
            let (message, entry) = failure(&job.seg.path, &errors, playerror::DECODE);
            let mut buf = shared.buf.lock().unwrap();
            if buf.gen == gen {
                buf.items.push_back(Item::Fail(job.seg.id, message, entry));
            }
            return;
        }
        let mut buf = shared.buf.lock().unwrap();
        if buf.gen != gen {
            return;
        }
        // gapless: go straight on with the next song when the open output plays it as it is
        // (the same rate, and with bit-perfect playback the same format); taken and chained
        // with the buffer locked, so a write that lets go of a song (`release_file()`) finds
        // the next song either still set or chained
        let next = if shared.gapless.load(Ordering::Relaxed) {
            let mut slot = shared.next.lock().unwrap();
            match slot.as_ref() {
                Some(n) if n.key == job.key => slot.take(),
                _ => None,
            }
        } else {
            None
        };
        let end = End { at: job.seg.start + decoded as f64 / job.seg.rate.max(1) as f64, ok, errors, effects: stages.dsp.is_some() };
        buf.items.push_back(Item::Finish(job.seg.id, next.is_some(), end));
        let Some(n) = next else { return };
        let seg = Segment {
            id: shared.new_id(),
            token: shared.new_id(),
            path: n.path.clone(),
            start: 0.0,
            rate: job.seg.rate,
            song: n.song,
            plan: n.plan.clone(),
            native: n.native,
            announce: true,
            gain: None,
            changed: false,
            fixed: job.seg.fixed,
            rg_version: None,
            eq_ffmpeg: false,
        };
        shared.segments.lock().unwrap().push(seg.clone());
        drop(buf);
        let mono = if n.song.channels > 0 { n.song.channels == 1 } else { song_channels(&n.path) == 1 };
        job = Job { seg, gen, mono, key: job.key };
        if !alive(shared) {
            return;
        }
    }
}

/// A decoder with the DSP chain ended with an error before its first sample: the chain is
/// left out from now on (true), unless it was refused already.
fn refuse_dsp(shared: &Shared, errors: &str) -> bool {
    let mut slot = shared.dsp.lock().unwrap();
    if slot.active.is_none() || !slot.refused.is_empty() {
        return false;
    }
    let one = one_line(errors);
    let first = one.trim();
    slot.refused = if first.is_empty() { "FFmpeg stopped.".to_string() } else { first.chars().take(300).collect() };
    let chain = slot.active.as_ref().map(|a| a.entries.iter().map(|(c, _)| c.id.clone()).collect::<Vec<_>>().join(", "));
    let chain = chain.unwrap_or_default();
    drop(slot);
    realhires::applog::warning(
        "playback",
        &format!("FFmpeg refused the DSP chain, so songs play without it: {}\nThe chain: {chain}", errors.trim()),
    );
    true
}

/// FFmpeg's lines of complaint on one line (as the messages show them).
fn one_line(errors: &str) -> String {
    errors.lines().collect::<Vec<_>>().join(" ")
}

fn song_channels(path: &str) -> i64 {
    realhires::probe::probe(path).map(|i| i.channels as i64).unwrap_or(2)
}

/// What bit-perfect playback found on the device it opened (the songs after
/// the first one are planned from this, as probing the open device would find
/// it busy), or why it could not have it (`failure`).
#[derive(Clone, Debug, Default)]
struct BpDevice {
    /// the device as the user chose it ("" = the system's default)
    chosen: String,
    access: Option<Access>,
    label: String,
    modes: Vec<Mode>,
    failure: String,
    /// when it was asked (a device that could not be had is asked again after `REPROBE`)
    probed: Option<Instant>,
}

/// How long a device that bit-perfect playback could not have is not asked again
/// (seeking and every song that does not follow gaplessly open the output again).
const REPROBE: Duration = Duration::from_secs(10);

/// Windows (2.6.1): how often the song playing on the system's default output checks
/// that it is still the default (`Engine::follow_default()`).
const DEFAULT_CHECK: Duration = Duration::from_secs(1);

impl BpDevice {
    fn access(&self) -> Access {
        self.access.unwrap_or(Access::Direct)
    }
}

enum Output {
    None,
    Cpal {
        _stream: cpal::Stream,
        /// the device the stream plays on (2.38: an ASIO driver open now is found again by it)
        handle: cpal::Device,
        info: OutputInfo,
        device: String,
        rates: Vec<(u32, u32)>,
        default_rate: u32,
        /// 2.50.2: the rate a TV or monitor stays at (0: the device follows the songs' rates)
        steady: u32,
        key: OutKey,
        bp: Option<BpDevice>,
    },
    #[cfg(windows)]
    Wasapi { _out: crate::audio_wasapi::Exclusive, info: OutputInfo, key: OutKey, bp: BpDevice },
    /// APK 1.1: a USB device's bit-perfect mixer (`androidbitperfect`)
    #[cfg(target_os = "android")]
    Android { _out: crate::androidbitperfect::Stream, info: OutputInfo, key: OutKey, bp: BpDevice },
    Null { stop: Arc<AtomicBool>, info: OutputInfo, key: OutKey, bp: Option<BpDevice> },
    /// Tests pull the samples themselves (`Engine::pull`).
    Manual { state: RenderState, info: OutputInfo, key: OutKey, bp: Option<BpDevice> },
}

impl Output {
    fn info(&self) -> Option<&OutputInfo> {
        match self {
            Output::Cpal { info, .. } | Output::Null { info, .. } | Output::Manual { info, .. } => Some(info),
            #[cfg(windows)]
            Output::Wasapi { info, .. } => Some(info),
            #[cfg(target_os = "android")]
            Output::Android { info, .. } => Some(info),
            Output::None => None,
        }
    }

    fn key(&self) -> Option<OutKey> {
        match self {
            Output::Cpal { key, .. } | Output::Null { key, .. } | Output::Manual { key, .. } => Some(*key),
            #[cfg(windows)]
            Output::Wasapi { key, .. } => Some(*key),
            #[cfg(target_os = "android")]
            Output::Android { key, .. } => Some(*key),
            Output::None => None,
        }
    }

    fn bp(&self) -> Option<&BpDevice> {
        match self {
            Output::Cpal { bp, .. } | Output::Null { bp, .. } | Output::Manual { bp, .. } => bp.as_ref(),
            #[cfg(windows)]
            Output::Wasapi { bp, .. } => Some(bp),
            #[cfg(target_os = "android")]
            Output::Android { bp, .. } => Some(bp),
            Output::None => None,
        }
    }

    /// 2.54: whether the output has the device for this app alone, so that no other program is
    /// heard on it while the output is open: bit-perfect playback's own way to the device
    /// (WASAPI's exclusive mode, ALSA's hw:, a USB DAC's mixer), and an ASIO driver.
    fn alone(&self) -> bool {
        self.key().is_some_and(|k| k.3) || self.is_asio()
    }

    /// 2.38: whether the output is an ASIO driver (no Windows mixer in between, also on the
    /// normal path).
    fn is_asio(&self) -> bool {
        #[cfg(windows)]
        if let Output::Cpal { handle, .. } = self {
            return crate::audio_asio::is_asio(handle);
        }
        false
    }
}

/// How a song is opened: the output rate, the bit-perfect decision, whether
/// FFmpeg decodes it without -ar, the output's key, and the rate `resample_to` asked
/// the output for (0: none; bit-perfect playback that could not have the device asks
/// for none, as Python's `_shared_plan()`).
struct Opened {
    rate: u32,
    plan: Option<Plan>,
    native: bool,
    key: OutKey,
    fixed: u32,
}

/// A test device for `Engine::manual_device`: the rates and formats it takes
/// (empty: any), and whether another program holds it.
#[derive(Clone, Debug, Default)]
pub struct TestDevice {
    pub rates: Vec<u32>,
    pub formats: Vec<Format>,
    pub busy: bool,
    /// the formats it takes on the normal path (2.5, `output_format`; empty: any)
    pub shared_formats: Vec<Format>,
    /// 2.50.2: the name of the system's default output ("": the test output, and any device
    /// chosen counts as connected), and the other devices connected
    pub name: String,
    pub connected: Vec<String>,
    /// 2.50.2: the rate it stays at, as a TV does (0: it follows the songs' rates)
    pub steady: u32,
}

/// The song bit-perfect playback plans the device for: the song itself, or (2.5) the
/// song at the rate chosen in `resample_to` when the device offers that rate.  The
/// device, still this app's alone, then runs at that rate, and the Bit-perfect line
/// says that the song is resampled.
fn bit_perfect_target(song: &Song, modes: &[Mode], fixed: u32) -> Song {
    if fixed != 0 && fixed != song.rate && (bitperfect::usable(modes).is_empty() || bitperfect::rates_offered(modes).contains(&fixed)) {
        Song { rate: fixed, ..*song }
    } else {
        *song
    }
}

/// The song set to follow another: its path, its format and its crossfade (`Engine::following()`).
type Following = Option<(String, Song, Option<(f64, f64)>)>;

/// The engine the player window owns (one per app).
pub struct Engine {
    shared: Arc<Shared>,
    output: Output,
    manual: bool,
    test_device: TestDevice,
    device: String,
    bit_perfect: bool,
    pub last_error: String,
    current: Option<Segment>,
    /// the id of the engine's release hook (`realhires::embed::add_release_hook()`, 2.5)
    release_hook: u64,
    /// 2.5: when the song playing restarts at its position for a change of the DSP chain
    /// (or of the equalizer while it runs in FFmpeg); `poll()` does it
    restart_due: Option<Instant>,
    /// 2.5 (11c): the VST rack the engine was given and its version then (`set_vst()`)
    vst_key: Option<(usize, u64)>,
    /// 2.7 (item 6, second batch): the add-ons' chain the engine was given and its version then
    addon_key: Option<(usize, u64)>,
    /// 2.6.1 (Windows), 2.50.2 (macOS): the id of the system's default output the stream was opened
    /// on, and when `follow_default()` last checked it (None: not playing on the default)
    default_id: Option<(String, Instant)>,
    /// 2.50.2: the device the player was told the sound goes to because the one chosen in
    /// Settings isn't connected (`tell_device()`; None: it is, or nothing was opened yet)
    told: Option<String>,
    /// Android (issue #13 item 9): when `reroute()` opened an output that went away again,
    /// within the last `REROUTE_WITHIN`
    rerouted: Vec<Instant>,
    /// 2.13 (item 10, batch 2): the network player the songs play on instead of this
    /// computer (`playon::Remote`; None: here), and the song's tags for its next load
    remote: Option<crate::playon::Remote>,
    remote_track: Option<realhires::musiclib::Track>,
    /// 2.54: the paused song leaves the sound device to another program (`lend_device()`) until
    /// it plays on; `unsaid`: it was made ready while the device was lent (or never heard before),
    /// so `Event::Started` is still to come
    lent: bool,
    /// 2.57: the song plays without a sound and without the sound device, while its music video is
    /// heard (`set_silent()`)
    silent: bool,
    unsaid: bool,
}

fn null_backend() -> bool {
    std::env::var(BACKEND_ENV).map(|v| v.eq_ignore_ascii_case("null")).unwrap_or(false)
}

/// The system's default output device.  On Windows (2.6.1) it is the endpoint that is the
/// default now, as `output_devices()` lists it, and not cpal's own default device: cpal 0.18.2
/// opens that one with `ActivateAudioInterfaceAsync`, which can fail for the rest of the
/// session with RPC_E_CHANGED_MODE ("Cannot change thread mode after it is set", os error
/// -2147417850) once cpal's device-change callbacks have made Windows thread-pool threads
/// single-threaded apartments while the process has a multithreaded one (cpal issue #1402;
/// the WASAPI exclusive-mode threads of `audio_wasapi` make one), so no song could be played.
/// A listed endpoint opens with `IMMDevice::Activate`, which that does not touch.
fn default_output(host: &cpal::Host) -> Option<cpal::Device> {
    let default = host.default_output_device()?;
    #[cfg(windows)]
    {
        if let Ok(id) = default.id() {
            if let Some(d) = host.output_devices().ok().and_then(|mut it| it.find(|d| d.id().ok().as_ref() == Some(&id))) {
                return Some(d);
            }
        }
    }
    Some(default)
}

/// The id of the system's default output now (on Windows its endpoint id; no audio client is made).
#[cfg_attr(target_os = "android", allow(dead_code))]
fn default_endpoint_id(host: &cpal::Host) -> Option<String> {
    host.default_output_device().and_then(|d| d.id().ok()).map(|id| id.id().to_string())
}

/// Whether the default output is another device than `opened` (none at all: not a change, the
/// stream then fails or goes on by itself).
fn default_changed(opened: &str, now: Option<&str>) -> bool {
    now.is_some_and(|now| now != opened)
}

/// 2.50.2 (the user's report of 2026-12-24): the rate a TV or monitor stays at on the normal path
/// (0: the device follows the songs' rates).  macOS opens every song at the song's own rate, and
/// for a TV on HDMI or DisplayPort each change of rate closes the sound connection and sets it up
/// again; one that does not come back leaves the TV silent for every program until its cable is
/// plugged in again.  So the songs are converted to the rate the TV runs at now, as the mixers of
/// Windows and Linux do for every device.
fn steady_rate_of(device: &cpal::Device) -> u32 {
    #[cfg(target_os = "macos")]
    if crate::audio_coreaudio::is_screen(device) {
        return audioout::steady_rate(device.default_output_config().map(|c| c.sample_rate()).unwrap_or(0));
    }
    let _ = device;
    0
}

/// 2.14 (issue #13 item 7): the name of the system's default output device now, as
/// `output_devices()` names it (None with the null backend, or when there is none).
pub fn default_device_name() -> Option<String> {
    if null_backend() {
        return None;
    }
    // Android (issue #13 item 9): cpal's default is a stand-in; the phone says where music plays
    #[cfg(target_os = "android")]
    {
        let listed = crate::androidaudio::list();
        if let Some(o) = crate::androidaudio::route(&listed) {
            return Some(o.name.clone());
        }
    }
    let host = cpal::default_host();
    default_output(&host)?.description().ok().map(|d| d.name().to_string())
}

/// The names of the system's output devices.
pub fn output_devices() -> Vec<String> {
    if null_backend() {
        return vec![];
    }
    // Android (issue #13 item 9): only the outputs that play music, under names that say their kind
    #[cfg(target_os = "android")]
    {
        let listed = crate::androidaudio::list();
        if !listed.outputs.is_empty() {
            return listed.outputs.into_iter().map(|o| o.name).collect();
        }
    }
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .output_devices()
        .map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default();
    names.dedup();
    // 2.38: the ASIO drivers installed, after the WASAPI devices
    #[cfg(windows)]
    names.extend(crate::audio_asio::drivers().into_iter().map(|d| format!("{ASIO_PREFIX}{d}")));
    names
}

/// 2.38: how an ASIO driver is named in the list of output devices ("ASIO: FiiO ASIO Driver").
pub const ASIO_PREFIX: &str = "ASIO: ";

/// 2.38: the ASIO driver an output device's name stands for (None: a WASAPI device, or "" for the
/// system's default).  Only Windows lists ASIO drivers.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn asio_driver(device: &str) -> Option<&str> {
    device.strip_prefix(ASIO_PREFIX).filter(|d| !d.trim().is_empty())
}

/// The name the app gives `device` (the Playback info shows it).  Android (issue #13 item 9): the
/// phone's own name for it (`androidaudio`), and for cpal's default the output music plays on now.
fn device_name(device: &cpal::Device) -> Option<String> {
    // 2.38: an ASIO driver by the name the list of output devices gives it
    #[cfg(windows)]
    if crate::audio_asio::is_asio(device) {
        return device.id().ok().map(|i| format!("{ASIO_PREFIX}{}", i.id()));
    }
    #[cfg(target_os = "android")]
    {
        let listed = crate::androidaudio::list();
        let id = device.id().ok().map(|i| i.id().to_string()).unwrap_or_default();
        let found = if id == "-1" {
            crate::androidaudio::route(&listed)
        } else {
            listed.outputs.iter().find(|o| o.id.to_string() == id)
        };
        if let Some(o) = found {
            return Some(o.name.clone());
        }
    }
    device.description().ok().map(|d| d.name().to_string())
}

/// Android (issue #13 item 9): cpal's device of the phone's output called `name` (androidaudio's
/// names; Android's id of a device is cpal's id of it).
#[cfg(target_os = "android")]
fn android_device(host: &cpal::Host, name: &str) -> Option<cpal::Device> {
    let id = crate::androidaudio::list().outputs.into_iter().find(|o| o.name == name)?.id.to_string();
    host.output_devices().ok()?.find(|d| d.id().map(|i| i.id() == id).unwrap_or(false))
}

/// The sample format in English (kept in `OutputInfo`; the Playback info
/// window shows it with `i18n::tr()`).
fn format_label(f: cpal::SampleFormat) -> String {
    use cpal::SampleFormat as F;
    match f {
        F::F32 => n_!("32-bit float").into(),
        F::F64 => n_!("64-bit float").into(),
        F::I16 | F::U16 => n_!("16-bit").into(),
        F::I24 | F::U24 => n_!("24-bit").into(),
        F::I32 | F::U32 => n_!("32-bit").into(),
        F::I8 | F::U8 => n_!("8-bit").into(),
        other => format!("{other:?}"),
    }
}

fn format_of(f: cpal::SampleFormat) -> Option<Format> {
    match f {
        cpal::SampleFormat::I16 => Some(Format::I16),
        cpal::SampleFormat::I24 => Some(Format::I24),
        cpal::SampleFormat::I32 => Some(Format::I32),
        cpal::SampleFormat::F32 => Some(Format::F32),
        _ => None,
    }
}

/// Why opening a device for this app alone failed, as the reason the Playback info gives.
fn cpal_failure(e: &cpal::Error) -> String {
    if e.kind() == cpal::ErrorKind::DeviceBusy {
        bitperfect::BUSY.into()
    } else {
        bitperfect::failure_reason(&e.to_string())
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine::with(false)
    }

    /// An engine without a device, whose samples `pull()` takes (tests).
    pub fn manual() -> Engine {
        Engine::with(true)
    }

    /// A test engine whose pretend device takes only `device`'s rates and formats.
    pub fn manual_device(device: TestDevice) -> Engine {
        let mut e = Engine::with(true);
        e.test_device = device;
        e
    }

    /// Tests: the devices connected from now on (2.50.2).
    #[cfg(test)]
    pub fn set_test_device(&mut self, device: TestDevice) {
        self.test_device = device;
    }

    fn with(manual: bool) -> Engine {
        let shared = Arc::new(Shared {
            buf: Mutex::new(Buffer::default()),
            paused: AtomicBool::new(false),
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            eq: Mutex::new((1, EqState::default())),
            bit_perfect: AtomicBool::new(false),
            heard_seg: AtomicU64::new(0),
            heard_frames: AtomicU64::new(0),
            segments: Mutex::new(vec![]),
            events: Mutex::new(vec![]),
            next: Mutex::new(None),
            gapless: AtomicBool::new(true),
            ids: AtomicU64::new(0),
            settings: Mutex::new(AudioSettings::default()),
            dither_mode: AtomicU8::new(1),
            dither_seed: AtomicU64::new(0),
            loudness: Mutex::new(None),
            tag_cache: Mutex::new(HashMap::new()),
            heard_changed: AtomicBool::new(false),
            heard_eq_ffmpeg: AtomicBool::new(false),
            dsp: Mutex::new(DspSlot::default()),
            vst: Mutex::new(None),
            addon_audio: Mutex::new(None),
            tap: Default::default(),
            song_eq: Mutex::new(HashMap::new()),
            rg_version: AtomicU64::new(0),
            regains: Mutex::new(Regains::default()),
            files: Mutex::new(Files::default()),
            files_changed: Condvar::new(),
            started_seg: AtomicU64::new(0),
            retake: Mutex::new(None),
            waker: Mutex::new(None),
            releases: AtomicU64::new(0),
            glitches: Mutex::new(Glitches::default()),
            reroute: AtomicBool::new(cfg!(target_os = "android")),
            lost: Mutex::new(None),
            transition: Mutex::new(None),
            dead: AtomicBool::new(false),
            moved: Mutex::new(None),
        });
        let weak = Arc::downgrade(&shared);
        let release_hook = realhires::embed::add_release_hook(Arc::new(move |path: &str| {
            let shared = weak.upgrade()?;
            release_file(&shared, path)
        }));
        Engine {
            shared,
            output: Output::None,
            manual,
            test_device: TestDevice::default(),
            device: String::new(),
            bit_perfect: false,
            last_error: String::new(),
            current: None,
            release_hook,
            restart_due: None,
            vst_key: None,
            addon_key: None,
            default_id: None,
            told: None,
            rerouted: Vec::new(),
            remote: None,
            remote_track: None,
            lent: false,
            silent: false,
            unsaid: false,
        }
    }

    /// 2.13 (item 10, batch 2): plays on a network player from now on (None: on this
    /// computer again).  The song playing is stopped; the player starts it again where it was.
    pub fn set_remote(&mut self, remote: Option<crate::playon::Remote>) {
        if let Some(r) = &self.remote {
            r.stop();
        }
        self.stop();
        self.remote = remote;
        self.remote_track = None;
        // (2.53: a paired computer keeps the volume it has)
        if let Some(r) = self.remote.as_ref().filter(|r| !r.is_computer()) {
            if !(self.bit_perfect && self.gain() >= 1.0) {
                r.set_volume(realhires::netplay::volume_percent(self.gain()));
            }
        }
    }

    /// The network player the songs play on (None: this computer).
    pub fn remote(&self) -> Option<&crate::playon::Remote> {
        self.remote.as_ref()
    }

    /// 2.53: the songs that follow the one of `after`, for the paired computer they play on.
    pub fn set_following(&self, after: u64, songs: Vec<(String, Option<realhires::musiclib::Track>)>) {
        if let Some(r) = &self.remote {
            r.set_following(after, songs.into_iter().map(|(path, t)| (self.shared.new_id(), path, t)).collect());
        }
    }

    /// 2.53: whether the songs play on a paired computer.
    pub fn on_computer(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.is_computer())
    }

    /// The tags of the song `play()` or `cue()` gets next, which a network player shows.
    pub fn tell_track(&mut self, track: Option<realhires::musiclib::Track>) {
        if self.remote.is_some() {
            self.remote_track = track;
        }
    }

    pub fn set_device(&mut self, name: &str) {
        if self.device != name {
            self.device = name.to_string();
            self.told = None;
            self.restart_here();
        }
    }

    /// Bit-perfect playback on or off: from the next song, and at once for the
    /// song playing, which restarts at its position (the device is opened again).
    pub fn set_bit_perfect(&mut self, on: bool) {
        if self.bit_perfect != on {
            self.bit_perfect = on;
            self.shared.bit_perfect.store(on, Ordering::Relaxed);
            self.restart_here();
        }
    }

    pub fn bit_perfect(&self) -> bool {
        self.bit_perfect
    }

    /// Open the output again and go on with the song where it is now.
    fn restart_here(&mut self) {
        if let Some(cur) = self.heard_segment().or_else(|| self.current.clone()) {
            let pos = self.position().unwrap_or(cur.start);
            let paused = self.is_paused();
            self.close_output();
            self.start(&cur.path, pos, cur.song, Some(cur.token), paused);
        } else {
            self.close_output();
        }
    }

    /// What wakes the window when a song a write let go of can be taken up again (2.5): the
    /// window then calls `poll()`, which starts it.
    pub fn set_waker(&self, waker: Waker) {
        *self.shared.waker.lock().unwrap() = Some(waker);
    }

    /// Whether a song a write let go of waits for `poll()` to take it up again.
    pub fn retake_pending(&self) -> bool {
        self.shared.retake.lock().unwrap().is_some()
    }

    /// Tests: how often a write made the engine let go of a song.
    #[cfg(test)]
    pub fn releases(&self) -> u64 {
        self.shared.releases.load(Ordering::Relaxed)
    }

    /// Tests: the files the engine's FFmpeg processes have open now.
    #[cfg(test)]
    pub fn decoding(&self) -> Vec<String> {
        let mut v: Vec<String> = self.shared.files.lock().unwrap().decoding.iter().map(|d| d.path.clone()).collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn set_gain(&self, gain: f32) {
        self.shared.gain_bits.store(gain.max(0.0).to_bits(), Ordering::Relaxed);
        // 2.13: a network player's own volume (bit-perfect: left as it is, as an amplifier's)
        if let Some(r) = self.remote.as_ref().filter(|r| !r.is_computer()) {
            if !(self.bit_perfect && gain >= 1.0) {
                r.set_volume(realhires::netplay::volume_percent(gain));
            }
        }
    }

    /// The gain the samples get (exactly 1, or 0 when muted, with bit-perfect playback).
    pub fn gain(&self) -> f32 {
        let g = f32::from_bits(self.shared.gain_bits.load(Ordering::Relaxed));
        if self.bit_perfect {
            if g > 0.0 {
                1.0
            } else {
                0.0
            }
        } else {
            g
        }
    }

    pub fn set_eq(&mut self, state: &EqState) {
        {
            let mut eq = self.shared.eq.lock().unwrap();
            if eq.1 == *state {
                return;
            }
            eq.0 += 1;
            eq.1 = state.clone();
        }
        // 2.5: while the DSP chain or a VST plugin is on, FFmpeg runs the equalizer: heard at once (FFmpeg restarts)
        // (2.42: also for a song a transition gave the player's equalizer in FFmpeg)
        let crossed = self.live_segment().is_some_and(|s| s.eq_ffmpeg && self.song_eq_of(&s.path).is_none());
        if crossed || self.shared.dsp.lock().unwrap().used().is_some() || self.shared.outside_ffmpeg() {
            self.restart_soon();
        }
    }

    /// 2.6 (1e): the songs with an equalizer of their own (`PlayerState::song_eq_states()`:
    /// path -> None for Off, or the preset).  Such a song gets it in FFmpeg from its first
    /// sample on; when the song playing gets another choice, it restarts at its position.
    pub fn set_song_eq(&mut self, map: HashMap<String, Option<EqState>>) {
        let playing = self.now().map(|(_, p)| p);
        let heard_change = {
            let mut own = self.shared.song_eq.lock().unwrap();
            if *own == map {
                return;
            }
            let before = playing.as_ref().map(|p| own.get(p).cloned());
            *own = map;
            before != playing.as_ref().map(|p| own.get(p).cloned())
        };
        if heard_change {
            self.restart_soon();
        }
    }

    /// 2.6 (1e): the equalizer of its own the song at `path` is played with (None: the
    /// player's; Some(None): Off).
    pub fn song_eq_of(&self, path: &str) -> Option<Option<EqState>> {
        self.shared.song_eq.lock().unwrap().get(path).cloned()
    }

    /// 2.5: the DSP chain (`dspchain::active()`; None: off or empty).  Heard at once: the
    /// song playing restarts at its position (once changes stop for `RESTART_DELAY`); a
    /// chain FFmpeg refused before is tried again when it is changed.
    pub fn set_dsp(&mut self, chain: Option<Active>) {
        let was = {
            let mut slot = self.shared.dsp.lock().unwrap();
            if slot.active == chain {
                return;
            }
            let was = slot.used().is_some();
            slot.refused.clear();
            slot.active = chain;
            was
        };
        if was || self.shared.dsp.lock().unwrap().used().is_some() {
            self.restart_soon();
        }
    }

    /// 2.5 (11c): the VST plugins (the app's rack; None: off).  The app calls this after every
    /// change of the plugins (one switched on or off, moved, set): heard at once, as a change
    /// of the DSP chain is (the song restarts at its position).
    pub fn set_vst(&mut self, rack: Option<Arc<Rack>>) {
        // (the same rack unchanged restarts nothing)
        let key = rack.as_ref().map(|r| (Arc::as_ptr(r) as usize, r.version()));
        if key == self.vst_key {
            return;
        }
        self.vst_key = key;
        *self.shared.vst.lock().unwrap() = rack;
        self.restart_soon();
    }

    /// 2.7 (item 6, second batch): the add-ons that process the sound (`Addons::audio()`; None:
    /// none).  The app calls this every frame; a new chain (one started or stopped, a setting
    /// changed) is heard at once: the song restarts at its position, as for the VST plugins.
    pub fn set_addon_audio(&mut self, chain: Option<Arc<realhires::addons::AudioChain>>) {
        let key = chain.as_ref().map(|c| (Arc::as_ptr(c) as usize, c.version));
        if key == self.addon_key {
            return;
        }
        let was = self.addon_key.is_some();
        self.addon_key = key;
        *self.shared.addon_audio.lock().unwrap() = chain;
        if was || self.addon_key.is_some() {
            self.restart_soon();
        }
    }

    /// 2.56: gives the add-ons the sound that is heard (`Bridge::set_listen()`), from any thread.
    /// None while it plays on another device.
    pub fn listener(&self) -> realhires::addonreach::Listen {
        let shared = self.shared.clone();
        Arc::new(move |frames| {
            let s = shared.segment(shared.heard_seg.load(Ordering::Relaxed)).filter(|s| s.rate > 0)?;
            let position = s.start + shared.heard_frames.load(Ordering::Relaxed) as f64 / s.rate as f64;
            let (rate, samples) = shared.tap.last(&s.path, position, frames)?;
            Some(realhires::addonreach::Heard { path: s.path, position, rate, samples })
        })
    }

    /// Tests: the add-ons that process the sound in the engine now (2.7, second batch).
    #[cfg(test)]
    pub fn addon_names(&self) -> Vec<String> {
        self.shared.addon_audio.lock().unwrap().as_ref().map(|c| c.names()).unwrap_or_default()
    }

    /// Tests: whether the engine has the VST plugins now.
    #[cfg(test)]
    pub fn vst_rack(&self) -> Option<Arc<Rack>> {
        self.shared.vst.lock().unwrap().clone()
    }

    /// What FFmpeg said when it refused the DSP chain ("" when it did not).
    pub fn dsp_error(&self) -> String {
        self.shared.dsp.lock().unwrap().refused.clone()
    }

    /// Tests: the DSP chain the engine has now.
    #[cfg(test)]
    pub fn dsp_chain(&self) -> Option<Active> {
        self.shared.dsp.lock().unwrap().active.clone()
    }

    /// Tests: make the engine say that FFmpeg refused the chain.
    #[cfg(test)]
    pub fn refuse_dsp_for_test(&self, why: &str) {
        self.shared.dsp.lock().unwrap().refused = why.to_string();
    }

    /// An add-on asks that a change of the sound it makes is heard at once.
    pub fn restart_sound(&mut self) {
        self.restart_soon();
    }

    fn restart_soon(&mut self) {
        if self.now().is_some() {
            self.restart_due = Some(Instant::now() + RESTART_DELAY);
        }
    }

    /// Whether a restart for a change of the DSP chain waits for `poll()`.
    pub fn restart_pending(&self) -> bool {
        self.restart_due.is_some() && self.remote.is_none()
    }

    pub fn set_gapless(&self, on: bool) {
        self.shared.gapless.store(on, Ordering::Relaxed);
    }

    // ---- 2.5: ReplayGain, resampling, the output format and dither -----------

    /// Go on with the song playing where it is, decoded (and the device opened) as the
    /// settings say now.
    fn replay_here(&mut self) {
        if let Some(pos) = self.position() {
            if self.now().is_some() {
                self.seek(pos);
            }
        }
    }

    /// The segment of the song being heard (or about to be), as the decoder thread left it.
    fn live_segment(&self) -> Option<Segment> {
        let seg = self.heard_segment().or_else(|| self.current.clone())?;
        Some(self.shared.segment(seg.id).unwrap_or(seg))
    }

    /// ReplayGain "Off", "Track" or "Album", the pre-amp in dB and "Prevent clipping":
    /// from the next song, and for the song playing as soon as a thread has worked out its
    /// gain (`poll()` then restarts it at its position when its level changes).  ffprobe may
    /// have to read the song's tags for that, so it never runs on the caller's thread (the
    /// window's).
    pub fn set_replaygain(&mut self, mode: &str, preamp_db: f64, prevent_clipping: bool) {
        {
            let mut s = self.shared.settings.lock().unwrap();
            let mode = replaygain::clean_mode(mode);
            if s.replaygain == mode && s.preamp_db == preamp_db && s.prevent_clipping == prevent_clipping {
                return;
            }
            s.replaygain = mode.into();
            s.preamp_db = preamp_db;
            s.prevent_clipping = prevent_clipping;
            self.shared.rg_version.fetch_add(1, Ordering::SeqCst);
        }
        self.poll();
    }

    /// The song playing, when it was given its gain for older ReplayGain settings (they
    /// were changed since, or while it was being prepared, or before it followed gaplessly).
    fn regain_due(&self) -> Option<Segment> {
        let version = self.shared.rg_version.load(Ordering::SeqCst);
        self.live_segment().filter(|s| s.rate > 0 && s.rg_version.is_some_and(|v| v != version))
    }

    /// What the engine's threads worked out, finished on the window's thread: the gain of
    /// the song playing after a ReplayGain change (worked out in a thread, `start_regain`);
    /// the song restarts at its position when its level changes, otherwise only the row's
    /// text follows.  The player calls this every frame.
    pub fn poll(&mut self) {
        if self.remote.is_some() {
            return; // 2.13: the network player's thread does the work
        }
        self.follow_default();
        self.reroute();
        // 2.5: a change of the DSP chain (or of the equalizer while FFmpeg runs it) is heard at once
        if self.restart_due.is_some_and(|t| Instant::now() >= t) {
            self.restart_due = None;
            self.replay_here();
        }
        // 2.5: a song a write made the engine let go of goes on where it was, paused or playing,
        // with the next song set to follow (the one set now, else the one it had gone on with)
        let retake = self.shared.retake.lock().unwrap().take();
        if let Some(r) = retake {
            if self.shared.buf.lock().unwrap().gen == r.gen {
                let paused = self.is_paused();
                self.start(&r.path, r.pos, r.song, Some(r.token), paused);
                let waiting = self.shared.next.lock().unwrap().is_some();
                if let (Some((path, song)), false) = (r.chained, waiting) {
                    self.set_next(Some((&path, song)));
                }
            }
        }
        let version = self.shared.rg_version.load(Ordering::SeqCst);
        let answer = self.shared.regains.lock().unwrap().answer.take();
        if let (Some(r), Some(seg)) = (answer, self.regain_due()) {
            if r.version == version && r.seg == seg.id {
                let restart = replaygain::volume_filter(r.gain.as_ref()) != replaygain::volume_filter(seg.gain.as_ref());
                if let Some(live) = self.shared.segments.lock().unwrap().iter_mut().find(|s| s.id == seg.id) {
                    live.rg_version = Some(version);
                    if !restart {
                        live.gain = r.gain; // the same level, said the new way
                    }
                }
                if restart {
                    self.replay_here(); // heard at once: it goes on where it is
                }
                return;
            }
        }
        if let Some(seg) = self.regain_due() {
            if self.shared.regains.lock().unwrap().busy == 0 {
                start_regain(&self.shared, seg.id, seg.path, version);
            }
        }
    }

    /// Whether the song playing still waits for the gain of a ReplayGain change (`poll()`
    /// has something to do: the player then asks for frames until it is done).
    pub fn regain_pending(&self) -> bool {
        {
            let r = self.shared.regains.lock().unwrap();
            if r.busy > 0 || r.answer.is_some() {
                return true;
            }
        }
        self.regain_due().is_some()
    }

    /// The resampler's quality and the fixed output rate ("Only when the device needs
    /// it" or "96 kHz"…): from the next song, and at once for the song playing.
    pub fn set_resampling(&mut self, quality: &str, resample_to: &str) {
        let quality = audioout::clean_quality(quality);
        let to = if audioout::fixed_rate(resample_to) != 0 { resample_to } else { audioout::RESAMPLE_AUTO };
        let rate_changed = {
            let mut s = self.shared.settings.lock().unwrap();
            if s.quality == quality && s.resample_to == to {
                return;
            }
            let changed = s.resample_to != to;
            s.quality = quality.into();
            s.resample_to = to.into();
            changed
        };
        let resampled = self.live_segment().is_some_and(|s| s.rate > 0 && s.song.rate != 0 && s.song.rate != s.rate);
        if rate_changed || resampled {
            self.replay_here();
        }
    }

    /// The sample format the device is opened with on the normal path ("32-bit float",
    /// "16-bit", "24-bit", "32-bit"): the device is opened again for the song playing.
    pub fn set_output_format(&mut self, setting: &str) {
        let setting = audioout::OUTPUT_FORMATS.iter().copied().find(|f| *f == setting).unwrap_or(audioout::FLOAT32);
        {
            let mut s = self.shared.settings.lock().unwrap();
            if s.output_format == setting {
                return;
            }
            s.output_format = setting.into();
        }
        if !self.bit_perfect {
            self.replay_here(); // bit-perfect playback chooses the format itself
        }
    }

    /// How floats become a device's integers: "Off", "TPDF" or "Noise shaping" (heard at once).
    pub fn set_dither(&self, mode: &str) {
        let n = match dither::Mode::from_name(mode) {
            dither::Mode::Off => 0,
            dither::Mode::Tpdf => 1,
            dither::Mode::Shaped => 2,
        };
        self.shared.dither_mode.store(n, Ordering::Relaxed);
    }

    /// Tests: the seed of the dither of the outputs opened from now on (0: from the clock).
    #[cfg(test)]
    pub fn set_dither_seed(&self, seed: u64) {
        self.shared.dither_seed.store(seed, Ordering::Relaxed);
    }

    /// Who knows the measured loudness of songs without ReplayGain tags (the app).
    pub fn set_loudness_source(&self, source: Option<LoudnessSource>) {
        *self.shared.loudness.lock().unwrap() = source;
    }

    /// The ReplayGain `path` would be played with as the settings are now.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn gain_for(&self, path: &str) -> Option<Applied> {
        self.shared.gain_for(path)
    }

    /// The rate chosen in `resample_to` (0: none) and the format `output_format` asks for.
    fn wanted(&self) -> (u32, Format) {
        let s = self.shared.settings.lock().unwrap();
        (audioout::fixed_rate(&s.resample_to), audioout::wanted_format(&s.output_format))
    }

    /// The song set to follow gaplessly.
    pub fn next_path(&self) -> Option<String> {
        self.shared.next.lock().unwrap().as_ref().map(|n| n.path.clone())
    }

    /// The song to go on with gaplessly when this one ends (None = stop there).
    pub fn set_next(&mut self, next: Option<(&str, Song)>) {
        self.set_next_blended(next, None);
    }

    /// `set_next()`; `blend` (2.42, the setting Crossfade): over how many seconds the song playing
    /// goes over into it, and how long the song playing is.
    pub fn set_next_blended(&mut self, next: Option<(&str, Song)>, blend: Option<(f64, f64)>) {
        let next = next.map(|(p, song)| {
            let song = if song.rate == 0 { song_of_file(p) } else { song };
            let o = self.plan_on_open_output(&song);
            let crossfade = blend.and_then(|b| self.crossfade_plan(&song, b));
            Next { path: p.to_string(), song, key: o.key, plan: o.plan, native: o.native, crossfade }
        });
        self.next_replaced(next.as_ref());
        *self.shared.next.lock().unwrap() = next;
    }

    /// How the open output would play `song` (without opening anything).
    fn plan_on_open_output(&self, song: &Song) -> Opened {
        let fixed = self.wanted().0;
        let Some(key) = self.output.key() else {
            return Opened { rate: song.rate, plan: None, native: false, key: (0, Format::F32, 0, false), fixed };
        };
        if !self.bit_perfect {
            let rate = self.rate_for(song.rate);
            return Opened { rate, plan: None, native: false, key: (rate, key.1, key.2, false), fixed };
        }
        let bp = self.output.bp().cloned().unwrap_or_default();
        if key.3 {
            let plan = bitperfect::plan(&bit_perfect_target(song, &bp.modes, fixed), &bp.modes, "");
            let native = plan.rate == song.rate;
            let key = (plan.rate, plan.format, plan.channels as u16, true);
            return Opened { rate: plan.rate, key, plan: Some(plan), native, fixed };
        }
        // bit-perfect playback could not have the device: the normal path (gain 1), without the
        // rate chosen in Settings, as `open_shared()` opened it (else no song would follow gaplessly)
        let rate = self.rate_with(song.rate, 0);
        let plan = bitperfect::plan(song, &[Mode::new(Format::F32, rate, rate, 2)], &bp.failure);
        Opened { rate, plan: Some(plan), native: false, key: (rate, key.1, key.2, false), fixed: 0 }
    }

    /// The output rate a song of `song_rate` gets on the open output.
    pub fn rate_for(&self, song_rate: u32) -> u32 {
        self.rate_with(song_rate, self.wanted().0)
    }

    /// `rate_for()` with `fixed` as the rate chosen in Settings (0: none).
    fn rate_with(&self, song_rate: u32, fixed: u32) -> u32 {
        match &self.output {
            Output::Cpal { rates, default_rate, steady, key, .. } => {
                let has = |r: u32| rates.iter().any(|(lo, hi)| *lo <= r && r <= *hi);
                let (fixed, steady) = if key.3 { (0, 0) } else { (fixed, *steady) };
                audioout::normal_rate(has, fixed, steady, song_rate).unwrap_or(*default_rate)
            }
            _ => self.test_rate(song_rate, fixed),
        }
    }

    /// The rate the test and null outputs run a song at on the normal path (`fixed`: the
    /// rate chosen in Settings, 0: none).
    fn test_rate(&self, song_rate: u32, fixed: u32) -> u32 {
        let rates = &self.test_device.rates;
        let has = |r: u32| audioout::fixed_usable(r, rates);
        audioout::normal_rate(has, fixed, self.test_device.steady, song_rate)
            .unwrap_or_else(|| rates.first().copied().unwrap_or(48_000))
    }

    pub fn info(&self) -> Option<OutputInfo> {
        if let Some(r) = &self.remote {
            let (device, bit_perfect) = if r.is_computer() {
                (tr!("{computer} (paired computer)", computer = r.to.name()), tr!("Not known here: the songs play on a paired computer"))
            } else {
                (tr!("{player} (network player)", player = r.to.name()), tr!("No: the songs play on a network player"))
            };
            return Some(OutputInfo {
                device: device.to_string(),
                bit_perfect: bit_perfect.to_string(),
                path: r.now().map(|n| n.1).unwrap_or_default(),
                facts: realhires::fidelity::Facts { playing: true, network: true, ..Default::default() },
                ..Default::default()
            });
        }
        let mut info = self.output.info()?.clone();
        let seg = self.live_segment();
        if let Some(seg) = &seg {
            info.resampled_from = (seg.song.rate != 0 && seg.song.rate != info.rate).then_some(seg.song.rate);
        }
        let key = self.output.key().unwrap_or((0, Format::F32, 0, false));
        if key.3 {
            let bits = seg.as_ref().map(|s| bitperfect::song_bits(&s.song)).unwrap_or(0);
            info.format = bitperfect::format_label(key.1, bits);
            info.song_bits = bits;
        }
        let (mode, quality) = {
            let s = self.shared.settings.lock().unwrap();
            (s.replaygain.clone(), s.quality.clone())
        };
        let playing = seg.as_ref().filter(|s| s.rate > 0 && s.song.rate > 0);
        let gain = playing.and_then(|s| s.gain.clone());
        let fixed = playing.map(|s| s.fixed).unwrap_or_else(|| self.wanted().0);
        info.bit_perfect = if !self.bit_perfect {
            bitperfect::OFF.into()
        } else {
            let bp = self.output.bp().cloned().unwrap_or_default();
            match seg.as_ref().filter(|s| s.plan.is_some() && s.rate > 0) {
                Some(s) => {
                    // 2.3: the equalizer is heard with bit-perfect playback too, and then says so;
                    // 2.5: so are ReplayGain and a fixed rate
                    // 2.6 (1e): a song with an equalizer of its own is heard with that one (Off: none)
                    let own = self.shared.song_eq.lock().unwrap().get(&s.path).cloned();
                    let eq = match own {
                        Some(own) => own.unwrap_or_default(),
                        None => self.shared.eq.lock().unwrap().1.clone(),
                    };
                    let eq_on = EqProcessor::new(&eq, s.rate as f64, CHANNELS).is_active();
                    let dsp_on = self.shared.dsp.lock().unwrap().used().is_some();
                    let vst = self.shared.vst.lock().unwrap().clone().map(|r| r.active_names()).unwrap_or_default();
                    let addons = self.shared.addon_audio.lock().unwrap().clone().map(|c| c.names()).unwrap_or_default();
                    let more = [
                        if replaygain::changes(gain.as_ref()) { replaygain::CHANGES.to_string() } else { String::new() },
                        if dsp_on { dspchain::DSP_ON.to_string() } else { String::new() }, // 2.5: the DSP chain
                        vsthost::on_text(&vst),                                                  // 2.5: VST
                        realhires::addons::on_text(&addons),                                     // 2.7: add-ons
                        audioout::fixed_reason(s.song.rate, s.rate, fixed),
                    ];
                    audioout::status(Some(&s.song), s.plan.as_ref(), bp.access(), &bp.label, true, eq_on, &more)
                }
                None => bitperfect::ON_IDLE.into(),
            }
        };
        info.replaygain = replaygain::row_text(&mode, gain.as_ref(), playing.is_some());
        info.replaygain_db = gain.as_ref().map(|g| g.gain_db);
        info.resampling = match playing {
            // 2.50.2: a TV or monitor stays at one rate, and the row says why the song is converted
            Some(s) if info.steady && !key.3 && s.song.rate != info.rate && fixed != info.rate => {
                audioout::steady_text(&audioout::resampling_text(s.song.rate, info.rate, info.soxr, &quality, fixed))
            }
            Some(s) => audioout::resampling_text(s.song.rate, info.rate, info.soxr, &quality, fixed),
            None => "—".into(),
        };
        info.dither = self.shared.dither().name().into();
        info.dsp_error = self.shared.dsp.lock().unwrap().refused.clone();
        info.path = seg.as_ref().map(|s| s.path.clone()).unwrap_or_default();
        // 2.38: an ASIO driver has no system mixer in between, also on the normal path
        info.facts = self.fidelity_facts(playing, &info, key.3 || self.output.is_asio(), gain.as_ref());
        Some(info)
    }

    /// 2.15 (item 14): what processes the sound of the song playing, in the order it runs (the
    /// equalizer heard, the DSP chain's FFmpeg filter, the VST plugins, the add-ons), at the rate
    /// it runs at, for the DSP score's test sound.  None while nothing plays here.
    pub fn processing(&self) -> Option<Processing> {
        if self.remote.is_some() {
            return None;
        }
        let seg = self.live_segment().filter(|s| s.rate > 0)?;
        let rate = seg.rate;
        let own = self.shared.song_eq.lock().unwrap().get(&seg.path).cloned();
        let eq = match own {
            Some(own) => own.unwrap_or_default(),
            None => self.shared.eq.lock().unwrap().1.clone(),
        };
        let eq = EqProcessor::new(&eq, rate as f64, CHANNELS).is_active().then_some(eq);
        let dsp = {
            let d = self.shared.dsp.lock().unwrap();
            if d.refused.is_empty() { d.used().and_then(|a| a.filter(rate as f64)) } else { None }
        };
        let vst = self.shared.vst.lock().unwrap().clone().filter(|r| r.active()).map(|r| {
            let version = r.version();
            (r, version)
        });
        let addons = self.shared.addon_audio.lock().unwrap().clone().map(|c| c.names()).unwrap_or_default();
        Some(Processing { rate, eq, dsp, vst, addons })
    }

    /// 2.15 (item 14): what the engine knows of the path the song playing takes, for the
    /// fidelity score: the device (for this app alone or through the system's mixer), the
    /// rates, formats and channels, the dither, ReplayGain, and whether the equalizer (the
    /// player's, the song's own or the output device's preset), the DSP chain, the VST plugins
    /// and the add-ons change the samples.
    fn fidelity_facts(&self, playing: Option<&Segment>, info: &OutputInfo, exclusive: bool, gain: Option<&replaygain::Applied>) -> realhires::fidelity::Facts {
        // (2.57: a silent song has none)
        let Some(s) = playing.filter(|_| !self.silent) else { return realhires::fidelity::Facts::default() };
        let own = self.shared.song_eq.lock().unwrap().get(&s.path).cloned();
        let eq = match own {
            Some(own) => own.unwrap_or_default(),
            None => self.shared.eq.lock().unwrap().1.clone(),
        };
        let dsp = {
            let d = self.shared.dsp.lock().unwrap();
            if d.refused.is_empty() { d.used().map(|a| a.len()).unwrap_or(0) } else { 0 }
        };
        realhires::fidelity::Facts {
            playing: true,
            network: false,
            codec: String::new(),
            lossy: s.song.is_lossy,
            // (the app knows how a paired computer's song came, `Player::output_info()`)
            smaller: false,
            verdict: None,
            exclusive,
            song_rate: s.song.rate,
            out_rate: info.rate,
            song_bits: s.song.bits,
            song_float: s.song.is_float,
            out_format: info.sample_format,
            song_channels: s.song.channels,
            // the decoder always gives the engine stereo (`decode_args_for()`: -ac 2)
            out_channels: CHANNELS as u32,
            dither: info.dither.clone(),
            volume: 1.0,
            replaygain_db: gain.filter(|g| replaygain::changes(Some(*g))).map(|g| g.gain_db),
            eq: EqProcessor::new(&eq, s.rate as f64, CHANNELS).is_active(),
            dsp,
            vst: self.shared.vst.lock().unwrap().clone().map(|r| r.active_names()).unwrap_or_default(),
            addons: self.shared.addon_audio.lock().unwrap().clone().map(|c| c.names()).unwrap_or_default(),
            // (the app adds the DSP score's measurement, `audioinfo::path_facts()`)
            measured: None,
        }
    }

    /// Play `path` from `start` seconds; returns the token of this song.
    /// `song` comes from the library (rate 0: ffprobe reads it).
    pub fn play(&mut self, path: &str, start: f64, song: Song) -> u64 {
        self.start(path, start, song, None, false)
    }

    fn start(&mut self, path: &str, start: f64, song: Song, token: Option<u64>, paused: bool) -> u64 {
        if let Some(r) = &self.remote {
            // 2.13: the network player fetches and plays it
            let token = token.unwrap_or_else(|| self.shared.new_id());
            r.load(token, path, self.remote_track.take(), start, paused);
            return token;
        }
        // 2.63: a song that Fix gave another name while it played goes on from the new file
        let path = &realhires::embed::where_now(path);
        let song = if song.rate == 0 || song.channels == 0 {
            let probed = song_of_file(path);
            if probed.rate > 0 {
                probed
            } else {
                song
            }
        } else {
            song
        };
        let gen = {
            let mut buf = self.shared.buf.lock().unwrap();
            buf.gen += 1;
            buf.items.clear();
            buf.frames = 0;
            buf.gen
        };
        // the new decoder uses the equalizer and the DSP chain as they are now: a restart still
        // waiting for them would replay a moment of the new song
        self.restart_due = None;
        if token.is_none() {
            *self.shared.transition.lock().unwrap() = None; // 2.42: it was the song before's
            // 2.6 (1z): what the songs before did no longer matters (as the Python engine's new
            // generation): a Started of the song replaced, not yet taken, was read as a gapless
            // follow and made the app ignore this song's failure
            self.shared.events.lock().unwrap().retain(|e| matches!(e, Event::OutputError(_) | Event::OutputDevice { .. }));
        }
        self.shared.paused.store(paused, Ordering::Relaxed);
        // the same song from another second (2.42): the song after it still follows
        let follows = token.and_then(|t| self.following(t));
        *self.shared.next.lock().unwrap() = None;
        self.shared.heard_seg.store(0, Ordering::Relaxed);
        self.shared.heard_frames.store(0, Ordering::Relaxed);
        // 2.54: a song paused while the device is lent waits at its place without one
        // (`resume()` starts it)
        self.lent &= paused;
        if self.lent {
            self.wait_for_device(path, start, song, token, follows)
        } else {
            self.start_on_device(path, start, song, token, follows, gen)
        }
    }

    /// 2.54: the song `path` paused at `start` while the device is lent: nothing is opened or
    /// decoded.
    fn wait_for_device(&mut self, path: &str, start: f64, song: Song, token: Option<u64>, follows: Following) -> u64 {
        self.unsaid |= token.is_none();
        let token = token.unwrap_or_else(|| self.shared.new_id());
        let seg = Segment {
            id: self.shared.new_id(),
            token,
            path: path.into(),
            start,
            rate: 0,
            song,
            plan: None,
            native: false,
            announce: false,
            gain: None,
            changed: false,
            fixed: 0,
            rg_version: None,
            eq_ffmpeg: false,
        };
        self.shared.segments.lock().unwrap().push(seg.clone());
        self.shared.started_seg.store(seg.id, Ordering::Relaxed);
        self.current = Some(seg);
        if let Some((path, song, blend)) = follows {
            self.set_next_blended(Some((&path, song)), blend);
        }
        token
    }

    /// `start()` once the song before is out of the way: the device opened for the song, and its
    /// decoder.
    fn start_on_device(&mut self, path: &str, start: f64, song: Song, token: Option<u64>, follows: Following, gen: u64) -> u64 {
        let opened = match self.open_for(&song) {
            Ok(o) => o,
            Err(e) => {
                self.last_error = e.clone();
                let token = token.unwrap_or_else(|| self.shared.new_id());
                let seg = Segment {
                    id: self.shared.new_id(),
                    token,
                    path: path.into(),
                    start,
                    rate: 0,
                    song,
                    plan: None,
                    native: false,
                    announce: true,
                    gain: None,
                    changed: false,
                    fixed: 0,
                    rg_version: None,
                    eq_ffmpeg: false,
                };
                self.shared.segments.lock().unwrap().push(seg.clone());
                self.shared.started_seg.store(seg.id, Ordering::Relaxed);
                // 2.6 (1z): one sentence for the LCD, the sound output's words in the log (12)
                let (message, entry) = failure(path, &e, playerror::STAGE_DEVICE);
                self.shared.events.lock().unwrap().push(Event::Failed { token, path: path.into(), message, entry });
                self.current = Some(seg);
                return token;
            }
        };
        self.last_error.clear();
        self.tell_device();
        let announce = std::mem::take(&mut self.unsaid) || token.is_none();
        let token = token.unwrap_or_else(|| self.shared.new_id());
        let seg = Segment {
            id: self.shared.new_id(),
            token,
            path: path.into(),
            start,
            rate: opened.rate,
            song,
            plan: opened.plan,
            native: opened.native,
            announce,
            gain: None,
            changed: false,
            fixed: opened.fixed,
            rg_version: None,
            eq_ffmpeg: false,
        };
        {
            let mut segs = self.shared.segments.lock().unwrap();
            if segs.len() > 64 {
                segs.drain(..32);
            }
            segs.push(seg.clone());
        }
        self.shared.started_seg.store(seg.id, Ordering::Relaxed);
        self.current = Some(seg.clone());
        if let Some((path, song, blend)) = follows {
            self.set_next_blended(Some((&path, song)), blend);
        }
        let mono = song.channels == 1;
        spawn_decoder(self.shared.clone(), Job { seg, gen, mono, key: opened.key });
        token
    }

    /// 2.50.2 (the user's report of 2026-12-24): the output just opened (or kept) is not the device
    /// chosen in Settings, because that one isn't connected: the player says so, once for each
    /// device the sound goes to, and once when the chosen one is there again.  (The phone's own
    /// media output menu says where its sound goes.)
    fn tell_device(&mut self) {
        if cfg!(target_os = "android") || self.silent {
            return;
        }
        let Some(info) = self.output.info() else { return };
        let (to, missing) = (info.device.clone(), !info.missing.is_empty());
        if missing && self.told.as_ref() == Some(&to) || !missing && self.told.is_none() {
            return;
        }
        self.told = missing.then(|| to.clone());
        self.shared.events.lock().unwrap().push(Event::OutputDevice { chosen: self.device.clone(), to, missing });
    }

    /// 2.50.2: the device the sound goes to while the one chosen in Settings isn't connected.
    pub fn instead(&self) -> Option<String> {
        self.output.info().filter(|i| !i.missing.is_empty()).map(|i| i.device.clone())
    }

    /// Make sure an output runs the right way for `song`.
    fn open_for(&mut self, song: &Song) -> Result<Opened, String> {
        // 2.38.2: an output that failed is closed first.  It was kept when it had the format and
        // rate this song needs, so after a device had been unplugged and plugged in again the
        // song "played" in silence
        if self.shared.dead.load(Ordering::Relaxed) {
            self.output = Output::None;
            self.shared.dead.store(false, Ordering::Relaxed);
        }
        if self.silent {
            return Ok(self.open_silent(song));
        }
        if self.manual || null_backend() {
            return Ok(self.open_test_output(song));
        }
        if self.bit_perfect {
            match self.open_bit_perfect(song) {
                Ok(o) => return Ok(o),
                Err(bp) => return self.open_shared(song, Some(bp)),
            }
        }
        self.open_shared(song, None)
    }

    /// The test and null outputs: the song's rate (or the test device's), and with
    /// bit-perfect playback the format `bitperfect::plan()` picks from the test device.
    fn open_test_output(&mut self, song: &Song) -> Opened {
        // English, shown with `i18n::tr()`
        let own = if self.manual { n_!("Test output") } else { n_!("Null output (no sound)") };
        let dev = self.test_device.clone();
        // 2.50.2: a test device with a name is the system's default output
        let missing = !dev.name.is_empty() && !self.device.is_empty() && self.device != dev.name && !dev.connected.contains(&self.device);
        let name = if dev.name.is_empty() {
            own.to_string()
        } else if self.device.is_empty() || missing {
            dev.name.clone()
        } else {
            self.device.clone()
        };
        let (fixed, wanted) = self.wanted();
        let (rate, format, channels, plan, exclusive, bp) = if !self.bit_perfect {
            // 2.5: the format `output_format` asks for, or the nearest the device has
            (self.test_rate(song.rate, fixed), audioout::pick_format(wanted, &dev.shared_formats), 2u32, None, false, None)
        } else if dev.busy {
            // the normal path in floats, without the rate chosen in Settings (as `open_shared()`)
            let normal = self.test_rate(song.rate, 0);
            let plan = bitperfect::plan(song, &[Mode::new(Format::F32, normal, normal, 2)], bitperfect::BUSY);
            let bp = BpDevice { access: Some(Access::Direct), label: name.clone(), failure: bitperfect::BUSY.into(), ..Default::default() };
            (normal, Format::F32, 2, Some(plan), false, Some(bp))
        } else {
            let modes: Vec<Mode> = if dev.rates.is_empty() && dev.formats.is_empty() {
                vec![]
            } else {
                let rates: Vec<u32> =
                    if dev.rates.is_empty() { bitperfect::STANDARD_RATES.to_vec() } else { dev.rates.clone() };
                let formats: Vec<Format> = if dev.formats.is_empty() { Format::ALL.to_vec() } else { dev.formats.clone() };
                formats.iter().flat_map(|f| rates.iter().map(move |r| Mode::new(*f, *r, *r, 2))).collect()
            };
            let plan = bitperfect::plan(&bit_perfect_target(song, &modes, fixed), &modes, "");
            let bp = BpDevice { access: Some(Access::Direct), label: name.clone(), modes, ..Default::default() };
            (plan.rate, plan.format, plan.channels, Some(plan), true, Some(bp))
        };
        let rate = if rate == 0 { 48_000 } else { rate };
        let key: OutKey = (rate, format, channels as u16, exclusive);
        let same = self.output.info().is_some_and(|i| i.device == name);
        if self.output.key() != Some(key) || !same || !matches!(self.output, Output::Null { .. } | Output::Manual { .. }) {
            self.default_id =
                (!dev.name.is_empty() && (self.device.is_empty() || missing)).then(|| (dev.name.clone(), Instant::now()));
            let info = OutputInfo {
                device: name,
                missing: if missing { self.device.clone() } else { String::new() },
                steady: dev.steady > 0 && !exclusive,
                rate,
                channels: channels as u16,
                format: bitperfect::format_label(format, 0),
                resampled_from: None,
                soxr: has_soxr(),
                sample_format: format,
                format_note: if exclusive || self.bit_perfect { String::new() } else { audioout::format_note(wanted, format) },
                ..Default::default()
            };
            debug_opened(&info);
            if let Output::Null { stop, .. } = &self.output {
                stop.store(true, Ordering::Relaxed);
            }
            self.output = if self.manual {
                Output::Manual { state: RenderState::new(&self.shared, rate), info, key, bp: bp.clone() }
            } else {
                let stop = Arc::new(AtomicBool::new(false));
                spawn_null(self.shared.clone(), rate, stop.clone(), format);
                Output::Null { stop, info, key, bp: bp.clone() }
            };
        } else {
            // the same device keeps running: the reason (busy or not) is the latest one
            match &mut self.output {
                Output::Null { bp: b, info, .. } | Output::Manual { bp: b, info, .. } => {
                    *b = bp;
                    info.format_note =
                        if exclusive || self.bit_perfect { String::new() } else { audioout::format_note(wanted, format) };
                }
                _ => {}
            }
        }
        let native = plan.as_ref().is_some_and(|p| exclusive && p.rate == song.rate);
        let fixed = if self.bit_perfect && !exclusive { 0 } else { fixed };
        Opened { rate, plan, native, key, fixed }
    }

    /// The device as the user chose it (or the system's default, `default_output()`), and whether
    /// it is the default because the one chosen isn't connected.
    fn cpal_device(&self) -> Option<(cpal::Device, bool)> {
        let host = cpal::default_host();
        if self.device.is_empty() {
            return default_output(&host).map(|d| (d, false));
        }
        #[cfg(target_os = "android")]
        if let Some(d) = android_device(&host, &self.device) {
            return Some((d, false));
        }
        host.output_devices()
            .ok()
            .and_then(|mut it| it.find(|d| d.description().map(|x| x.name() == self.device).unwrap_or(false)))
            .map(|d| (d, false))
            // (Android names its default device itself, and its media output menu shows where the sound goes)
            .or_else(|| default_output(&host).map(|d| (d, !cfg!(target_os = "android"))))
    }

    /// The device the normal path opens: `cpal_device()`, or (Windows, 2.38) the ASIO driver chosen.
    /// ASIO loads one driver at a time, so the driver open now is kept when it is the one chosen,
    /// and any other output is closed before the driver is looked up (else it could not be loaded).
    /// A driver that cannot be had leaves the system's default device.
    fn output_device(&mut self) -> Option<(cpal::Device, bool)> {
        #[cfg(windows)]
        if let Some(driver) = asio_driver(&self.device).map(str::to_string) {
            if let Output::Cpal { handle, .. } = &self.output {
                if crate::audio_asio::is_asio(handle) && handle.id().is_ok_and(|i| i.id() == driver) {
                    return Some((handle.clone(), false));
                }
            }
            self.output = Output::None;
            return crate::audio_asio::device(&driver).map(|d| (d, false)).or_else(|| self.cpal_device());
        }
        self.cpal_device()
    }

    /// The song playing on the system's default output moves to the new default at its position
    /// when the user makes another device the default (headphones plugged in).
    ///
    /// Windows (2.6.1): the default is opened as the endpoint it is now (`default_output()`), which
    /// cpal does not move to another device, so it is asked for every `DEFAULT_CHECK`.  macOS
    /// (2.50.2) moves the stream by itself, but it then plays there at the rate of the device
    /// before, and the player went on naming that one; the stream says that it was moved
    /// (`stream_error()`), and is opened again once the system has settled (`MOVED_AFTER`).
    fn follow_default(&mut self) {
        let Some((id, checked)) = &mut self.default_id else { return };
        let test = matches!(self.output, Output::Null { .. } | Output::Manual { .. });
        if cfg!(windows) && !test {
            if checked.elapsed() < DEFAULT_CHECK {
                return;
            }
            *checked = Instant::now();
        } else {
            let mut moved = self.shared.moved.lock().unwrap();
            if moved.is_none_or(|t| t.elapsed() < MOVED_AFTER) {
                return;
            }
            *moved = None;
        }
        let id = id.clone();
        if matches!(self.output, Output::None) {
            self.default_id = None;
            return;
        }
        let now = if test { Some(self.test_device.name.clone()) } else { default_endpoint_id(&cpal::default_host()) };
        if default_changed(&id, now.as_deref()) {
            self.default_id = None;
            self.restart_here();
        }
    }

    /// The id of the system's default output when `device` was opened as it (`follow_default()`).
    #[cfg_attr(target_os = "android", allow(dead_code))]
    fn opened_default(&self, device: &cpal::Device, missing: bool) -> Option<(String, Instant)> {
        if cfg!(target_os = "android") || !(self.device.is_empty() || missing) {
            return None;
        }
        device.id().ok().map(|i| (i.id().to_string(), Instant::now()))
    }

    /// Android (issue #13 item 9): the phone's output went away (headphones pulled out or plugged
    /// in, a Bluetooth or USB device gone; AAudio then gives up its stream), so the song goes on
    /// at its position, paused or playing, on the device music plays on now, or on the one chosen
    /// in Settings when it is still there (`cpal_device()`).  An output that keeps going away
    /// (again after `REROUTE_MOST` reroutes in `REROUTE_WITHIN`) has failed: the song stops with
    /// the output's error, as on the desktop.
    fn reroute(&mut self) {
        let lost = {
            let mut lost = self.shared.lost.lock().unwrap();
            match *lost {
                Some(t) if t.elapsed() >= REROUTE_AFTER => lost.take(),
                _ => None,
            }
        };
        if lost.is_none() {
            return;
        }
        self.rerouted.retain(|t| t.elapsed() < REROUTE_WITHIN);
        if self.rerouted.len() >= REROUTE_MOST {
            self.rerouted.clear();
            let e: cpal::Error = cpal::ErrorKind::DeviceNotAvailable.into();
            let words = e.to_string();
            self.shared.output_failed(&words);
            return;
        }
        self.rerouted.push(Instant::now());
        realhires::applog::info("playback", "The audio output went away; the song goes on on the output the phone plays music on now.");
        self.restart_here();
    }

    /// The normal path: the song's rate when the device runs at it, else its
    /// default rate (FFmpeg resamples).  `bp`: bit-perfect playback could not
    /// have the device (gain 1 even so; the Playback info says why).
    fn open_shared(&mut self, song: &Song, bp: Option<BpDevice>) -> Result<Opened, String> {
        let song_rate = song.rate;
        let Some((device, missing)) = self.output_device() else {
            self.output = Output::None;
            // (English: it goes to the log, and `playerror::classify()` reads it, 2.6 1z)
            return Err(n_!("No audio output device was found.").into());
        };
        let name = device_name(&device).unwrap_or_else(|| n_!("Output").into());
        // 2.5: the rate chosen in Settings when the device runs at it, and the format asked for (or
        // the nearest the device has); bit-perfect playback that could not have the device plays floats
        let (fixed, wanted) = if bp.is_some() { (0, Format::F32) } else { self.wanted() };
        let steady = steady_rate_of(&device);
        let config = choose_config(&device, song_rate, fixed, steady, wanted)?;
        let rate = config.sample_rate();
        let format = config.sample_format();
        let ours = format_of(format).unwrap_or(Format::F32);
        let note = if bp.is_some() { String::new() } else { audioout::format_note(wanted, ours) };
        let plan = bp.as_ref().map(|b| bitperfect::plan(song, &[Mode::new(Format::F32, rate, rate, 2)], &b.failure));
        let missing_name = if missing { self.device.clone() } else { String::new() };
        if let Output::Cpal { info, device: dev, key, bp: old, .. } = &mut self.output {
            if info.rate == rate && *dev == name && !key.3 && key.1 == ours {
                *old = bp;
                info.format_note = note;
                info.missing = missing_name;
                let key = *key;
                return Ok(Opened { rate, plan, native: false, key, fixed });
            }
        }
        self.output = Output::None; // close the old stream first
        let channels = config.channels();
        let rates: Vec<(u32, u32)> = device
            .supported_output_configs()
            .map(|it| {
                it.filter(|r| matches!(r.sample_format(), cpal::SampleFormat::F32 | cpal::SampleFormat::I32 | cpal::SampleFormat::I16 | cpal::SampleFormat::U16))
                    .map(|r| (r.min_sample_rate(), r.max_sample_rate()))
                    .collect()
            })
            .unwrap_or_default();
        let default_rate = device.default_output_config().map(|c| c.sample_rate()).unwrap_or(rate);
        let stream = build_stream(&device, &config.config(), format, self.shared.clone())?;
        stream.play().map_err(|e| tr!("The audio output could not start: {e}.", e = e))?;
        let info = OutputInfo {
            device: name.clone(),
            missing: missing_name,
            steady: steady > 0,
            rate,
            channels,
            format: match format_of(format) {
                Some(f) => bitperfect::format_label(f, 0),
                None => format_label(format),
            },
            resampled_from: None,
            soxr: has_soxr(),
            sample_format: ours,
            format_note: note,
            ..Default::default()
        };
        debug_opened(&info);
        let key: OutKey = (rate, ours, channels, false);
        self.default_id = self.opened_default(&device, missing);
        self.output = Output::Cpal { _stream: stream, handle: device, info, device: name, rates, default_rate, steady: if steady > 0 { rate } else { 0 }, key, bp };
        Ok(Opened { rate, plan, native: false, key, fixed })
    }

    /// Bit-perfect playback: the device for this app alone, at the song's rate
    /// in the best format it has.  Err: why it could not be had (the normal
    /// path then plays the song).
    fn open_bit_perfect(&mut self, song: &Song) -> Result<Opened, BpDevice> {
        // the device open now for this app alone: plan from what it offered (probing it would find it busy)
        let open_bp = match (&self.output, self.output.key()) {
            (o, Some(k)) if k.3 => o.bp().filter(|b| b.chosen == self.device).cloned(),
            (o, Some(_)) => {
                // it could not be had a moment ago: the normal path again, without closing it to ask
                if let Some(b) = o.bp().filter(|b| {
                    b.chosen == self.device && !b.failure.is_empty() && b.probed.is_some_and(|t| t.elapsed() < REPROBE)
                }) {
                    return Err(b.clone());
                }
                None
            }
            _ => None,
        };
        let found = match open_bp {
            Some(b) => b,
            None => {
                self.output = Output::None; // close the device first, or it is busy for the probe
                self.probe_bit_perfect()?
            }
        };
        let fixed = self.wanted().0;
        let plan = bitperfect::plan(&bit_perfect_target(song, &found.modes, fixed), &found.modes, "");
        let key: OutKey = (plan.rate, plan.format, plan.channels as u16, true);
        let native = plan.rate == song.rate;
        if self.output.key() == Some(key) {
            return Ok(Opened { rate: plan.rate, plan: Some(plan), native, key, fixed });
        }
        self.output = Output::None;
        self.open_exclusive(&found, &plan).map_err(|failure| BpDevice { failure, ..found.clone() })?;
        Ok(Opened { rate: plan.rate, plan: Some(plan), native, key, fixed })
    }

    /// What the device offers for this app alone (Windows: WASAPI exclusive
    /// mode; Linux: the ALSA hardware device; macOS: the device's rates).
    fn probe_bit_perfect(&self) -> Result<BpDevice, BpDevice> {
        let stamp = |mut b: BpDevice| {
            b.probed = Some(Instant::now());
            b
        };
        self.probe_device().map(stamp).map_err(stamp)
    }

    fn probe_device(&self) -> Result<BpDevice, BpDevice> {
        let chosen = self.device.clone();
        #[cfg(windows)]
        {
            // 2.38: an ASIO driver takes the samples without the Windows mixer at every rate it accepts
            if let Some(driver) = asio_driver(&chosen) {
                let label = format!("{ASIO_PREFIX}{driver}");
                let fail = |failure: String| BpDevice { chosen: chosen.clone(), access: Some(Access::Asio), label: label.clone(), failure, ..Default::default() };
                let Some(device) = crate::audio_asio::device(driver) else {
                    return Err(fail(bitperfect::failure_reason(n_!("its ASIO driver could not be loaded"))));
                };
                let modes = supported_modes(&device).map_err(|e| fail(cpal_failure(&e)))?;
                if modes.is_empty() {
                    return Err(fail(bitperfect::failure_reason(n_!("its ASIO driver takes no format this player writes"))));
                }
                return Ok(BpDevice { chosen: chosen.clone(), access: Some(Access::Asio), label, modes, ..Default::default() });
            }
            match crate::audio_wasapi::probe(&chosen) {
                Ok((label, modes)) => Ok(BpDevice { chosen, access: Some(Access::Wasapi), label, modes, ..Default::default() }),
                Err(e) => Err(BpDevice { chosen, access: Some(Access::Wasapi), label: e.device.clone(), failure: e.reason(), ..Default::default() }),
            }
        }
        #[cfg(target_os = "linux")]
        {
            let (hw, device) = self.alsa_hw_device();
            let fail = |failure: String| BpDevice { chosen: chosen.clone(), access: Some(Access::Alsa), label: hw.clone(), failure, ..Default::default() };
            let Some(device) = device else {
                // the details are English, as the core's sentence around them; shown with `tr_text()`
                return Err(fail(bitperfect::failure_reason(&tr!("the ALSA device {hw} was not found", hw = &hw))));
            };
            let modes = supported_modes(&device).map_err(|e| fail(cpal_failure(&e)))?;
            if modes.is_empty() {
                return Err(fail(bitperfect::failure_reason(n_!("it takes no stereo format this player writes"))));
            }
            Ok(BpDevice { chosen: chosen.clone(), access: Some(Access::Alsa), label: hw.clone(), modes, ..Default::default() })
        }
        #[cfg(target_os = "macos")]
        {
            let fail = |failure: String| BpDevice { chosen: chosen.clone(), access: Some(Access::CoreAudio), failure, ..Default::default() };
            let Some((device, _)) = self.cpal_device() else {
                return Err(fail(bitperfect::failure_reason(n_!("no output device was found"))));
            };
            let label = device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| n_!("Output").into());
            let modes = supported_modes(&device).map_err(|e| fail(cpal_failure(&e)))?;
            if modes.is_empty() {
                return Err(fail(bitperfect::failure_reason(n_!("CoreAudio lists no sample rate for it"))));
            }
            Ok(BpDevice { chosen: chosen.clone(), access: Some(Access::CoreAudio), label, modes, ..Default::default() })
        }
        // APK 1.1: Android 14 and later, a USB device's bit-perfect mixer
        #[cfg(target_os = "android")]
        {
            match crate::androidbitperfect::probe(&chosen) {
                Ok((label, modes)) => Ok(BpDevice { chosen, access: Some(Access::Android), label, modes, ..Default::default() }),
                Err((label, failure)) => Err(BpDevice { chosen, access: Some(Access::Android), label, failure, ..Default::default() }),
            }
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos", target_os = "android")))]
        {
            Err(BpDevice { chosen, failure: bitperfect::failure_reason(n_!("this system has no way to do that")), ..Default::default() })
        }
    }

    /// Linux: the ALSA hardware device of the chosen output's card (or card 0),
    /// as "hw:1", and cpal's device for it (cpal lists it as "hw:CARD=…,DEV=…").
    #[cfg(target_os = "linux")]
    fn alsa_hw_device(&self) -> (String, Option<cpal::Device>) {
        let cards = std::fs::read_to_string("/proc/asound/cards").map(|t| bitperfect::alsa_cards(&t)).unwrap_or_default();
        let host = cpal::default_host();
        // the chosen device's ALSA name ("front:CARD=PCH,DEV=0"), or "default"
        let chosen = if self.device.is_empty() {
            "default".to_string()
        } else {
            host.output_devices()
                .ok()
                .and_then(|mut it| it.find(|d| d.description().map(|x| x.name() == self.device).unwrap_or(false)))
                .and_then(|d| d.id().ok().map(|i| i.id().to_string()))
                .unwrap_or_else(|| self.device.clone())
        };
        let hw = bitperfect::alsa_device(&chosen, &cards);
        let device = host.output_devices().ok().and_then(|mut it| {
            it.find(|d| {
                d.id().map(|i| i.id().starts_with("hw:") && bitperfect::alsa_device(i.id(), &cards) == hw).unwrap_or(false)
            })
        });
        (hw, device)
    }

    /// Open the device found by `probe_bit_perfect` as `plan` says.  Err: the reason.
    fn open_exclusive(&mut self, found: &BpDevice, plan: &Plan) -> Result<(), String> {
        let key: OutKey = (plan.rate, plan.format, plan.channels as u16, true);
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
        let mut info = OutputInfo {
            device: found.label.clone(),
            // (WASAPI opens the default device when the one chosen isn't there, and names it)
            missing: if found.access == Some(Access::Wasapi) && !found.chosen.is_empty() && found.label != found.chosen {
                found.chosen.clone()
            } else {
                String::new()
            },
            rate: plan.rate,
            channels: plan.channels as u16,
            format: bitperfect::format_label(plan.format, 0),
            resampled_from: None,
            soxr: has_soxr(),
            sample_format: plan.format,
            ..Default::default()
        };
        debug_opened(&info);
        #[cfg(windows)]
        {
            // 2.38: an ASIO driver through cpal, in the format and at the rate the plan says
            if found.access == Some(Access::Asio) {
                let device = asio_driver(&found.chosen)
                    .and_then(crate::audio_asio::device)
                    .ok_or_else(|| bitperfect::failure_reason(n_!("its ASIO driver could not be loaded")))?;
                self.open_exact(device, found, plan, info, key)?;
                self.default_id = None;
                return Ok(());
            }
            let out = crate::audio_wasapi::open(&found.chosen, plan.rate, plan.format, plan.channels, self.shared.clone())
                .map_err(|e| e.reason())?;
            self.default_id = None;
            self.output = Output::Wasapi { _out: out, info, key, bp: found.clone() };
            Ok(())
        }
        #[cfg(target_os = "android")]
        {
            let out = crate::androidbitperfect::open(&found.label, plan.rate, plan.format, plan.channels, self.shared.clone())?;
            self.output = Output::Android { _out: out, info, key, bp: found.clone() };
            Ok(())
        }
        #[cfg(not(any(windows, target_os = "android")))]
        {
            #[cfg(target_os = "linux")]
            let device = self.alsa_hw_device().1;
            #[cfg(not(target_os = "linux"))]
            let device = self.cpal_device().map(|(d, missing)| {
                if missing {
                    info.missing = found.chosen.clone();
                }
                d
            });
            let Some(device) = device else {
                return Err(bitperfect::failure_reason(n_!("the device is gone")));
            };
            // macOS moves a stream on the system's default here too; ALSA's hardware device stays
            #[cfg(target_os = "macos")]
            let id = self.opened_default(&device, !info.missing.is_empty());
            #[cfg(not(target_os = "macos"))]
            let id = None;
            self.open_exact(device, found, plan, info, key)?;
            self.default_id = id;
            Ok(())
        }
    }

    /// Bit-perfect playback through cpal (Linux, macOS, and ASIO on Windows): `device` opened at the
    /// plan's rate in its format, the floats written as the device's integers exactly.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    fn open_exact(&mut self, device: cpal::Device, found: &BpDevice, plan: &Plan, info: OutputInfo, key: OutKey) -> Result<(), String> {
        let config = cpal::StreamConfig {
            channels: plan.channels as u16,
            sample_rate: plan.rate,
            buffer_size: cpal::BufferSize::Default,
        };
        let stream = build_exact_stream(&device, &config, plan.format, self.shared.clone()).map_err(|e| cpal_failure(&e))?;
        stream.play().map_err(|e| bitperfect::failure_reason(&e.to_string()))?;
        let rates = vec![(plan.rate, plan.rate)];
        self.output = Output::Cpal {
            _stream: stream,
            handle: device,
            info,
            device: found.label.clone(),
            rates,
            default_rate: plan.rate,
            steady: 0,
            key,
            bp: Some(found.clone()),
        };
        Ok(())
    }

    pub fn pause(&self) {
        if let Some(r) = &self.remote {
            return r.pause();
        }
        self.shared.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&mut self) {
        if let Some(r) = &self.remote {
            return r.resume();
        }
        self.shared.paused.store(false, Ordering::Relaxed);
        if std::mem::take(&mut self.lent) && (matches!(self.output, Output::None) || self.current.as_ref().is_some_and(|c| c.rate == 0)) {
            // 2.54: the device was lent: the song takes it again and goes on where it was
            self.restart_here();
        }
    }

    /// 2.54 (the user's report of 2026-12-25, "no audio from the music video"): pauses the song
    /// and leaves the sound device to other programs until the song plays on.  A paused song kept
    /// its output open, which is silence for the system's mixer; but a device that this app has
    /// for itself (`Output::alone()`) stayed closed to everything else, so a music video shown in
    /// the player had no sound.
    pub fn lend_device(&mut self) {
        self.pause();
        if self.remote.is_some() {
            return; // (the songs play on another device)
        }
        self.lent = true;
        if self.output.alone() {
            self.unsaid |= self.heard_segment().is_none() && self.current.as_ref().is_some_and(|c| c.announce);
            self.close_output();
        }
    }

    /// 2.57 (the user's ask of 2026-12-26: "you could play the music video with sound but the song
    /// will be muted"): the song goes on without a sound (`on`), at its place and in its time, and
    /// leaves the sound device to the video, also one this app has for itself (`Output::alone()`);
    /// then it is heard again, on its device.  Returns whether the device had been this app's
    /// alone.  A song on another device is left as it is.
    pub fn set_silent(&mut self, on: bool) -> bool {
        if self.silent == on {
            return false;
        }
        let alone = self.output.alone();
        self.silent = on;
        if self.remote.is_none() {
            self.unsaid |= self.heard_segment().is_none() && self.current.as_ref().is_some_and(|c| c.announce);
            self.restart_here();
        }
        alone
    }

    pub fn is_silent(&self) -> bool {
        self.silent
    }

    /// The output of a silent song: a timer.
    fn open_silent(&mut self, song: &Song) -> Opened {
        let rate = if song.rate == 0 { 48_000 } else { song.rate };
        let key: OutKey = (rate, Format::F32, CHANNELS as u16, false);
        if self.output.key() != Some(key) || !matches!(self.output, Output::Null { .. }) {
            self.close_output();
            let info = OutputInfo {
                device: n_!("None (the music video is heard)").to_string(),
                rate,
                channels: CHANNELS as u16,
                format: bitperfect::format_label(Format::F32, 0),
                soxr: has_soxr(),
                sample_format: Format::F32,
                ..Default::default()
            };
            debug_opened(&info);
            let stop = Arc::new(AtomicBool::new(false));
            spawn_null(self.shared.clone(), rate, stop.clone(), Format::F32);
            self.output = Output::Null { stop, info, key, bp: None };
        }
        Opened { rate, plan: None, native: false, key, fixed: 0 }
    }

    /// Closes the output (the null output's thread is told to stop, as when the engine goes).
    fn close_output(&mut self) {
        if let Output::Null { stop, .. } = &self.output {
            stop.store(true, Ordering::Relaxed);
        }
        self.output = Output::None;
        self.default_id = None;
    }

    /// Tests: whether an output is open.
    #[cfg(test)]
    pub fn has_output(&self) -> bool {
        !matches!(self.output, Output::None)
    }

    pub fn is_paused(&self) -> bool {
        if let Some(r) = &self.remote {
            return r.is_paused();
        }
        self.shared.paused.load(Ordering::Relaxed)
    }

    /// Paused at `start` without a sound: for the song remembered from last time.
    pub fn cue(&mut self, path: &str, start: f64, song: Song) -> u64 {
        self.start(path, start, song, None, true)
    }

    pub fn seek(&mut self, seconds: f64) {
        if let Some(r) = &self.remote {
            return r.seek(seconds);
        }
        if let Some(cur) = self.heard_segment().or_else(|| self.current.clone()) {
            let paused = self.is_paused();
            self.start(&cur.path, seconds.max(0.0), cur.song, Some(cur.token), paused);
        }
    }

    pub fn stop(&mut self) {
        if let Some(r) = &self.remote {
            r.stop();
        }
        let mut buf = self.shared.buf.lock().unwrap();
        buf.gen += 1;
        buf.items.clear();
        buf.frames = 0;
        drop(buf);
        *self.shared.next.lock().unwrap() = None;
        *self.shared.transition.lock().unwrap() = None;
        self.shared.heard_seg.store(0, Ordering::Relaxed);
        self.shared.started_seg.store(0, Ordering::Relaxed);
        self.current = None;
    }

    fn heard_segment(&self) -> Option<Segment> {
        let id = self.shared.heard_seg.load(Ordering::Relaxed);
        if id == 0 {
            None
        } else {
            self.shared.segment(id)
        }
    }

    /// The token and path of the song being heard (or about to be).
    pub fn now(&self) -> Option<(u64, String)> {
        if let Some(r) = &self.remote {
            return r.now();
        }
        self.heard_segment().or_else(|| self.current.clone()).map(|s| (s.token, s.path))
    }

    /// Seconds into the song being heard.
    pub fn position(&self) -> Option<f64> {
        if let Some(r) = &self.remote {
            return r.position();
        }
        match self.heard_segment() {
            Some(s) if s.rate > 0 => {
                Some(s.start + self.shared.heard_frames.load(Ordering::Relaxed) as f64 / s.rate as f64)
            }
            _ => self.current.as_ref().map(|s| s.start),
        }
    }

    pub fn take_events(&self) -> Vec<Event> {
        let mut events = std::mem::take(&mut *self.shared.events.lock().unwrap());
        if let Some(r) = &self.remote {
            events.extend(r.take_events());
        }
        events
    }

    /// Whether `frames` frames are buffered, or the decoder has reached the end.
    pub fn ready(&self, frames: usize) -> bool {
        let buf = self.shared.buf.lock().unwrap();
        buf.frames >= frames || matches!(buf.items.back(), Some(Item::Finish(_, false, _)) | Some(Item::Fail(..)))
    }

    /// Seconds of audio decoded but not heard yet.
    pub fn buffered(&self) -> f64 {
        let frames = self.shared.buf.lock().unwrap().frames;
        let rate = self.info().map(|i| i.rate).unwrap_or(48_000).max(1);
        frames as f64 / rate as f64
    }

    /// Tests: take `frames` stereo frames as a sound device would.
    pub fn pull(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * CHANNELS];
        if let Output::Manual { state, .. } = &mut self.output {
            render(&self.shared, state, &mut out, CHANNELS);
        }
        out
    }

    /// Tests: take `frames` frames as the device's integers (the open output's
    /// format, which must be an integer one), as a cpal or WASAPI stream writes them.
    pub fn pull_ints(&mut self, frames: usize) -> Vec<i32> {
        let format = self.output.key().map(|k| k.1).unwrap_or(Format::F32);
        assert!(format != Format::F32, "the test output takes floats");
        let mut out = vec![0i32; frames * CHANNELS];
        if let Output::Manual { state, .. } = &mut self.output {
            render_ints(&self.shared, state, &mut out, CHANNELS, format);
        }
        out
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        realhires::embed::remove_release_hook(self.release_hook);
        self.stop();
        if let Output::Null { stop, .. } = &self.output {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

fn spawn_null(shared: Arc<Shared>, rate: u32, stop: Arc<AtomicBool>, format: Format) {
    std::thread::Builder::new()
        .name("player-null-output".into())
        .spawn(move || {
            let mut st = RenderState::new(&shared, rate);
            let block = 1024usize;
            let mut out = vec![0.0f32; block * CHANNELS];
            let mut ints = vec![0i32; block * CHANNELS];
            let start = Instant::now();
            let mut done: u64 = 0;
            while !stop.load(Ordering::Relaxed) {
                // as a device of that format would be fed (integers through the dither's path)
                if format == Format::F32 {
                    render(&shared, &mut st, &mut out, CHANNELS);
                } else {
                    render_ints(&shared, &mut st, &mut ints, CHANNELS, format);
                }
                done += block as u64;
                let due = start + Duration::from_secs_f64(done as f64 / rate as f64);
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
            }
        })
        .expect("null output thread");
}

/// What a cpal device offers bit-perfect playback: every format the engine
/// writes, with its channels and rates.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn supported_modes(device: &cpal::Device) -> Result<Vec<Mode>, cpal::Error> {
    Ok(device
        .supported_output_configs()?
        .filter_map(|r| {
            format_of(r.sample_format()).map(|f| Mode::new(f, r.min_sample_rate(), r.max_sample_rate(), r.channels() as u32))
        })
        .collect())
}

/// The configuration of the normal path: the rate chosen in Settings (`fixed`, 0: none)
/// when the device can run at it, else the one a TV stays at (2.50.2: `steady`, 0: none), else
/// the song's own rate when it can, else the device's default rate; in the format asked for
/// (`wanted`) or the nearest the device has at that rate (`audioout::pick_format`), stereo
/// preferred.
fn choose_config(device: &cpal::Device, song_rate: u32, fixed: u32, steady: u32, wanted: Format) -> Result<cpal::SupportedStreamConfig, String> {
    use cpal::SampleFormat as F;
    let ranges: Vec<cpal::SupportedStreamConfigRange> =
        device.supported_output_configs().map(|it| it.collect()).unwrap_or_default();
    // the best configuration at `rate`: our formats first (as `pick_format` orders them), then U16
    let at = |rate: u32| -> Option<cpal::SupportedStreamConfig> {
        if rate == 0 {
            return None;
        }
        let here: Vec<&cpal::SupportedStreamConfigRange> =
            ranges.iter().filter(|r| r.min_sample_rate() <= rate && rate <= r.max_sample_rate()).collect();
        let offered: Vec<Format> = here.iter().filter_map(|r| format_of(r.sample_format())).collect();
        let pick = (!offered.is_empty()).then(|| audioout::pick_format(wanted, &offered));
        here.iter()
            .filter(|r| match pick {
                Some(f) => format_of(r.sample_format()) == Some(f),
                None => r.sample_format() == F::U16,
            })
            .min_by_key(|r| if r.channels() == 2 { 0 } else { 1 })
            .map(|r| (*r).with_sample_rate(rate))
    };
    if let Some(c) = audioout::normal_rate(|r| at(r).is_some(), fixed, steady, song_rate).and_then(at) {
        return Ok(c);
    }
    let def = device.default_output_config().map_err(|e| tr!("The audio device has no usable format: {e}.", e = e))?;
    if let Some(c) = at(def.sample_rate()) {
        return Ok(c);
    }
    if format_of(def.sample_format()).is_some() || def.sample_format() == F::U16 {
        return Ok(def);
    }
    Err(tr!("The audio device supports no sample format this player can write.").to_string())
}

fn build_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: cpal::SampleFormat,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String> {
    use cpal::SampleFormat as F;
    let err = |e: cpal::Error| tr!("The audio output could not be opened: {e}.", e = e);
    // 2.5: integers are made by `render_ints()`: exact for samples that are the file's own,
    // dithered as the setting says for the others
    match format {
        F::F32 => stream_of::<f32>(device, config, shared, |x| x).map_err(err),
        F::I32 => int_stream_of::<i32>(device, config, shared, Format::I32, |x| x).map_err(err),
        F::I24 => int_stream_of::<cpal::I24>(device, config, shared, Format::I24, cpal::I24::new_unchecked).map_err(err),
        F::I16 => int_stream_of::<i16>(device, config, shared, Format::I16, |x| x as i16).map_err(err),
        F::U16 => stream_of::<u16>(device, config, shared, <u16 as cpal::FromSample<f32>>::from_sample_).map_err(err),
        other => Err(tr!("The audio device wants {format} samples, which this player cannot write.", format = format!("{other:?}"))),
    }
}

/// A stream that writes the floats as the device's integers exactly
/// (`render_ints()`: round(x * 2^(bits - 1)), clamped; with the equalizer on, dithered).
#[cfg_attr(target_os = "android", allow(dead_code))]
fn build_exact_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: Format,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, cpal::Error> {
    match format {
        Format::F32 => stream_of::<f32>(device, config, shared, |x| x),
        Format::I16 => int_stream_of::<i16>(device, config, shared, Format::I16, |x| x as i16),
        Format::I32 => int_stream_of::<i32>(device, config, shared, Format::I32, |x| x),
        Format::I24 => int_stream_of::<cpal::I24>(device, config, shared, Format::I24, cpal::I24::new_unchecked),
    }
}

/// A stream of the device's integers (`render_ints()` in `format`, then `convert`ed
/// to cpal's sample type).
fn int_stream_of<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Shared>,
    format: Format,
    convert: fn(i32) -> T,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + Send + 'static,
{
    let channels = config.channels as usize;
    let mut st = RenderState::new(&shared, config.sample_rate);
    let mut tmp: Vec<i32> = vec![];
    let errs = shared.clone();
    device.build_output_stream::<T, _, _>(
        config.clone(),
        move |data: &mut [T], _| {
            tmp.resize(data.len(), 0);
            render_ints(&shared, &mut st, &mut tmp, channels, format);
            for (d, s) in data.iter_mut().zip(tmp.iter()) {
                *d = convert(*s);
            }
        },
        move |e| stream_error(&errs, &e),
        None,
    )
}

fn stream_of<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<Shared>,
    convert: fn(f32) -> T,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + Send + 'static,
{
    let channels = config.channels as usize;
    let mut st = RenderState::new(&shared, config.sample_rate);
    let mut tmp: Vec<f32> = vec![];
    let errs = shared.clone();
    device.build_output_stream::<T, _, _>(
        config.clone(),
        move |data: &mut [T], _| {
            tmp.resize(data.len(), 0.0);
            render(&shared, &mut st, &mut tmp, channels);
            for (d, s) in data.iter_mut().zip(tmp.iter()) {
                *d = convert(*s);
            }
        },
        move |e| stream_error(&errs, &e),
        None,
    )
}

/// APK 1.2: Debug mode records each output opened, as Playback info shows it.
fn debug_opened(info: &OutputInfo) {
    if realhires::applog::debug_on() {
        let from = info.resampled_from.map(|r| format!(", converted from {r} Hz")).unwrap_or_default();
        realhires::applog::debug(
            "playback",
            &format!("The output \"{}\" was opened: {} Hz, {} channels, {}{from}.", info.device, info.rate, info.channels, info.format),
        );
    }
}

/// 2.30 (issue #13 1bt): what an error the output reports while it plays does.  A buffer
/// underrun or overrun (macOS reports one each time its audio thread was late, and the stream
/// goes on; the other systems' streams recover from one by themselves), a device the system
/// rerouted the stream to, and a refused real-time priority leave the song playing: they are
/// logged (the first at once, then how many more at most once a minute), never shown as a
/// failure.  Any other error stops the playback with its sentence (cpal's ends with a full
/// stop, so it is not doubled).
pub(crate) fn stream_error(shared: &Shared, e: &cpal::Error) {
    use cpal::ErrorKind as K;
    let words = e.to_string();
    let words = words.trim().trim_end_matches('.');
    // (Debug mode: every one, at once; APK 1.2)
    realhires::applog::debug("playback", &format!("The output reported: {words}."));
    match e.kind() {
        K::Xrun | K::DeviceChanged | K::RealtimeDenied => {
            let mut g = shared.glitches.lock().unwrap();
            g.count += 1;
            g.unlogged += 1;
            let now = Instant::now();
            if g.logged.is_none_or(|t| now.duration_since(t) >= GLITCH_LOG_EVERY) {
                let text = match (e.kind(), g.unlogged) {
                    (K::Xrun, 1) => format!("The audio output reported a hiccup ({words}); the song played on."),
                    (K::Xrun, n) => format!("The audio output reported {n} hiccups since the last entry ({words}); the song played on."),
                    _ => format!("The audio output reported: {words}. The song played on."),
                };
                g.logged = Some(now);
                g.unlogged = 0;
                drop(g);
                realhires::applog::warning("playback", &text);
            }
            if e.kind() == K::DeviceChanged {
                // 2.50.2: `Engine::follow_default()` opens the song again on the new device
                *shared.moved.lock().unwrap() = Some(Instant::now());
                wake_after(shared, MOVED_AFTER);
            }
        }
        K::DeviceNotAvailable if shared.reroute.load(Ordering::Relaxed) => {
            // Android: `Engine::reroute()` opens the output again on the device music plays on now
            let mut lost = shared.lost.lock().unwrap();
            if lost.is_none() {
                *lost = Some(Instant::now());
            }
            drop(lost);
            wake_after(shared, REROUTE_AFTER);
        }
        _ => shared.output_failed(words),
    }
}

/// Wakes the window, which may sleep meanwhile (paused), when `wait` is over, so that it calls
/// `Engine::poll()`.
fn wake_after(shared: &Shared, wait: Duration) {
    if let Some(wake) = shared.waker.lock().unwrap().clone() {
        let _ = std::thread::Builder::new().name("reroute".into()).spawn(move || {
            std::thread::sleep(wait + Duration::from_millis(20));
            wake();
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The threads ffprobe read ReplayGain tags on, and the files (`Shared::tags`).
    pub(super) static TAG_READS: Mutex<Vec<(std::thread::ThreadId, String)>> = Mutex::new(Vec::new());

    fn tags_read_here(path: &str) -> bool {
        let me = std::thread::current().id();
        TAG_READS.lock().unwrap().iter().any(|(t, p)| *t == me && p == path)
    }

    /// 2.6.1: a change of the default output is one only when there is a default.
    #[test]
    fn default_output_change() {
        assert!(!default_changed("{a}", Some("{a}")));
        assert!(default_changed("{a}", Some("{b}")));
        assert!(!default_changed("{a}", None));
    }

    /// 2.38: "ASIO: <driver>" in the list of output devices names that ASIO driver; every other
    /// name (a WASAPI device, "" for the default) names none.
    #[test]
    fn asio_driver_names() {
        assert_eq!(asio_driver("ASIO: FiiO ASIO Driver"), Some("FiiO ASIO Driver"));
        assert_eq!(asio_driver("ASIO: "), None);
        assert_eq!(asio_driver("Speakers (Realtek(R) Audio)"), None);
        assert_eq!(asio_driver(""), None);
        assert_eq!(realhires::bitperfect::Access::from_name("asio"), Some(realhires::bitperfect::Access::Asio));
    }

    /// 2.38: the Windows ASIO drivers installed are listed after the WASAPI devices, and a stream
    /// opens on the first one at a rate it takes.  Skipped without an ASIO driver (as on CI).
    #[cfg(windows)]
    #[test]
    fn asio_driver_opens() {
        let Some(driver) = crate::audio_asio::drivers().into_iter().next() else { return };
        let Some(device) = crate::audio_asio::device(&driver) else { return };
        assert!(output_devices().contains(&format!("{ASIO_PREFIX}{driver}")));
        assert_eq!(device_name(&device), Some(format!("{ASIO_PREFIX}{driver}")));
        let modes = supported_modes(&device).unwrap_or_default();
        assert!(modes.iter().all(|m| m.max_rate > 0), "{modes:?}");
    }

    /// 2.6.1, as the user's Windows hit it (cpal issue #1402): while the process has a
    /// multithreaded apartment, thread-pool threads that cpal made single-threaded ones (its
    /// device callbacks ask for the default device, which initialises COM so) make its own
    /// default device fail with RPC_E_CHANGED_MODE; the default output as its endpoint
    /// (`default_output()`) still gives its formats and opens.  Skipped without a sound device.
    #[cfg(windows)]
    #[test]
    fn default_output_opens_after_pool_threads_became_single_threaded() {
        use std::sync::atomic::AtomicUsize;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        use windows::Win32::System::Threading::{TrySubmitThreadpoolCallback, PTP_CALLBACK_INSTANCE};
        let host = cpal::default_host();
        if host.default_output_device().is_none() {
            eprintln!("no output device: skipped");
            return;
        }
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let mta = std::thread::spawn(move || {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            ready_tx.send(()).unwrap();
            let _ = stop_rx.recv();
            if hr.is_ok() {
                unsafe { CoUninitialize() };
            }
        });
        ready_rx.recv().unwrap();
        static LEFT: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn ask(_: PTP_CALLBACK_INSTANCE, _: *mut core::ffi::c_void) {
            let _ = cpal::default_host().default_output_device();
            LEFT.fetch_sub(1, Ordering::SeqCst);
        }
        LEFT.store(64, Ordering::SeqCst);
        for _ in 0..64 {
            unsafe { TrySubmitThreadpoolCallback(Some(ask), None, None) }.expect("thread-pool callback");
        }
        let end = Instant::now() + Duration::from_secs(30);
        while LEFT.load(Ordering::SeqCst) > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        let cpal_default = host.default_output_device().map(|d| d.default_output_config().map(|_| ()));
        eprintln!("cpal's own default device: {cpal_default:?}");
        let device = default_output(&host).expect("the default output");
        let config = device.default_output_config();
        assert!(config.is_ok(), "the default output gave no format: {:?}", config.err());
        let mut engine = Engine::new();
        let song = Song { rate: 44_100, channels: 2, bits: 16, is_float: false, is_lossy: false };
        let opened = engine.open_shared(&song, None);
        assert!(opened.is_ok(), "the default output did not open: {:?}", opened.err());
        assert!(engine.default_id.is_some(), "the stream does not follow the default device");
        engine.output = Output::None;
        stop_tx.send(()).unwrap();
        mta.join().unwrap();
    }

    fn tone(dir: &std::path::Path, name: &str, seconds: f64, rate: u32, extra: &[&str]) -> String {
        let p = dir.join(name);
        let st = command(tool("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("sine=frequency=440:sample_rate={rate}:duration={seconds}"))
            .args(extra)
            .arg(&p)
            .status()
            .unwrap();
        assert!(st.success());
        p.to_string_lossy().into_owned()
    }

    fn rate(r: u32) -> Song {
        Song { rate: r, channels: 1, bits: 16, ..Default::default() }
    }

    fn pull_until(e: &mut Engine, frames: usize, want: impl Fn(&[Event]) -> bool) -> (Vec<f32>, Vec<Event>) {
        let mut all = vec![];
        let mut events = vec![];
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(20) {
            while !e.ready(frames) && t0.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(2));
            }
            all.extend(e.pull(frames));
            events.extend(e.take_events());
            if want(&events) {
                break;
            }
        }
        (all, events)
    }

    #[test]
    fn plays_seeks_chains_gaplessly_and_reports_failures() {
        let dir = std::env::temp_dir().join(format!("rhr-audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = tone(&dir, "a.flac", 1.0, 44_100, &[]);
        let b = tone(&dir, "b.flac", 0.5, 44_100, &[]);
        let mut e = Engine::manual();
        let ta = e.play(&a, 0.0, rate(44_100));
        assert_eq!(e.info().unwrap().rate, 44_100);
        e.set_next(Some((&b, rate(44_100))));
        let (samples, events) = pull_until(&mut e, 1000, |ev| ev.iter().any(|x| matches!(x, Event::Ended { path, .. } if *path == b)));
        assert!(matches!(&events[0], Event::Started { token, path } if *token == ta && *path == a), "{events:?}");
        assert!(matches!(&events[1], Event::Ended { path, chained: true, .. } if *path == a), "{events:?}");
        assert!(matches!(&events[2], Event::Started { path, .. } if *path == b), "{events:?}");
        assert!(matches!(&events[3], Event::Ended { path, chained: false, .. } if *path == b), "{events:?}");
        // one continuous sine: 1.5 s of samples with no silent run between the songs
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        let first = left.iter().position(|x| x.abs() > 1e-4).unwrap();
        let last = left.iter().rposition(|x| x.abs() > 1e-4).unwrap();
        let run = left[first..=last].windows(8).filter(|w| w.iter().all(|x| x.abs() < 1e-6)).count();
        assert_eq!(run, 0, "silence between gapless songs");
        assert!(((last - first) as f64 / 44_100.0 - 1.5).abs() < 0.01, "{}", (last - first) as f64 / 44_100.0);

        // volume and EQ apply to what is pulled
        e.play(&a, 0.0, rate(44_100));
        let (loud, _) = pull_until(&mut e, 4096, |_| true);
        e.set_gain(0.25);
        let (quiet, _) = pull_until(&mut e, 4096, |_| true);
        let peak = |v: &[f32]| v.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((peak(&quiet) / peak(&loud) - 0.25).abs() < 0.02, "{} {}", peak(&quiet), peak(&loud));
        e.set_gain(1.0);
        let mut eq = EqState::default();
        eq.enabled = true;
        eq.prevent_clipping = false;
        eq.graphic_enabled = true;
        eq.gains = [-12.0; 10];
        e.set_eq(&eq);
        let _ = e.pull(8192);
        let (cut, _) = pull_until(&mut e, 4096, |_| true);
        assert!(peak(&cut) < 0.5 * peak(&loud), "{} {}", peak(&cut), peak(&loud));
        e.set_eq(&EqState::default());

        // seek: the position follows, no new Started event
        e.seek(0.5);
        let (_, ev) = pull_until(&mut e, 2205, |_| true);
        assert!(ev.iter().all(|x| !matches!(x, Event::Started { .. })), "{ev:?}");
        let pos = e.position().unwrap();
        assert!((0.5..0.6).contains(&pos), "{pos}");
        // pause: nothing is taken
        e.pause();
        let before = e.position().unwrap();
        let silent = e.pull(4410);
        assert!(silent.iter().all(|x| *x == 0.0));
        assert_eq!(e.position().unwrap(), before);
        e.resume();

        // a file FFmpeg cannot read
        let bad = dir.join("bad.flac");
        std::fs::write(&bad, b"not audio at all").unwrap();
        let tb = e.play(&bad.to_string_lossy(), 0.0, rate(44_100));
        let (_, ev) = pull_until(&mut e, 1000, |ev| ev.iter().any(|x| matches!(x, Event::Failed { .. })));
        assert!(
            ev.iter().any(|x| matches!(x, Event::Failed { token, message, .. }
                if *token == tb && message == realhires::playerror::sentence(realhires::playerror::DAMAGED))),
            "2.6 (1z): one sentence, not FFmpeg's last line: {ev:?}"
        );

        // a different rate is resampled for a fixed output (the null and test outputs follow the song)
        let args = decode_args(&a, 1.5, 96_000, 48_000, true, false);
        let joined = args.join(" ");
        assert!(joined.contains("-ss 1.500") && joined.contains("aresample=48000") && joined.contains("pan=stereo"), "{joined}");
        assert!(!decode_args(&a, 0.0, 48_000, 48_000, false, false).join(" ").contains("-af"));
        // bit-perfect: no -ar and no filters but the mono copy
        let native = decode_args(&a, 0.0, 96_000, 96_000, false, true).join(" ");
        assert!(!native.contains("-ar") && !native.contains("-af"), "{native}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A FLAC of noise at -6 dBFS with `bits` bits (16 or 24).
    fn noise(dir: &std::path::Path, name: &str, seconds: f64, rate: u32, bits: u32, channels: u32) -> String {
        let p = dir.join(name);
        let fmt: &[&str] = if bits == 16 { &["-sample_fmt", "s16"] } else { &["-sample_fmt", "s32", "-bits_per_raw_sample", "24"] };
        let st = command(tool("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("anoisesrc=r={rate}:a=0.5:d={seconds}:seed={}", bits + channels))
            .args(["-ac", &channels.to_string(), "-c:a", "flac"])
            .args(fmt)
            .arg(&p)
            .status()
            .unwrap();
        assert!(st.success());
        p.to_string_lossy().into_owned()
    }

    /// What FFmpeg decodes a file to as integers (s16le, or s32le with 24-bit files left-justified).
    fn ffmpeg_ints(path: &str, bits: u32) -> Vec<i32> {
        let fmt = if bits == 16 { "s16le" } else { "s32le" };
        let out = command(tool("ffmpeg")).args(["-v", "error", "-i", path, "-f", fmt, "-"]).output().unwrap();
        if bits == 16 {
            out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as i32).collect()
        } else {
            out.stdout.chunks_exact(4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
        }
    }

    fn pull_ints_until_end(e: &mut Engine, frames: usize) -> (Vec<i32>, Vec<Event>) {
        let mut all = vec![];
        let mut events = vec![];
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(30) {
            while !e.ready(frames) && t0.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(2));
            }
            all.extend(e.pull_ints(frames));
            events.extend(e.take_events());
            if events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. } | Event::Failed { .. })) {
                break;
            }
        }
        (all, events)
    }

    #[test]
    fn bit_perfect_flacs_reach_the_device_as_their_integers() {
        let dir = std::env::temp_dir().join(format!("rhr-bitperfect-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (bits, rate, channels, format) in
            [(16, 44_100, 2, Format::I16), (24, 96_000, 2, Format::I32), (16, 48_000, 1, Format::I16)]
        {
            let path = noise(&dir, &format!("n{bits}_{channels}.flac"), 0.5, rate, bits, channels);
            let mut e = Engine::manual();
            e.set_gain(0.25); // neither the volume (50 %) ...
            let mut eq = EqState::default();
            eq.enabled = false;
            eq.graphic_enabled = true;
            eq.apply_preset("Rock");
            e.set_eq(&eq); // ... nor the equalizer's settings while it is off may touch the samples
            e.set_bit_perfect(true);
            assert_eq!(e.gain(), 1.0);
            e.play(&path, 0.0, song_of_file(&path));
            let info = e.info().unwrap();
            assert_eq!((info.rate, info.sample_format), (rate, format), "{path}");
            let (got, events) = pull_ints_until_end(&mut e, 999);
            assert!(events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })), "{events:?}");
            let want = ffmpeg_ints(&path, bits);
            let frames = want.len() / channels as usize;
            if channels == 1 {
                let left: Vec<i32> = got.iter().step_by(2).copied().take(frames).collect();
                let right: Vec<i32> = got.iter().skip(1).step_by(2).copied().take(frames).collect();
                assert_eq!(left, want, "mono left");
                assert_eq!(right, want, "mono right");
            } else {
                assert_eq!(&got[..want.len()], &want[..], "{path}: the samples were changed on the way");
            }
            e.play(&path, 0.0, song_of_file(&path));
            let _ = e.pull(500);
            let khz = if rate == 44_100 { "44.1" } else if rate == 48_000 { "48" } else { "96" };
            assert_eq!(e.info().unwrap().bit_perfect, format!("Yes: {bits}-bit, {khz} kHz, Test output"));
            assert_eq!(
                e.info().unwrap().format,
                if bits == 16 { "16-bit integer" } else { "24-bit integer in 32-bit" }
            );
            e.set_bit_perfect(false);
            assert_eq!(e.gain(), 0.25);
            assert_eq!(e.info().unwrap().bit_perfect, "Off");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.34.1 (the user's FiiO BTR7, whose driver takes only 32-bit words): a 16-bit song on a
    /// device without a 16-bit format reaches it as its own integers in the top 16 bits of
    /// 32-bit words, the rest zero, and Playback info says so (the device's display shows 32-bit).
    #[test]
    fn a_16_bit_song_on_a_32_bit_device_is_padded_with_zeros() {
        let dir = std::env::temp_dir().join(format!("rhr-padded-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = noise(&dir, "n16.flac", 0.5, 44_100, 16, 2);
        let mut e = Engine::manual_device(TestDevice { formats: vec![Format::I32, Format::F32], ..Default::default() });
        e.set_bit_perfect(true);
        e.play(&path, 0.0, song_of_file(&path));
        let info = e.info().unwrap();
        assert_eq!((info.rate, info.sample_format, info.song_bits), (44_100, Format::I32, 16));
        assert_eq!(info.format, "16-bit integer in 32-bit");
        let (got, _) = pull_ints_until_end(&mut e, 999);
        let want: Vec<i32> = ffmpeg_ints(&path, 16).into_iter().map(|x| x << 16).collect();
        assert_eq!(&got[..want.len()], &want[..], "the 16-bit samples, padded with zeros");
        e.play(&path, 0.0, song_of_file(&path));
        let _ = e.pull(500);
        let info = e.info().unwrap();
        assert_eq!(info.bit_perfect, "Yes: 16-bit, 44.1 kHz, Test output");
        realhires::i18n::set_thread_language("English");
        let note = crate::audioinfo::padded_note(&info).expect("the note on the Output row");
        assert!(note.contains("16-bit samples only in 32-bit words"), "{note}");
        // a device with 16-bit: no padding, no note
        let mut e = Engine::manual_device(TestDevice { formats: vec![Format::I16, Format::I32], ..Default::default() });
        e.set_bit_perfect(true);
        e.play(&path, 0.0, song_of_file(&path));
        let _ = e.pull(500);
        let info = e.info().unwrap();
        assert_eq!((info.sample_format, info.song_bits), (Format::I16, 16));
        assert_eq!(crate::audioinfo::padded_note(&info), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What FFmpeg decodes a file to as floats (what the engine's decoder gets).
    fn ffmpeg_floats(path: &str) -> Vec<f32> {
        let out = command(tool("ffmpeg")).args(["-v", "error", "-i", path, "-f", "f32le", "-ac", "2", "-"]).output().unwrap();
        out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }

    /// 2.5: FFmpeg's decode of `path` through `af` (32-bit float stereo), the reference the
    /// engine's samples must equal.
    fn ffmpeg_floats_through(path: &str, af: &str) -> Vec<f32> {
        let out = command(tool("ffmpeg")).args(["-v", "error", "-i", path, "-af", af, "-f", "f32le", "-ac", "2", "-"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }

    fn chain_of(entries: &[(&str, &[(&str, f64)])]) -> Option<Active> {
        let chain = entries
            .iter()
            .map(|(id, params)| dspchain::Entry {
                id: format!("builtin.{id}"),
                on: true,
                params: params.iter().map(|(k, v)| (k.to_string(), dspchain::Val::Num(*v))).collect(),
            })
            .collect();
        dspchain::active(&dspchain::DspState { on: true, chain, ..Default::default() }, dspchain::builtin(), None)
    }

    #[test]
    fn the_dsp_chain_runs_after_the_equalizer_in_ffmpeg_and_order_matters() {
        let dir = std::env::temp_dir().join(format!("rhr-dsp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = noise(&dir, "a.flac", 0.8, 44_100, 16, 2);
        let b = noise(&dir, "b.flac", 0.4, 44_100, 24, 2);
        let plain = ffmpeg_floats(&a);
        let mut e = Engine::manual();
        e.set_gain(1.0);
        // off or empty: the file's own samples, and no chain in the filters
        for chain in [None, dspchain::active(&dspchain::DspState { on: true, ..Default::default() }, dspchain::builtin(), None)] {
            e.set_dsp(chain);
            e.play(&a, 0.0, song_of_file(&a));
            let (got, events) = pull_floats_until_end(&mut e, 777);
            assert!(events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })), "{events:?}");
            assert_eq!(&got[..plain.len()], &plain[..]);
        }
        // on, with the equalizer: FFmpeg runs the equalizer and then the chain, the callback no equalizer
        let mut eq = EqState::default();
        eq.enabled = true;
        eq.graphic_enabled = true;
        eq.apply_preset("Rock");
        e.set_eq(&eq);
        let mono_then_balance = chain_of(&[("mono", &[]), ("balance", &[("balance", -0.8)])]).unwrap();
        e.set_dsp(Some(mono_then_balance.clone()));
        e.play(&a, 0.0, song_of_file(&a));
        let (got, events) = pull_floats_until_end(&mut e, 777);
        assert!(events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })), "{events:?}");
        let af = format!("aformat=sample_fmts=dbl,{},{}", dspchain::eq_filter(&eq, 44_100.0).unwrap(), mono_then_balance.filter(44_100.0).unwrap());
        let want = ffmpeg_floats_through(&a, &af);
        assert_eq!(want.len(), plain.len(), "the chain changed the song's length");
        assert_eq!(&got[..want.len()], &want[..], "not FFmpeg's equalizer and chain, or the equalizer ran twice");
        assert!(got[want.len()..].iter().all(|x| *x == 0.0));
        // the other order gives other samples: balance, then mono makes both sides alike
        let balance_then_mono = chain_of(&[("balance", &[("balance", -0.8)]), ("mono", &[])]).unwrap();
        e.set_eq(&EqState::default());
        e.set_dsp(Some(balance_then_mono.clone()));
        e.play(&a, 0.0, song_of_file(&a));
        let (other, _) = pull_floats_until_end(&mut e, 777);
        let frames = plain.len() / 2;
        let same_sides = (0..frames).all(|f| other[2 * f] == other[2 * f + 1]);
        let first_sides = (0..frames).all(|f| got[2 * f] == got[2 * f + 1]);
        assert!(same_sides && !first_sides, "the order of the chain did not matter");
        // a change of the chain while playing is heard at once, at the position
        let gain = chain_of(&[("gain", &[("gain", -6.0)])]).unwrap();
        e.set_dsp(None);
        e.play(&a, 0.0, song_of_file(&a));
        let _ = pull_until(&mut e, 4410, |_| true);
        e.set_dsp(Some(gain.clone()));
        assert!(e.restart_pending());
        std::thread::sleep(RESTART_DELAY + Duration::from_millis(20));
        e.poll();
        assert!(!e.restart_pending());
        let pos = e.position().unwrap();
        assert!((pos - 0.1).abs() < 0.01, "{pos}");
        let (after, _) = pull_until(&mut e, 2000, |_| true);
        let quiet = ffmpeg_floats_through(&a, &gain.filter(44_100.0).unwrap());
        let at = (pos * 44_100.0).round() as usize * 2;
        assert_eq!(&after[..4000], &quiet[at..at + 4000]);
        // the same chain again restarts nothing; the equalizer while the chain is on does
        e.set_dsp(chain_of(&[("gain", &[("gain", -6.0)])]));
        assert!(!e.restart_pending());
        e.set_eq(&eq);
        assert!(e.restart_pending());
        // two songs with the chain on follow each other gaplessly: not a sample more or less (the
        // first one longer than the buffer, so its decoder is still at work when the next is set)
        let long = noise(&dir, "long.flac", 2.5, 44_100, 16, 2);
        e.set_eq(&EqState::default());
        assert!(e.restart_pending());
        e.play(&long, 0.0, song_of_file(&long));
        assert!(!e.restart_pending(), "a new song drops a restart still waiting (it would replay a moment)");
        e.set_next(Some((&b, song_of_file(&b))));
        let (both, events) = pull_until(&mut e, 999, |ev| ev.iter().any(|x| matches!(x, Event::Ended { path, .. } if *path == b)));
        assert!(events.iter().any(|x| matches!(x, Event::Ended { path, chained: true, .. } if *path == long)), "{events:?}");
        let mut want = ffmpeg_floats_through(&long, &gain.filter(44_100.0).unwrap());
        want.extend(ffmpeg_floats_through(&b, &gain.filter(44_100.0).unwrap()));
        assert_eq!(&both[..want.len()], &want[..]);
        assert!(both[want.len()..].iter().all(|x| *x == 0.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_chain_ffmpeg_refuses_plays_the_song_without_it_and_bit_perfect_names_the_chain() {
        let dir = std::env::temp_dir().join(format!("rhr-dsp-refused-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = noise(&dir, "a.flac", 0.5, 44_100, 16, 2);
        // a component the checks would never let through (an FFmpeg older than an option a
        // component uses does the same): "volume=volume=nosuchword"
        let mut bad = dspchain::builtin().iter().find(|c| c.id == "builtin.gain").unwrap().clone();
        bad.params.clear();
        bad.plan = vec![dspchain::Filter::Plain { name: "volume".into(), options: vec![("volume".into(), dspchain::TVal::Word("nosuchword".into()))] }];
        let mut e = Engine::manual();
        e.set_gain(1.0);
        e.set_dsp(Some(Active { entries: vec![(bad, vec![])] }));
        e.play(&a, 0.0, song_of_file(&a));
        let (got, events) = pull_floats_until_end(&mut e, 777);
        assert!(events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })), "{events:?}");
        let plain = ffmpeg_floats(&a);
        assert_eq!(&got[..plain.len()], &plain[..], "the song did not play without the chain");
        assert!(!e.dsp_error().is_empty() && e.info().unwrap().dsp_error == e.dsp_error());
        // another chain is tried again, and works
        e.set_dsp(chain_of(&[("gain", &[("gain", -6.0)])]));
        assert_eq!(e.dsp_error(), "");
        // bit-perfect playback: the chain is applied, dithered, and the line says so
        let mut e = Engine::manual();
        e.set_bit_perfect(true);
        e.set_dsp(chain_of(&[("gain", &[("gain", -6.0)])]));
        e.play(&a, 0.0, song_of_file(&a));
        let (ints, _) = pull_ints_until_end(&mut e, 999);
        let own = ffmpeg_ints(&a, 16);
        assert_ne!(&ints[..own.len()], &own[..]);
        e.play(&a, 0.0, song_of_file(&a));
        let t0 = Instant::now();
        while !e.ready(2500) && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = e.pull_ints(500);
        assert_eq!(e.info().unwrap().bit_perfect, "No: The DSP chain is on, so the samples are changed. The device still runs at 44.1 kHz.");
        e.set_dsp(None);
        std::thread::sleep(RESTART_DELAY + Duration::from_millis(20));
        e.poll();
        let t0 = Instant::now();
        while !e.ready(2500) && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = e.pull_ints(500);
        assert!(e.info().unwrap().bit_perfect.starts_with("Yes: "), "{}", e.info().unwrap().bit_perfect);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.5 (11c): the test gain plugin as a rack (Gain at `value`), or None without a C compiler.
    fn gain_rack(dir: &std::path::Path, value: f64) -> Option<(Arc<Rack>, String)> {
        let plugins = vsthost::test_plugins::build(&dir.join("vst"))?;
        let path = plugins["gain"].clone();
        let info = vsthost::probe_here(&path).unwrap();
        let rack = Arc::new(Rack::new(Box::new(|_: &str| Err("not checked again in this test".into()))));
        rack.add(&path, &info).unwrap();
        rack.set_param(0, 0, value);
        Some((rack, path))
    }

    /// The factor of the test gain plugin for a Gain value (−24..+12 dB), as the plugin works it out.
    fn plugin_gain(value: f64) -> f32 {
        10f64.powf((-24.0 + 36.0 * (value as f32) as f64) / 20.0) as f32
    }

    #[test]
    fn vst_plugins_run_after_the_chain_stay_loaded_and_dither_with_bit_perfect() {
        let dir = std::env::temp_dir().join(format!("rhr-vst-engine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let Some((rack, _)) = gain_rack(&dir, 0.9) else { return };
        let a = noise(&dir, "a.flac", 0.8, 44_100, 16, 2);
        let b = noise(&dir, "b.flac", 0.4, 44_100, 24, 2);
        let mut e = Engine::manual();
        e.set_gain(1.0);
        // after the chain (a limiter, then +8.4 dB: the peaks pass the limit), sample for sample
        let limiter = chain_of(&[("limiter", &[("limit", -12.0)])]).unwrap();
        e.set_dsp(Some(limiter.clone()));
        e.set_vst(Some(rack.clone()));
        e.play(&a, 0.0, song_of_file(&a));
        let (got, events) = pull_floats_until_end(&mut e, 777);
        assert!(events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })), "{events:?}");
        let g = plugin_gain(0.9);
        let want: Vec<f32> = ffmpeg_floats_through(&a, &limiter.filter(44_100.0).unwrap()).iter().map(|x| x * g).collect();
        assert_eq!(&got[..want.len()], &want[..], "not the chain's samples through the plugin");
        assert!(got.iter().any(|x| x.abs() > 0.37), "the plugin ran before the limiter");
        // the same as Python's host gives: the plugin multiplies FFmpeg's floats (tests/test_vst_25.py)
        // without the chain, with the equalizer: the equalizer runs in FFmpeg, before the plugin
        e.set_dsp(None);
        let mut eq = EqState::default();
        eq.enabled = true;
        eq.graphic_enabled = true;
        eq.apply_preset("Rock");
        e.set_eq(&eq);
        e.play(&a, 0.0, song_of_file(&a));
        let (got, _) = pull_floats_until_end(&mut e, 777);
        let af = format!("aformat=sample_fmts=dbl,{}", dspchain::eq_filter(&eq, 44_100.0).unwrap());
        let want: Vec<f32> = ffmpeg_floats_through(&a, &af).iter().map(|x| x * g).collect();
        assert_eq!(&got[..want.len()], &want[..], "the equalizer did not run before the plugin");
        e.set_eq(&EqState::default());
        // two songs gaplessly, through the same plugin (never loaded again; the first one longer
        // than the buffer, so its decoder is still at work when the next is set); a change restarts at once
        let long = noise(&dir, "long.flac", 2.5, 44_100, 16, 2);
        e.play(&long, 0.0, song_of_file(&long));
        e.set_next(Some((&b, song_of_file(&b))));
        let (both, events) = pull_until(&mut e, 999, |ev| ev.iter().any(|x| matches!(x, Event::Ended { path, .. } if *path == b)));
        assert!(events.iter().any(|x| matches!(x, Event::Ended { path, chained: true, .. } if *path == long)), "{events:?}");
        let mut want: Vec<f32> = ffmpeg_floats(&long).iter().map(|x| x * g).collect();
        want.extend(ffmpeg_floats(&b).iter().map(|x| x * g));
        assert_eq!(&both[..want.len()], &want[..]);
        e.set_vst(Some(rack.clone()));
        assert!(!e.restart_pending(), "the same rack unchanged restarts nothing");
        e.play(&a, 0.0, song_of_file(&a));
        let _ = pull_until(&mut e, 4410, |_| true);
        rack.set_param(0, 0, 2.0 / 3.0);
        e.set_vst(Some(rack.clone()));
        assert!(e.restart_pending());
        std::thread::sleep(RESTART_DELAY + Duration::from_millis(20));
        e.poll();
        let pos = e.position().unwrap();
        let (after, _) = pull_until(&mut e, 2000, |_| true);
        let plain = ffmpeg_floats(&a);
        let at = (pos * 44_100.0).round() as usize * 2;
        assert!(after[..4000].iter().zip(&plain[at..at + 4000]).all(|(x, y)| (x - y).abs() < 1e-6), "the change was not heard at once");
        // a song at 48 kHz: the plugin is told the rate (suspended, resumed), not loaded again
        let c = noise(&dir, "c.flac", 0.3, 48_000, 16, 2);
        e.play(&c, 0.0, song_of_file(&c));
        let _ = pull_floats_until_end(&mut e, 777);
        let told = vsthost::with_plugin(&rack, 0, vsthost::program_name).unwrap();
        assert!(told.contains("set_rate=48000") && told.contains("mains=1"), "{told}");
        // bit-perfect: applied, with dither for the integer device, and the Bit-perfect line names it
        let path = noise(&dir, "d16.flac", 0.6, 44_100, 16, 2);
        rack.set_param(0, 0, 0.5);
        e.set_vst(Some(rack.clone()));
        e.set_bit_perfect(true);
        e.play(&path, 0.0, song_of_file(&path));
        let (ints, _) = pull_ints_until_end(&mut e, 999);
        let g = plugin_gain(0.5);
        let reference: Vec<f64> = ffmpeg_floats(&path).iter().map(|x| (x * g) as f64 * 32768.0).collect();
        assert_eq!(e.info().unwrap().sample_format, Format::I16);
        let worst = ints.iter().zip(&reference).map(|(i, r)| (*i as f64 - r).abs()).fold(0.0, f64::max);
        assert!(worst < 1.5, "more than the dither: {worst}");
        let moved = ints.iter().zip(&reference).filter(|(i, r)| **i as f64 != r.round_ties_even()).count();
        let share = moved as f64 / reference.len() as f64;
        assert!((0.2..0.7).contains(&share), "the changed samples were not dithered: {share}");
        e.play(&path, 0.0, song_of_file(&path));
        wait_ready(&e, 2500);
        let _ = e.pull_ints(500);
        assert_eq!(e.info().unwrap().bit_perfect, "No: VST plugins are on (Test Gain), so the samples are changed. The device still runs at 44.1 kHz.");
        // switched off: the file's own integers again
        rack.set_on(0, false);
        e.set_vst(None);
        e.play(&path, 0.0, song_of_file(&path));
        let (ints, _) = pull_ints_until_end(&mut e, 999);
        let want = ffmpeg_ints(&path, 16);
        assert_eq!(&ints[..want.len()], &want[..]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.7 (item 6, second batch): an add-on that processes the sound (the test add-on Test
    /// Gain, level 0.5) changes the decoded samples after the VST plugins, a new chain (a
    /// setting changed, the add-on switched off) restarts the song, the Bit-perfect line names
    /// it, and without it the file's own integers come back.
    #[test]
    fn add_ons_process_the_sound_after_the_vst_plugins() {
        use realhires::addons as a;
        let dir = std::env::temp_dir().join(format!("rhr-addon-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let Some(built) = a::test_addons::build(&dir.join("built")) else { return };
        let mut addons = a::Addons::open(&dir.join("addons"));
        let m = a::probe_here(&built["gain"]).unwrap();
        addons.install(&built["gain"], m).unwrap();
        let t0 = Instant::now();
        while addons.status("test.gain") != a::Status::Running {
            assert!(t0.elapsed() < Duration::from_secs(30), "the add-on never started");
            let _ = addons.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        let chain = addons.audio().expect("the gain add-on processes the sound");
        let x = noise(&dir, "a.flac", 0.6, 44_100, 16, 2);
        let mut e = Engine::manual();
        e.set_gain(1.0);
        e.set_addon_audio(Some(chain.clone()));
        e.play(&x, 0.0, song_of_file(&x));
        let (got, _) = pull_floats_until_end(&mut e, 777);
        let want: Vec<f32> = ffmpeg_floats(&x).iter().map(|v| v * 0.5).collect();
        assert_eq!(&got[..want.len()], &want[..], "not the add-on's level on FFmpeg's samples");
        // with a VST plugin: both change the samples (the plugin first)
        if let Some((rack, _)) = gain_rack(&dir, 0.9) {
            e.set_vst(Some(rack));
            e.play(&x, 0.0, song_of_file(&x));
            let (got, _) = pull_floats_until_end(&mut e, 777);
            let g = plugin_gain(0.9);
            let want: Vec<f32> = ffmpeg_floats(&x).iter().map(|v| v * g * 0.5).collect();
            assert_eq!(&got[..want.len()], &want[..], "not the plugin, then the add-on");
            e.set_vst(None);
        }
        // the same chain restarts nothing; a setting of the add-on makes a new chain, which restarts
        e.play(&x, 0.0, song_of_file(&x));
        let _ = pull_until(&mut e, 2000, |_| true);
        std::thread::sleep(RESTART_DELAY + Duration::from_millis(20));
        e.poll();
        e.set_addon_audio(addons.audio());
        assert!(!e.restart_pending(), "the same chain unchanged restarts nothing");
        addons.set_setting("test.gain", "level", realhires::json::Value::Float(0.25));
        e.set_addon_audio(addons.audio());
        assert!(e.restart_pending(), "a new setting is heard at once");
        // bit-perfect: the line names the add-on
        let path = noise(&dir, "d16.flac", 0.6, 44_100, 16, 2);
        e.set_bit_perfect(true);
        e.play(&path, 0.0, song_of_file(&path));
        wait_ready(&e, 2500);
        let _ = e.pull_ints(500);
        assert_eq!(
            e.info().unwrap().bit_perfect,
            "No: Add-ons process the sound (Test Gain), so the samples are changed. The device still runs at 44.1 kHz."
        );
        // switched off: no chain (a restart), and the file's own integers again
        addons.set_on("test.gain", false);
        e.set_addon_audio(addons.audio());
        assert!(e.restart_pending());
        e.play(&path, 0.0, song_of_file(&path));
        let (ints, _) = pull_ints_until_end(&mut e, 999);
        let want = ffmpeg_ints(&path, 16);
        assert_eq!(&ints[..want.len()], &want[..]);
        addons.shutdown(Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bit_perfect_with_the_equalizer_on_applies_it_with_dither() {
        // 2.3: the equalizer is no longer bypassed: the device keeps the song's rate and its
        // integer format, the gain stays 1, and the changed samples get TPDF dither of ±1 LSB
        let dir = std::env::temp_dir().join(format!("rhr-bitperfect-eq-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (bits, rate, format) in [(16, 44_100, Format::I16), (24, 96_000, Format::I32)] {
            let path = noise(&dir, &format!("e{bits}.flac"), 0.6, rate, bits, 2);
            let mut e = Engine::manual();
            e.set_gain(0.25);
            let mut eq = EqState::default();
            eq.enabled = true;
            eq.graphic_enabled = true;
            eq.apply_preset("Rock");
            e.set_eq(&eq);
            e.set_bit_perfect(true);
            assert_eq!(e.gain(), 1.0);
            e.play(&path, 0.0, song_of_file(&path));
            let info = e.info().unwrap();
            assert_eq!((info.rate, info.sample_format), (rate, format), "{path}");
            let (got, events) = pull_ints_until_end(&mut e, 999);
            assert!(events.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })), "{events:?}");
            let want = ffmpeg_ints(&path, bits);
            assert!(got.len() >= want.len());
            let got = &got[..want.len()];
            assert_ne!(got, &want[..], "the equalizer did nothing");
            // the reference: the equalizer in 64-bit float on the decoded floats
            let mut wide: Vec<f64> = ffmpeg_floats(&path).into_iter().map(|x| x as f64).collect();
            assert_eq!(wide.len(), want.len());
            EqProcessor::new(&eq, rate as f64, CHANNELS).process_f64(&mut wide);
            let top = (1i64 << (format.container_bits() - 1)) as f64;
            let (mut n, mut worst, mut sum, mut moved) = (0usize, 0f64, 0f64, 0usize);
            for (g, r) in got.iter().zip(&wide) {
                let r = r * top;
                if r.abs() >= top - 2.0 {
                    continue; // clamped
                }
                let d = *g as f64 - r;
                worst = worst.max(d.abs());
                sum += d;
                n += 1;
                if *g as f64 != r.round_ties_even() {
                    moved += 1;
                }
            }
            assert!(n as f64 > 0.99 * got.len() as f64);
            assert!(worst < 1.5, "{path}: more than the dither and rounding: {worst}");
            if format == Format::I16 {
                let share = moved as f64 / n as f64;
                assert!((0.2..0.7).contains(&share), "TPDF moves about half the samples: {share}");
                assert!((sum / n as f64).abs() < 0.05, "the dither is not centred");
            }
            // the Playback info says why, and what still holds
            e.play(&path, 0.0, song_of_file(&path));
            let t0 = Instant::now();
            while !e.ready(2500) && t0.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = e.pull_ints(500);
            let khz = if rate == 44_100 { "44.1" } else { "96" };
            assert_eq!(
                e.info().unwrap().bit_perfect,
                format!("No: The equalizer is on, so the samples are changed. The device still runs at {khz} kHz.")
            );
            // the equalizer off while playing: the samples are exact again
            e.set_eq(&EqState::default());
            let more = e.pull_ints(2000);
            assert_eq!(&more[..], &want[1000..5000], "not bit-exact with the equalizer off");
            assert!(e.info().unwrap().bit_perfect.starts_with("Yes: "));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bit_perfect_resamples_reports_busy_devices_and_chains_only_alike_songs() {
        let dir = std::env::temp_dir().join(format!("rhr-bitperfect2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // a rate the device does not have: resampled, and the Playback info says so
        let hi = noise(&dir, "hi.flac", 0.4, 96_000, 24, 2);
        let mut e = Engine::manual_device(TestDevice { rates: vec![44_100, 48_000], ..Default::default() });
        e.set_bit_perfect(true);
        e.play(&hi, 0.0, song_of_file(&hi));
        let _ = e.pull(500);
        let info = e.info().unwrap();
        assert_eq!(info.rate, 48_000);
        assert_eq!(info.bit_perfect, "No: The device cannot play 96 kHz, so the song is resampled to 48 kHz.");
        let args = decode_args(&hi, 0.0, 96_000, 48_000, false, false).join(" ");
        assert!(args.contains("aresample=48000"), "{args}");

        // a busy device: the normal path, gain 1 and no EQ even so
        let cd = noise(&dir, "cd.flac", 0.3, 44_100, 16, 2);
        let mut e = Engine::manual_device(TestDevice { busy: true, ..Default::default() });
        e.set_gain(0.25);
        e.set_bit_perfect(true);
        e.play(&cd, 0.0, song_of_file(&cd));
        let (got, _) = pull_until(&mut e, 1000, |_| true);
        let info = e.info().unwrap();
        assert_eq!(info.sample_format, Format::F32);
        assert_eq!(info.bit_perfect, format!("No: {}", bitperfect::BUSY));
        let want = ffmpeg_ints(&cd, 16);
        let back: Vec<i32> = got.iter().take(2000).map(|x| bitperfect::int_sample_f32(*x, Format::I16)).collect();
        assert_eq!(back, want[..2000].to_vec(), "gain 1 on the normal path too");

        // gapless only between songs of the same rate and format
        let a = noise(&dir, "a.flac", 0.3, 44_100, 16, 2);
        let b = noise(&dir, "b.flac", 0.2, 44_100, 16, 1);
        let c = noise(&dir, "c.flac", 0.2, 44_100, 24, 2);
        // probed first: probing b between play() and set_next() took longer on a busy CI runner
        // than decoding all 0.3 s of a, which then ended before it had a next song to join
        let (sa, sb, sc) = (song_of_file(&a), song_of_file(&b), song_of_file(&c));
        let mut e = Engine::manual();
        e.set_bit_perfect(true);
        e.play(&a, 0.0, sa);
        e.set_next(Some((&b, sb)));
        let (_, ev) = pull_until(&mut e, 700, |ev| ev.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })));
        let chained: Vec<bool> = ev.iter().filter_map(|x| if let Event::Ended { chained, .. } = x { Some(*chained) } else { None }).collect();
        assert_eq!(chained, vec![true, false], "a and b (16-bit, 44.1 kHz) join: {ev:?}");
        e.play(&a, 0.0, sa);
        e.set_next(Some((&c, sc)));
        let (_, ev) = pull_until(&mut e, 700, |ev| ev.iter().any(|x| matches!(x, Event::Ended { .. })));
        assert!(
            ev.iter().any(|x| matches!(x, Event::Ended { path, chained: false, .. } if *path == a)),
            "c needs a 32-bit format, so a ends on its own: {ev:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------------ 2.5 ---

    /// A copy of a song with these tags (the audio is not touched).
    fn tagged(src: &str, dir: &std::path::Path, name: &str, tags: &[&str]) -> String {
        let p = dir.join(name);
        let mut cmd = command(tool("ffmpeg"));
        cmd.args(["-v", "error", "-y", "-i", src, "-c", "copy"]);
        for t in tags {
            cmd.args(["-metadata", t]);
        }
        assert!(cmd.arg(&p).status().unwrap().success());
        p.to_string_lossy().into_owned()
    }

    /// What FFmpeg decodes with the gain the engine applies (its own filter, so exactly).
    fn gained(path: &str, db: f64) -> Vec<f32> {
        let af = format!("volume={db:.2}dB:precision=double");
        let out = command(tool("ffmpeg")).args(["-v", "error", "-i", path, "-af", &af, "-f", "f32le", "-ac", "2", "-"]).output().unwrap();
        out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }

    fn pull_floats_until_end(e: &mut Engine, frames: usize) -> (Vec<f32>, Vec<Event>) {
        pull_until(e, frames, |ev| ev.iter().any(|x| matches!(x, Event::Ended { chained: false, .. } | Event::Failed { .. })))
    }

    fn rms(v: &[f32]) -> f64 {
        (v.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / v.len().max(1) as f64).sqrt()
    }

    fn wait_ready(e: &Engine, frames: usize) {
        let t0 = Instant::now();
        while !e.ready(frames) && t0.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// After a ReplayGain change while a song plays: run `poll()` (as the player does every
    /// frame) until the song has the new gain (its tags are read in a thread).
    fn settle_replaygain(e: &mut Engine) {
        let t0 = Instant::now();
        e.poll();
        while e.regain_pending() {
            assert!(t0.elapsed() < Duration::from_secs(30), "the ReplayGain change was never applied");
            std::thread::sleep(Duration::from_millis(2));
            e.poll();
        }
    }

    #[test]
    fn replaygain_comes_from_tags_or_measurements_and_albums_stay_gapless() {
        let dir = std::env::temp_dir().join(format!("rhr-replaygain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = noise(&dir, "plain.flac", 0.5, 44_100, 16, 2);
        let a = tagged(
            &plain,
            &dir,
            "a.flac",
            &["REPLAYGAIN_TRACK_GAIN=-6.48 dB", "REPLAYGAIN_TRACK_PEAK=0.5", "REPLAYGAIN_ALBUM_GAIN=-3.00 dB", "REPLAYGAIN_ALBUM_PEAK=0.5"],
        );
        let song = song_of_file(&a);
        // off (the default): exactly the decoded samples
        let mut e = Engine::manual();
        e.play(&a, 0.0, song);
        let (got, _) = pull_floats_until_end(&mut e, 999);
        let want = ffmpeg_floats(&a);
        assert_eq!(&got[..want.len()], &want[..]);
        e.play(&a, 0.0, song);
        wait_ready(&e, 500);
        let _ = e.pull(500);
        assert_eq!(e.info().unwrap().replaygain, "Off");
        // Track: the tags' gain, as the song's first filter
        e.set_replaygain("Track", 0.0, true);
        e.play(&a, 0.0, song);
        let (got, _) = pull_floats_until_end(&mut e, 999);
        let want = gained(&a, -6.48);
        assert_eq!(&got[..want.len()], &want[..], "the level FFmpeg's volume filter gives");
        assert!((20.0 * (rms(&want) / rms(&ffmpeg_floats(&a))).log10() + 6.48).abs() < 0.01);
        e.play(&a, 0.0, song);
        wait_ready(&e, 500);
        let _ = e.pull(500);
        let info = e.info().unwrap();
        assert_eq!(info.replaygain, "Track gain −6.48 dB (from the song's tags)");
        assert_eq!(info.replaygain_db, Some(-6.48));
        // changed while playing: heard at once (the song goes on where it is), and said
        e.set_replaygain("Album", 0.0, true);
        settle_replaygain(&mut e);
        wait_ready(&e, 2000);
        let quiet = e.pull(2000);
        assert_eq!(e.info().unwrap().replaygain, "Album gain −3.00 dB (from the song's tags)");
        e.set_replaygain("Album", 12.0, true); // −3 + 12 = +9, but the album's peak is 0.5: +6.02 at most
        settle_replaygain(&mut e);
        wait_ready(&e, 2000);
        let loud = e.pull(2000);
        assert!((20.0 * (rms(&loud) / rms(&quiet)).log10() - 9.02).abs() < 0.3, "{} {}", rms(&loud), rms(&quiet));
        assert_eq!(
            e.info().unwrap().replaygain,
            "Album gain +6.02 dB (from the song's tags). The pre-amp of +12.00 dB is included. Lowered from +9.00 dB to prevent clipping."
        );
        assert_eq!(e.gain_for(&a).unwrap().gain_db, 6.02);
        // a song with no gain plays unchanged, and the row says so
        e.set_replaygain("Track", 0.0, true);
        e.play(&plain, 0.0, song);
        let (got, _) = pull_floats_until_end(&mut e, 999);
        let want = ffmpeg_floats(&plain);
        assert_eq!(&got[..want.len()], &want[..]);
        e.play(&plain, 0.0, song);
        wait_ready(&e, 500);
        let _ = e.pull(500);
        assert_eq!(e.info().unwrap().replaygain, "No gain known for this song yet");

        // measured loudness for songs without tags; Album gives both songs the album's gain,
        // so they still play into each other without a gap
        let b = noise(&dir, "b.flac", 0.4, 44_100, 16, 2);
        let album = replaygain::album_measured(&[
            Measured { lufs: -12.0, peak_db: Some(-12.1), duration: 0.5 },
            Measured { lufs: -20.0, peak_db: Some(-12.1), duration: 0.4 },
        ]);
        let (pa, pb) = (plain.clone(), b.clone());
        e.set_loudness_source(Some(Arc::new(move |path: &str| {
            let song = if path == pa {
                Some(Measured { lufs: -12.0, peak_db: Some(-12.1), duration: 0.5 })
            } else if path == pb {
                Some(Measured { lufs: -20.0, peak_db: Some(-12.1), duration: 0.4 })
            } else {
                None
            };
            (song, album)
        })));
        e.set_replaygain("Track", 0.0, false);
        e.play(&plain, 0.0, song);
        let (got, _) = pull_floats_until_end(&mut e, 999);
        let want = gained(&plain, -6.0);
        assert_eq!(&got[..want.len()], &want[..]);
        e.play(&plain, 0.0, song);
        wait_ready(&e, 500);
        let _ = e.pull(500);
        assert_eq!(e.info().unwrap().replaygain, "Track gain −6.00 dB (measured by the player)");
        let gain = replaygain::gain_from_loudness(album.unwrap().lufs).unwrap();
        e.set_replaygain("Album", 0.0, false);
        e.play(&plain, 0.0, song);
        e.set_next(Some((&b, song)));
        let (got, events) = pull_floats_until_end(&mut e, 777);
        let chained: Vec<bool> = events.iter().filter_map(|x| if let Event::Ended { chained, .. } = x { Some(*chained) } else { None }).collect();
        assert_eq!(chained, vec![true, false], "{events:?}");
        let want: Vec<f32> = gained(&plain, gain).into_iter().chain(gained(&b, gain)).collect();
        assert_eq!(&got[..want.len()], &want[..], "the album's level on both sides of the join");

        // the chain: ReplayGain first, then the copy of a mono song and the resampler
        let st = Stages { mono: true, song_rate: 44_100, out_rate: 48_000, native: false, gain: e.gain_for(&plain), quality: "Very high".into(), eq: None, dsp: None, vst: false };
        let chain = filter_chain(&st);
        assert_eq!(chain[0], format!("volume={gain:.2}dB:precision=double"));
        assert_eq!(chain[1], "pan=stereo|c0=c0|c1=c0");
        assert!(chain[2].starts_with("aresample=48000") && chain.len() == 3, "{chain:?}");
        assert!(st.changes() && !Stages::plain(44_100, 44_100, true, false).changes() && Stages::plain(44_100, 48_000, false, false).changes());
        let args = decode_args_for(&plain, 0.0, &st).join(" ");
        assert!(args.contains(&format!("-af volume={gain:.2}dB:precision=double,pan=stereo|c0=c0|c1=c0,aresample=48000")), "{args}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resampling_quality_and_a_fixed_rate() {
        let dir = std::env::temp_dir().join(format!("rhr-resampling-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = noise(&dir, "a.flac", 0.5, 44_100, 16, 2);
        let song = song_of_file(&a);
        let filter = |quality: &str| filter_chain(&Stages { quality: quality.into(), ..Stages::plain(44_100, 48_000, false, false) }).join(",");
        if has_soxr() {
            assert_eq!(filter("High"), "aresample=48000:resampler=soxr:precision=28", "as before");
            assert_eq!(filter("Standard"), "aresample=48000:resampler=soxr:precision=20");
            assert_eq!(filter("Very high"), "aresample=48000:resampler=soxr:precision=33");
        } else {
            assert_eq!(filter("High"), "aresample=48000:filter_size=64");
        }
        let name = if has_soxr() { "soxr" } else { "FFmpeg's resampler" };
        // a fixed rate: every song is converted when the device takes it
        let mut e = Engine::manual();
        e.set_resampling("High", "96 kHz");
        e.play(&a, 0.0, song);
        let (got, _) = pull_floats_until_end(&mut e, 999);
        let info = e.info().unwrap();
        assert_eq!(info.rate, 96_000);
        let heard = got.iter().rposition(|x| x.abs() > 1e-6).unwrap() / 2;
        assert!((heard as f64 - 48_000.0).abs() < 300.0, "{heard}");
        e.play(&a, 0.0, song);
        wait_ready(&e, 500);
        let _ = e.pull(500);
        assert_eq!(e.info().unwrap().resampling, format!("From 44.1 kHz to 96 kHz ({name}, High quality). This rate is chosen in Settings."));
        e.set_resampling("Very high", "96 kHz"); // the quality alone: the song restarts with the other filter
        wait_ready(&e, 500);
        let _ = e.pull(500);
        assert!(e.info().unwrap().resampling.starts_with(&format!("From 44.1 kHz to 96 kHz ({name}, Very high quality)")));
        e.set_resampling("Very high", "44.1 kHz");
        wait_ready(&e, 500);
        let _ = e.pull(500);
        let info = e.info().unwrap();
        assert_eq!((info.rate, info.resampling.as_str()), (44_100, "None: the song already has the rate chosen in Settings, 44.1 kHz"));
        e.set_resampling("High", audioout::RESAMPLE_AUTO);
        wait_ready(&e, 500);
        let _ = e.pull(500);
        assert_eq!(e.info().unwrap().resampling, "None: the device runs at the song's rate");
        // a device that cannot run at the chosen rate plays as before, and the row says why
        let mut e = Engine::manual_device(TestDevice { rates: vec![44_100, 48_000], ..Default::default() });
        e.set_resampling("High", "192 kHz");
        e.play(&a, 0.0, song);
        wait_ready(&e, 500);
        let _ = e.pull(500);
        let info = e.info().unwrap();
        assert_eq!(info.rate, 44_100);
        assert_eq!(
            info.resampling,
            "None: the device runs at the song's rate. The device cannot run at 192 kHz, so the rate chosen in Settings is not used."
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.50.2 (the user's report of 2026-12-24, "when I switched songs, this happened"): a TV stays
    /// at the rate it runs at whatever the songs' rates are, unless Settings chooses another, and
    /// the Resampling row says why; songs of different rates follow each other without a gap.
    #[test]
    fn a_tv_stays_at_one_rate_whatever_the_songs_have_2502() {
        let dir = std::env::temp_dir().join(format!("rhr-tv-2502-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let songs: Vec<(u32, String)> =
            [44_100, 48_000, 96_000].iter().map(|r| (*r, noise(&dir, &format!("{r}.flac"), 0.5, *r, 24, 2))).collect();
        let tv = || TestDevice { rates: vec![32_000, 44_100, 48_000, 96_000], steady: 48_000, ..Default::default() };
        let why = " A TV or monitor stays at one sample rate, because changing it between songs can leave it without sound.";
        let mut e = Engine::manual_device(tv());
        for (r, path) in &songs {
            e.play(path, 0.0, rate(*r));
            wait_ready(&e, 500);
            let _ = e.pull(500);
            let info = e.info().unwrap();
            assert_eq!(info.rate, 48_000, "{r}");
            if *r == 48_000 {
                assert_eq!(info.resampling, "None: the device runs at the song's rate");
            } else {
                assert!(info.resampling.starts_with("From ") && info.resampling.ends_with(&format!("quality).{why}")), "{}", info.resampling);
            }
        }
        // one after the other, through the same output
        e.play(&songs[0].1, 0.0, rate(44_100));
        e.set_next(Some((&songs[2].1, rate(96_000))));
        let (got, events) = pull_until(&mut e, 480, |ev| {
            ev.iter().filter(|x| matches!(x, Event::Started { .. })).count() == 2 && ev.iter().any(|x| matches!(x, Event::Ended { .. }))
        });
        let followed = events.iter().any(|x| matches!(x, Event::Ended { chained: true, .. }));
        assert!(followed && got.len() >= 2 * 24_000, "{events:?}");
        // a rate chosen in Settings that the TV has is used, and is kept once it is no longer chosen
        e.set_resampling("High", "96 kHz");
        e.play(&songs[0].1, 0.0, rate(44_100));
        wait_ready(&e, 500);
        let _ = e.pull(500);
        let info = e.info().unwrap();
        assert_eq!(info.rate, 96_000);
        assert!(info.resampling.ends_with("This rate is chosen in Settings."), "{}", info.resampling);
        // one it does not have is not, and the row gives both reasons
        e.set_resampling("High", "192 kHz");
        e.play(&songs[0].1, 0.0, rate(44_100));
        wait_ready(&e, 500);
        let _ = e.pull(500);
        let info = e.info().unwrap();
        assert_eq!(info.rate, 48_000);
        let both = format!("The device cannot run at 192 kHz, so the rate chosen in Settings is not used.{why}");
        assert!(info.resampling.ends_with(&both), "{}", info.resampling);
        // bit-perfect playback gives the TV the song's own rate, as chosen
        e.set_resampling("High", audioout::RESAMPLE_AUTO);
        e.set_bit_perfect(true);
        e.play(&songs[2].1, 0.0, song_of_file(&songs[2].1));
        wait_ready(&e, 500);
        assert_eq!(e.info().unwrap().rate, 96_000);
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.54 (the user's report of 2026-12-25, "no audio from the music video"): a paused song that
    /// has the device for itself gives it back when it is lent, goes on at its place when it plays
    /// again, and waits without the device while it is moved, or another song is made ready.
    #[test]
    fn a_paused_song_lends_the_device_and_goes_on_where_it_was_254() {
        let dir = std::env::temp_dir().join(format!("rhr-lent-254-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (tone(&dir, "a.flac", 12.0, 44_100, &[]), tone(&dir, "b.flac", 6.0, 44_100, &[]));
        let started = |ev: &[Event], p: &str| ev.iter().filter(|x| matches!(x, Event::Started { path, .. } if path == p)).count();
        for exclusive in [true, false] {
            let mut e = Engine::manual_device(TestDevice { rates: vec![44_100], formats: vec![Format::F32], ..Default::default() });
            e.set_bit_perfect(exclusive);
            let token = e.play(&a, 0.0, rate(44_100));
            let _ = take(&mut e, 2 * 44_100);
            assert_eq!(started(&e.take_events(), &a), 1);
            let before = e.position().unwrap();
            assert!(before > 1.9, "{before}");
            // lent: closed when it was this app's alone; the mixer's stream may stay (it is silent)
            e.lend_device();
            assert!(e.is_paused());
            assert_eq!(e.has_output(), !exclusive);
            assert_eq!(e.now(), Some((token, a.clone())));
            assert!((e.position().unwrap() - before).abs() < 0.01, "{before} then {:?}", e.position());
            // it goes on where it was, the same song (nothing is said to have started again)
            e.resume();
            assert!(!e.is_paused() && e.has_output());
            let _ = take(&mut e, 44_100);
            let at = e.position().unwrap();
            assert!((at - before - 1.0).abs() < 0.1, "{before} then {at}");
            assert_eq!(e.now(), Some((token, a.clone())));
            assert_eq!(started(&e.take_events(), &a), 0);
            // moved, and a change in Settings, while it is lent: the device stays free
            e.lend_device();
            e.seek(8.0);
            e.set_bit_perfect(!exclusive);
            e.set_bit_perfect(exclusive);
            assert!(!e.has_output() && e.is_paused() && e.position() == Some(8.0), "{:?}", e.position());
            // another song made ready then, and played: it starts, once
            let token = e.cue(&b, 1.0, rate(44_100));
            assert!(!e.has_output() && e.now() == Some((token, b.clone())) && e.position() == Some(1.0));
            e.set_next(Some((&a, rate(44_100))));
            e.resume();
            let _ = take(&mut e, 44_100);
            assert!((e.position().unwrap() - 2.0).abs() < 0.1, "{:?}", e.position());
            assert_eq!(started(&e.take_events(), &b), 1);
            assert_eq!(e.next_path().as_deref(), Some(a.as_str()), "the song after it still follows");
            // a song that plays takes the device back by itself
            e.lend_device();
            e.play(&a, 0.0, rate(44_100));
            assert!(e.has_output() && !e.is_paused());
            let _ = take(&mut e, 4_410);
            assert_eq!(started(&e.take_events(), &a), 1);
        }
        // a song ready since the start (`cue()`) that never played: lent, then played
        let mut e = Engine::manual_device(TestDevice { rates: vec![44_100], formats: vec![Format::F32], ..Default::default() });
        e.set_bit_perfect(true);
        e.cue(&a, 3.0, rate(44_100));
        assert!(e.has_output());
        e.lend_device();
        assert!(!e.has_output());
        e.resume();
        let _ = take(&mut e, 4_410);
        assert_eq!(started(&e.take_events(), &a), 1);
        assert!((e.position().unwrap() - 3.1).abs() < 0.1);
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.57 (the user's ask of 2026-12-26): while its music video is heard, a song goes on without a
    /// sound and without its device, moves and pauses as always, and is heard again where it is.
    #[test]
    fn a_silent_song_goes_on_without_its_device_257() {
        let dir = std::env::temp_dir().join(format!("rhr-silent-257-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (tone(&dir, "a.flac", 30.0, 44_100, &[]), tone(&dir, "b.flac", 6.0, 48_000, &[]));
        let mut e = Engine::manual_device(TestDevice { rates: vec![44_100, 48_000], formats: vec![Format::F32], ..Default::default() });
        for exclusive in [true, false] {
            e.set_bit_perfect(exclusive);
            let token = e.play(&a, 0.0, rate(44_100));
            let _ = take(&mut e, 2 * 44_100);
            e.take_events();
            let device = e.info().unwrap().device;
            assert_eq!(e.set_silent(true), exclusive, "it had the device for itself");
            assert!(e.is_silent() && !e.is_paused() && e.now() == Some((token, a.clone())));
            assert_ne!(e.info().unwrap().device, device);
            // (a timer plays it, nobody takes its samples here)
            let wait = |e: &Engine, to: f64| {
                let t0 = Instant::now();
                while e.position().unwrap() < to {
                    assert!(t0.elapsed() < Duration::from_secs(60), "{:?}", e.position());
                    std::thread::sleep(Duration::from_millis(20));
                }
            };
            wait(&e, 2.6);
            assert!(!e.set_silent(true));
            e.seek(8.0);
            wait(&e, 8.3);
            assert!(e.position().unwrap() < 12.0);
            e.pause();
            std::thread::sleep(Duration::from_millis(200));
            let at = e.position().unwrap();
            std::thread::sleep(Duration::from_millis(300));
            assert!((e.position().unwrap() - at).abs() < 0.05);
            // heard again, still paused, then played on: the same song at the same place
            assert!(!e.set_silent(false) && e.is_paused());
            assert_eq!(e.info().unwrap().device, device);
            e.resume();
            let _ = take(&mut e, 44_100);
            assert!((e.position().unwrap() - at - 1.0).abs() < 0.2, "{at} then {:?}", e.position());
            assert!(!e.take_events().iter().any(|x| matches!(x, Event::Started { .. })), "it did not begin again");
            // another song begins in silence, and is said to
            e.set_silent(true);
            e.play(&b, 0.0, rate(48_000));
            wait(&e, 0.3);
            assert!(e.take_events().iter().any(|x| matches!(x, Event::Started { path, .. } if *path == b)));
            e.stop();
            e.set_silent(false);
            assert!(!e.is_silent() && e.now().is_none());
        }
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.50.2 (the user's report of 2026-12-24): the device chosen in Settings isn't connected, so
    /// the sound goes to the system's default: said once for each device it goes to, and once when
    /// the chosen one is back; with the default itself chosen nothing is said.
    #[test]
    fn a_chosen_device_that_is_not_connected_is_told_2502() {
        let dir = std::env::temp_dir().join(format!("rhr-missing-2502-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = tone(&dir, "a.flac", 4.0, 44_100, &[]);
        let told = |e: &mut Engine| -> Vec<(String, String, bool)> {
            let one = |x: Event| if let Event::OutputDevice { chosen, to, missing } = x { Some((chosen, to, missing)) } else { None };
            e.take_events().into_iter().filter_map(one).collect()
        };
        let mut e = Engine::manual_device(TestDevice { name: "TV".into(), connected: vec!["Desk DAC".into()], ..Default::default() });
        e.set_device("Bluetooth Speaker");
        e.play(&a, 0.0, rate(44_100));
        assert_eq!(told(&mut e), [("Bluetooth Speaker".to_string(), "TV".to_string(), true)]);
        let info = e.info().unwrap();
        assert_eq!((info.device.as_str(), info.missing.as_str()), ("TV", "Bluetooth Speaker"));
        assert_eq!(e.instead().as_deref(), Some("TV"));
        e.play(&a, 0.0, rate(44_100));
        assert_eq!(told(&mut e), [], "once");
        // the system moves the sound to another default: the song goes on there at its place
        wait_ready(&e, 44_100);
        let _ = e.pull(44_100);
        e.test_device.name = "Laptop Speakers".into();
        stream_error(&e.shared, &cpal::ErrorKind::DeviceChanged.into());
        e.poll();
        assert_eq!(e.info().unwrap().device, "TV", "not while the system is still at it");
        *e.shared.moved.lock().unwrap() = Some(Instant::now() - MOVED_AFTER);
        let before = e.position().unwrap();
        e.poll();
        assert_eq!(e.info().unwrap().device, "Laptop Speakers");
        assert!((e.position().unwrap() - before).abs() < 0.2 && before > 0.5, "{before} then {:?}", e.position());
        assert_eq!(told(&mut e), [("Bluetooth Speaker".to_string(), "Laptop Speakers".to_string(), true)]);
        // the chosen one is connected again: the next song plays on it
        e.test_device.connected.push("Bluetooth Speaker".into());
        e.play(&a, 0.0, rate(44_100));
        assert_eq!(told(&mut e), [("Bluetooth Speaker".to_string(), "Bluetooth Speaker".to_string(), false)]);
        let info = e.info().unwrap();
        assert_eq!((info.device.as_str(), info.missing.as_str()), ("Bluetooth Speaker", ""));
        assert_eq!(e.instead(), None);
        // it stays there whatever the system's default becomes
        e.test_device.name = "TV".into();
        stream_error(&e.shared, &cpal::ErrorKind::DeviceChanged.into());
        *e.shared.moved.lock().unwrap() = Some(Instant::now() - MOVED_AFTER);
        e.poll();
        assert_eq!(e.info().unwrap().device, "Bluetooth Speaker");
        // the system's default chosen: its changes are followed and nothing is said
        e.set_device("");
        assert_eq!(e.info().unwrap().device, "TV");
        e.test_device.name = "Laptop Speakers".into();
        stream_error(&e.shared, &cpal::ErrorKind::DeviceChanged.into());
        *e.shared.moved.lock().unwrap() = Some(Instant::now() - MOVED_AFTER);
        e.poll();
        assert_eq!(e.info().unwrap().device, "Laptop Speakers");
        e.set_device("Desk DAC");
        assert_eq!(e.info().unwrap().device, "Desk DAC");
        assert_eq!(told(&mut e), []);
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_integer_output_format_is_exact_for_a_song_that_fits_and_dithered_otherwise() {
        let dir = std::env::temp_dir().join(format!("rhr-format-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cd = noise(&dir, "cd.flac", 0.4, 44_100, 16, 2);
        let hi = noise(&dir, "hi.flac", 0.4, 44_100, 24, 2);
        let (cd_song, hi_song) = (song_of_file(&cd), song_of_file(&hi));
        let mut e = Engine::manual();
        e.set_output_format("16-bit");
        e.play(&cd, 0.0, cd_song);
        let info = e.info().unwrap();
        assert_eq!((info.sample_format, info.format.as_str(), info.format_note.as_str()), (Format::I16, "16-bit integer", ""));
        let (got, _) = pull_ints_until_end(&mut e, 999);
        let want = ffmpeg_ints(&cd, 16);
        assert_eq!(&got[..want.len()], &want[..], "a 16-bit song at full volume is not dithered");
        assert_eq!(e.info().unwrap().bit_perfect, "Off");
        // the same song into 24 bits: its integers, shifted
        e.set_output_format("24-bit");
        e.play(&cd, 0.0, cd_song);
        assert_eq!(e.info().unwrap().sample_format, Format::I24);
        let (got, _) = pull_ints_until_end(&mut e, 999);
        assert!(got[..want.len()].iter().zip(&want).all(|(g, w)| *g == *w * 256));
        // a 24-bit song into 16 bits is dithered: the engine's stream is the core's, sample for sample
        e.set_output_format("16-bit");
        let reference: Vec<f64> = ffmpeg_floats(&hi).into_iter().map(|x| x as f64).collect();
        for (name, mode) in [("TPDF", dither::Mode::Tpdf), ("Noise shaping", dither::Mode::Shaped)] {
            e.set_dither(name);
            e.set_dither_seed(77);
            e.stop();
            e.output = Output::None; // a new output takes the seed
            e.play(&hi, 0.0, hi_song);
            let (got, _) = pull_ints_until_end(&mut e, 999);
            let want = Dither::new(77, 2).quantise(&reference, 16, mode);
            assert_eq!(&got[..want.len()], &want[..], "{name}");
            assert_eq!(e.info().unwrap().dither, name);
            let err: Vec<f64> = got.iter().zip(&reference).map(|(g, r)| *g as f64 - r * 32768.0).collect();
            let mean = err.iter().sum::<f64>() / err.len() as f64;
            let worst = err.iter().fold(0f64, |m, x| m.max(x.abs()));
            assert!(mean.abs() < 0.05 && worst <= if mode == dither::Mode::Tpdf { 1.5 } else { 6.0 }, "{name}: {mean} {worst}");
        }
        e.set_dither("Off");
        e.play(&hi, 0.0, hi_song);
        let (got, _) = pull_ints_until_end(&mut e, 999);
        assert!(got.iter().zip(&reference).all(|(g, r)| *g == dither::round_sample(*r, 16)));
        // the volume changes the samples, so they are dithered even for a song that fits
        e.set_dither("TPDF");
        e.set_gain(0.25);
        e.set_dither_seed(5);
        e.stop();
        e.output = Output::None;
        e.play(&cd, 0.0, cd_song);
        let (got, _) = pull_ints_until_end(&mut e, 999);
        let quiet: Vec<f64> = ffmpeg_floats(&cd).into_iter().map(|x| x as f64 * 0.25).collect();
        let want = Dither::new(5, 2).quantise(&quiet, 16, dither::Mode::Tpdf);
        assert_eq!(&got[..want.len()], &want[..]);
        // silence (paused, or muted) is never dithered
        e.set_gain(0.0);
        e.play(&cd, 0.0, cd_song);
        wait_ready(&e, 500);
        assert!(e.pull_ints(500).iter().all(|x| *x == 0), "muted: silence, without noise");
        e.set_gain(0.25);
        e.pause();
        assert!(e.pull_ints(500).iter().all(|x| *x == 0), "paused: silence, without noise");

        // a device without the format asked for gets the nearest it has, and the note says so
        let mut e = Engine::manual_device(TestDevice { shared_formats: vec![Format::F32], ..Default::default() });
        e.set_output_format("24-bit");
        e.play(&cd, 0.0, cd_song);
        let info = e.info().unwrap();
        assert_eq!(info.sample_format, Format::F32);
        assert_eq!(info.format_note, "The device has no 24-bit format, so 32-bit float is used.");
        let mut e = Engine::manual_device(TestDevice { shared_formats: vec![Format::I16, Format::I32], ..Default::default() });
        e.set_output_format("24-bit");
        e.play(&cd, 0.0, cd_song);
        let info = e.info().unwrap();
        assert_eq!((info.sample_format, info.format_note.as_str()), (Format::I32, "The device has no 24-bit format, so 32-bit is used."));
        e.set_output_format("16-bit"); // changed while playing: the device opens again
        let info = e.info().unwrap();
        assert_eq!((info.sample_format, info.format_note.as_str()), (Format::I16, ""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bit_perfect_applies_replaygain_and_a_fixed_rate_and_says_so() {
        let dir = std::env::temp_dir().join(format!("rhr-bitperfect25-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = noise(&dir, "plain.flac", 0.4, 44_100, 16, 2);
        let a = tagged(&plain, &dir, "a.flac", &["REPLAYGAIN_TRACK_GAIN=-6.00 dB"]);
        let song = song_of_file(&a);
        let mut e = Engine::manual();
        e.set_bit_perfect(true);
        e.set_replaygain("Track", 0.0, true);
        // a song without a gain stays bit-perfect
        e.play(&plain, 0.0, song);
        let (got, _) = pull_ints_until_end(&mut e, 999);
        let want = ffmpeg_ints(&plain, 16);
        assert_eq!(&got[..want.len()], &want[..]);
        e.play(&plain, 0.0, song);
        wait_ready(&e, 500);
        let _ = e.pull_ints(500);
        assert_eq!(e.info().unwrap().bit_perfect, "Yes: 16-bit, 44.1 kHz, Test output");
        // with a gain: applied, dithered, the device still the app's alone at the song's rate
        e.set_dither_seed(9);
        e.stop();
        e.output = Output::None;
        e.play(&a, 0.0, song);
        let info = e.info().unwrap();
        assert_eq!((info.rate, info.sample_format), (44_100, Format::I16));
        let (got, _) = pull_ints_until_end(&mut e, 999);
        let reference: Vec<f64> = gained(&a, -6.0).into_iter().map(|x| x as f64).collect();
        let want = Dither::new(9, 2).quantise(&reference, 16, dither::Mode::Tpdf);
        assert_eq!(&got[..want.len()], &want[..]);
        e.play(&a, 0.0, song);
        wait_ready(&e, 500);
        let _ = e.pull_ints(500);
        assert_eq!(e.info().unwrap().bit_perfect, "No: ReplayGain is on, so the samples are changed. The device still runs at 44.1 kHz.");
        assert_eq!(e.gain(), 1.0);
        // off again while playing: bit-perfect again
        e.set_replaygain("Off", 0.0, true);
        settle_replaygain(&mut e);
        wait_ready(&e, 500);
        let _ = e.pull_ints(500);
        assert!(e.info().unwrap().bit_perfect.starts_with("Yes: "), "{}", e.info().unwrap().bit_perfect);
        // a fixed rate: the song is resampled, the device runs at that rate, and the line says why
        e.set_resampling("High", "96 kHz");
        wait_ready(&e, 500);
        let _ = e.pull_ints(500);
        let info = e.info().unwrap();
        assert_eq!(info.rate, 96_000);
        assert_eq!(
            info.bit_perfect,
            "No: The song is resampled to 96 kHz as set in Settings, so the samples are changed. The device still runs at 96 kHz."
        );
        assert!(info.resampling.ends_with("This rate is chosen in Settings.") && info.format_note.is_empty());
        // a device without that rate: the song's own rate, bit-perfect as before
        let mut e = Engine::manual_device(TestDevice { rates: vec![44_100, 48_000], formats: vec![Format::I16], ..Default::default() });
        e.set_bit_perfect(true);
        e.set_resampling("High", "96 kHz");
        e.play(&plain, 0.0, song);
        assert_eq!(e.info().unwrap().rate, 44_100);
        let (got, _) = pull_ints_until_end(&mut e, 999);
        let want = ffmpeg_ints(&plain, 16);
        assert_eq!(&got[..want.len()], &want[..]);
        let _ = std::fs::remove_dir_all(&dir);
    }
    // ------------------------------------------------------ the 2.5 review ---

    #[test]
    fn a_fixed_rate_is_not_used_when_bit_perfect_playback_cannot_have_the_device() {
        // bit-perfect playback that could not have the device plays through the normal path
        // without the rate chosen in Settings (as Python's `_shared_plan()`), and the next song
        // is planned the same way, so the songs still follow each other gaplessly
        let dir = std::env::temp_dir().join(format!("rhr-busy-fixed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = noise(&dir, "a.flac", 0.3, 44_100, 16, 2);
        let b = noise(&dir, "b.flac", 0.2, 44_100, 16, 2);
        let (sa, sb) = (song_of_file(&a), song_of_file(&b));
        let mut e = Engine::manual_device(TestDevice { busy: true, ..Default::default() });
        e.set_bit_perfect(true);
        e.set_resampling("High", "96 kHz");
        e.play(&a, 0.0, sa);
        e.set_next(Some((&b, sb)));
        let info = e.info().unwrap();
        assert_eq!((info.rate, info.sample_format), (44_100, Format::F32));
        assert_eq!(info.bit_perfect, format!("No: {}", bitperfect::BUSY));
        assert_eq!(info.resampling, "None: the device runs at the song's rate", "not 'The device cannot run at 96 kHz'");
        assert_eq!(e.live_segment().unwrap().fixed, 0);
        let (_, ev) = pull_until(&mut e, 700, |ev| ev.iter().any(|x| matches!(x, Event::Ended { chained: false, .. })));
        let chained: Vec<bool> = ev.iter().filter_map(|x| if let Event::Ended { chained, .. } = x { Some(*chained) } else { None }).collect();
        assert_eq!(chained, vec![true, false], "a and b follow each other gaplessly: {ev:?}");
        // without bit-perfect playback the same device takes the rate chosen in Settings
        e.set_bit_perfect(false);
        e.play(&a, 0.0, sa);
        assert_eq!(e.info().unwrap().rate, 96_000);
        assert_eq!(e.live_segment().unwrap().fixed, 96_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bit_perfect_dithers_a_song_the_device_format_does_not_hold() {
        // an exclusive device with only 16-bit integers: a 24-bit song is converted with the
        // dither of the setting (it used to be only rounded); a 16-bit song stays exact
        let dir = std::env::temp_dir().join(format!("rhr-bp-misfit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cd = noise(&dir, "cd.flac", 0.4, 44_100, 16, 2);
        let hi = noise(&dir, "hi.flac", 0.4, 44_100, 24, 2);
        let (cd_song, hi_song) = (song_of_file(&cd), song_of_file(&hi));
        let mut e = Engine::manual_device(TestDevice { formats: vec![Format::I16], ..Default::default() });
        e.set_bit_perfect(true);
        e.play(&cd, 0.0, cd_song);
        assert_eq!(e.info().unwrap().sample_format, Format::I16);
        let (got, _) = pull_ints_until_end(&mut e, 999);
        let want = ffmpeg_ints(&cd, 16);
        assert_eq!(&got[..want.len()], &want[..], "a song that fits stays bit-perfect");
        let reference: Vec<f64> = ffmpeg_floats(&hi).into_iter().map(|x| x as f64).collect();
        for (name, mode) in [("TPDF", dither::Mode::Tpdf), ("Noise shaping", dither::Mode::Shaped)] {
            e.set_dither(name);
            e.set_dither_seed(41);
            e.stop();
            e.output = Output::None; // a new output takes the seed
            e.play(&hi, 0.0, hi_song);
            let info = e.info().unwrap();
            assert_eq!(info.sample_format, Format::I16);
            assert_eq!(info.bit_perfect, "No: The device has no 24-bit format, so the samples are converted.");
            let (got, _) = pull_ints_until_end(&mut e, 999);
            let want = Dither::new(41, 2).quantise(&reference, 16, mode);
            assert_eq!(&got[..want.len()], &want[..], "{name}");
        }
        e.set_dither("Off"); // rounding alone, as before
        e.play(&hi, 0.0, hi_song);
        let (got, _) = pull_ints_until_end(&mut e, 999);
        assert!(got.iter().zip(&reference).all(|(g, r)| *g == dither::round_sample(*r, 16)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switching_replaygain_on_reads_the_tags_in_a_thread() {
        // a song started with ReplayGain off never had its tags read: turning it on reads them
        // (ffprobe, which a slow disk holds up) in a thread, never on the caller's (the window's)
        let dir = std::env::temp_dir().join(format!("rhr-regain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = noise(&dir, "plain.flac", 1.0, 44_100, 16, 2);
        let a = tagged(&plain, &dir, "a.flac", &["REPLAYGAIN_TRACK_GAIN=-6.48 dB"]);
        let song = song_of_file(&a);
        let mut e = Engine::manual();
        e.play(&a, 0.0, song);
        wait_ready(&e, 4000);
        let before = e.pull(4000);
        assert!(!TAG_READS.lock().unwrap().iter().any(|(_, p)| *p == a), "Off: the tags are not read");
        e.set_replaygain("Track", 0.0, true);
        assert!(!tags_read_here(&a), "set_replaygain() read the tags on the caller's thread");
        settle_replaygain(&mut e);
        assert!(!tags_read_here(&a) && TAG_READS.lock().unwrap().iter().any(|(_, p)| *p == a));
        wait_ready(&e, 4000);
        let after = e.pull(4000);
        assert_eq!(e.info().unwrap().replaygain, "Track gain −6.48 dB (from the song's tags)");
        let db = 20.0 * (rms(&after) / rms(&before)).log10();
        assert!((db + 6.48).abs() < 0.3, "heard at once: {db} dB");
        // a change that keeps the level only changes the row's text, without a restart
        let id = e.live_segment().unwrap().id;
        e.set_replaygain("Album", 0.0, true); // no album gain: the track's, said the new way
        settle_replaygain(&mut e);
        assert_eq!(e.live_segment().unwrap().id, id, "restarted for the same level");
        assert_eq!(e.info().unwrap().replaygain, "Track gain −6.48 dB (from the song's tags). This song has no album gain.");
        assert!(!tags_read_here(&a));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_equalizer_comes_before_the_volume_for_an_integer_device() {
        // the spec's order (ReplayGain, equalizer, DSP chain, VST, volume, dither), as on the float
        // path and in the Tk app: the samples before the rounding are the equalizer's, times the gain
        let dir = std::env::temp_dir().join(format!("rhr-eq-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = noise(&dir, "a.flac", 0.4, 44_100, 16, 2);
        let mut eq = EqState::default();
        eq.enabled = true;
        eq.graphic_enabled = true;
        eq.apply_preset("Rock");
        let mut e = Engine::manual();
        e.set_output_format("32-bit");
        e.set_dither("Off");
        e.set_eq(&eq);
        e.set_gain(0.3);
        e.play(&a, 0.0, song_of_file(&a));
        wait_ready(&e, 2000);
        let got = e.pull_ints(2000);
        let Output::Manual { state, .. } = &e.output else { panic!("the test output") };
        let mut want: Vec<f64> = ffmpeg_floats(&a)[..4000].iter().map(|x| *x as f64).collect();
        let mut reference = EqProcessor::new(&eq, 44_100.0, CHANNELS);
        reference.process_f64(&mut want);
        let gain = 0.3f32 as f64;
        for x in want.iter_mut() {
            *x *= gain;
        }
        assert_eq!(state.wide, want, "the equalizer first, then the volume");
        assert!(got.iter().zip(&want).all(|(g, w)| *g == dither::round_sample(*w, 32)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether any process has the file open: what makes Windows refuse to replace it (seen
    /// in /proc on Linux, with lsof on macOS; Windows refuses by itself).
    pub(crate) fn held_open(path: &str) -> bool {
        #[cfg(target_os = "linux")]
        {
            let Ok(target) = std::fs::canonicalize(path) else { return false };
            let Ok(procs) = std::fs::read_dir("/proc") else { return false };
            for proc_dir in procs.flatten() {
                if !proc_dir.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let Ok(fds) = std::fs::read_dir(proc_dir.path().join("fd")) else { continue };
                if fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|l| l == target)) {
                    return true;
                }
            }
            false
        }
        #[cfg(target_os = "macos")]
        {
            // (FFmpeg only: what the engine has open, not an indexer that looks in)
            std::process::Command::new("lsof")
                .args(["-a", "-c", "ffmpeg", "-t", "--", path])
                .output()
                .is_ok_and(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = path;
            false
        }
    }

    /// Waits until FFmpeg has the file open (it is started a moment before).
    fn wait_held(e: &Engine, path: &str) {
        let t0 = Instant::now();
        while !e.decoding().iter().any(|p| p == path) || (!cfg!(windows) && !held_open(path)) {
            assert!(t0.elapsed() < Duration::from_secs(15), "FFmpeg never opened {path}: {:?}", e.decoding());
            std::thread::sleep(Duration::from_millis(10));
        }
        if cfg!(windows) {
            std::thread::sleep(Duration::from_millis(1000));
        }
    }

    /// Exactly `frames` stereo frames from the manual output.
    fn take(e: &mut Engine, frames: usize) -> Vec<f32> {
        let mut out = vec![];
        while out.len() < frames * CHANNELS {
            let n = (frames - out.len() / CHANNELS).min(1000);
            let t0 = Instant::now();
            while !e.ready(n) {
                assert!(t0.elapsed() < Duration::from_secs(15), "nothing more came");
                std::thread::sleep(Duration::from_millis(2));
            }
            out.extend(e.pull(n));
        }
        out
    }

    #[test]
    fn a_song_being_written_is_let_go_of_and_plays_on_where_it_was() {
        // 2.5: FFmpeg keeps the song it decodes open (a paused song: as long as it is paused), and
        // Windows then refuses to replace it (the jacket test's song 7 on the Windows runner);
        // elsewhere an in-use check refuses as Windows does while a process has the file open
        let dir = std::env::temp_dir().join(format!("rhr-audio-release-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().into_owned();
        let check = (!cfg!(windows)).then(|| {
            let root = root.clone();
            realhires::embed::add_in_use_check(Arc::new(move |p: &str| {
                std::fs::canonicalize(p).is_ok_and(|c| c.to_string_lossy().starts_with(&root)) && held_open(p)
            }))
        });
        let checkable = cfg!(any(windows, target_os = "linux", target_os = "macos"));
        let song = Song { rate: 44_100, channels: 2, bits: 16, ..Default::default() };
        let a = noise(&dir, "a.flac", 12.0, 44_100, 16, 2);
        let b = noise(&dir, "b.flac", 1.5, 44_100, 16, 2);
        let (ref_a, ref_b) = (ffmpeg_floats(&a), ffmpeg_floats(&b));
        let started = |ev: &[Event], p: &str| ev.iter().any(|x| matches!(x, Event::Started { path, .. } if path == p));
        let ended = |ev: &[Event], p: &str| ev.iter().any(|x| matches!(x, Event::Ended { path, chained: false, .. } if path == p));

        for paused in [true, false] {
            let mut e = Engine::manual();
            let token = e.play(&a, 0.0, song);
            e.set_next(Some((&b, song)));
            let first = take(&mut e, 44_100);
            assert!(started(&e.take_events(), &a));
            if paused {
                e.pause();
            }
            wait_held(&e, &a);
            let gen = e.shared.buf.lock().unwrap().gen;
            // lyrics saved into the song (a tag write: the audio stays as it is)
            realhires::embed::embed_lyrics(&a, "[00:00.50]la la", "la la").expect("the write goes ahead");
            assert_eq!(realhires::embed::embedded_lyrics(&a).0, "[00:00.50]la la");
            if checkable {
                assert_eq!(e.releases(), 1, "the write was refused and the engine let go of the song");
                assert!(e.shared.buf.lock().unwrap().gen > gen);
            }
            // the same song, at the same place, paused or playing as before, until `poll()` takes it up
            assert_eq!(e.now(), Some((token, a.clone())));
            assert!((e.position().unwrap() - 1.0).abs() < 1e-9, "{:?}", e.position());
            assert_eq!(e.is_paused(), paused);
            if checkable {
                assert!(e.retake_pending());
            }
            e.poll();
            assert!(!e.retake_pending());
            wait_held(&e, &a);
            assert_eq!(e.now(), Some((token, a.clone())));
            assert!((e.position().unwrap() - 1.0).abs() < 1e-9, "{:?}", e.position());
            assert_eq!(e.is_paused(), paused);
            assert_eq!(e.next_path().as_deref(), Some(b.as_str()), "the next song still follows");
            if paused {
                assert!(e.pull(1000).iter().all(|x| *x == 0.0));
                e.resume();
            }
            let (rest, events) = pull_until(&mut e, 999, |ev| ended(ev, &b));
            assert!(!events.iter().any(|x| matches!(x, Event::Started { path, .. } if *path == a)), "{events:?}");
            assert!(started(&events, &b) && ended(&events, &b), "{events:?}");
            let n = ref_a.len() - first.len();
            assert_eq!(first[..], ref_a[..first.len()]);
            assert!(rest[..n].iter().zip(&ref_a[first.len()..]).all(|(x, y)| (x - y).abs() < 1e-6), "the song did not go on where it was");
            assert_eq!(rest[n..n + ref_b.len()], ref_b[..], "the next song lost its gapless join");
        }

        // the decoder had gone on with the next song for the gapless join: that song is written,
        // the song heard goes on where it was, and the next one follows it again without a gap
        let c = noise(&dir, "c.flac", 2.5, 44_100, 16, 2);
        let d = noise(&dir, "d.flac", 6.0, 44_100, 16, 2);
        let (ref_c, ref_d) = (ffmpeg_floats(&c), ffmpeg_floats(&d));
        let mut e = Engine::manual();
        let token = e.play(&c, 0.0, song);
        e.set_next(Some((&d, song)));
        let first = take(&mut e, 44_100);
        wait_held(&e, &d);
        assert_eq!(e.decoding(), vec![d.clone()], "c is decoded to its end; d is decoded behind it");
        assert!(e.next_path().is_none());
        let releases = e.releases();
        realhires::embed::embed_lyrics(&d, "", "words").expect("the write goes ahead");
        if checkable {
            assert_eq!(e.releases(), releases + 1);
        }
        assert_eq!(e.now(), Some((token, c.clone())));
        e.poll();
        assert_eq!(e.next_path().as_deref(), Some(d.as_str()), "the next song follows again");
        let (rest, events) = pull_until(&mut e, 777, |ev| ended(ev, &d));
        assert!(started(&events, &d), "{events:?}");
        let got: Vec<f32> = first.into_iter().chain(rest).collect();
        let want: Vec<f32> = ref_c.iter().chain(&ref_d).copied().collect();
        assert!(got.len() >= want.len());
        assert!(got[..want.len()].iter().zip(&want).all(|(x, y)| (x - y).abs() < 1e-6), "a gap or a lost sample");
        assert!(got[want.len()..].iter().all(|x| *x == 0.0));
        drop(e);
        if let Some(id) = check {
            realhires::embed::remove_in_use_check(id);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.30 (issue #13 1bt): a buffer underrun or overrun the output reports (the user's Mac
    /// said "The audio output failed: A buffer underrun or overrun occurred.." and stopped)
    /// goes into the log, at most once a minute with how many there were, and the song plays
    /// on; any other error of the output stops it, with one full stop.
    #[test]
    fn output_hiccups_go_to_the_log_and_the_song_plays_on_230() {
        use realhires::applog;
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("rhr-audio-1bt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let logs = dir.join("logs");
        applog::use_folder(Some(logs.clone()));
        let e = Engine::manual();
        for _ in 0..5 {
            stream_error(&e.shared, &cpal::ErrorKind::Xrun.into());
        }
        stream_error(&e.shared, &cpal::ErrorKind::RealtimeDenied.into());
        assert!(e.take_events().is_empty(), "no failure: the song plays on");
        assert_eq!(e.shared.glitches.lock().unwrap().count, 6);
        let logged = applog::read_entries(&logs, 100, |x| x.source == "playback" && x.message.starts_with("The audio output reported"));
        assert_eq!(logged.len(), 1, "one entry a minute at most: {logged:?}");
        assert_eq!(logged[0].level, applog::WARNING);
        assert_eq!(logged[0].message, "The audio output reported a hiccup (A buffer underrun or overrun occurred); the song played on.");
        // a minute later, the next one says how many there were since
        e.shared.glitches.lock().unwrap().logged = Some(Instant::now() - GLITCH_LOG_EVERY);
        stream_error(&e.shared, &cpal::ErrorKind::Xrun.into());
        let logged = applog::read_entries(&logs, 100, |x| x.source == "playback" && x.message.starts_with("The audio output reported"));
        assert_eq!(logged.len(), 2, "{logged:?}");
        assert!(logged.iter().any(|x| x.message.starts_with("The audio output reported 6 hiccups since the last entry")), "{logged:?}");
        // a device that went away stops the playback, with one full stop
        stream_error(&e.shared, &cpal::ErrorKind::DeviceNotAvailable.into());
        let events = e.take_events();
        assert!(
            matches!(&events[..], [Event::OutputError(m)] if m == "The audio output failed: The requested audio device is not available. It may have been disconnected."),
            "{events:?}"
        );
        applog::stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Issue #13 item 9: on a phone, an output that went away (headphones pulled out or plugged
    /// in, a Bluetooth device gone) is opened again a moment later, at the song's position and
    /// paused or playing as it was, on the device music plays on now; it is not a failure.  One
    /// that keeps going away stops the song with the output's error, as on the desktop.
    #[test]
    fn a_phone_output_that_went_away_is_opened_again_9() {
        let dir = std::env::temp_dir().join(format!("rhr-audio-reroute9-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = tone(&dir, "a.flac", 4.0, 44_100, &[]);
        let mut e = Engine::manual();
        e.shared.reroute.store(true, Ordering::Relaxed);
        e.play(&a, 0.0, rate(44_100));
        let (_, events) = pull_until(&mut e, 4410, |ev| ev.iter().any(|x| matches!(x, Event::Started { .. })));
        assert!(events.iter().any(|x| matches!(x, Event::Started { path, .. } if *path == a)), "{events:?}");
        let t0 = Instant::now();
        while e.position().unwrap_or(0.0) < 1.0 && t0.elapsed() < Duration::from_secs(20) {
            while !e.ready(4410) && t0.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(2));
            }
            e.pull(4410);
        }
        let before = e.position().unwrap();
        assert!(before > 0.9, "{before}");
        e.pause();
        let lost = |e: &mut Engine| {
            stream_error(&e.shared, &cpal::ErrorKind::DeviceNotAvailable.into());
            stream_error(&e.shared, &cpal::ErrorKind::DeviceNotAvailable.into()); // the stream says it twice
            e.poll();
            assert!(e.take_events().is_empty(), "no failure, and not at once");
            assert!(e.shared.lost.lock().unwrap().is_some(), "waits for the pause headphones ask for");
            *e.shared.lost.lock().unwrap() = Some(Instant::now() - REROUTE_AFTER);
            e.poll();
            assert!(e.shared.lost.lock().unwrap().is_none());
        };
        lost(&mut e);
        assert_eq!(e.rerouted.len(), 1, "opened again");
        assert!(e.is_paused(), "still paused");
        let after = e.position().unwrap();
        assert!((after - before).abs() < 0.2, "at its position: {before} then {after}");
        assert!(e.take_events().iter().all(|x| !matches!(x, Event::OutputError(_))));
        lost(&mut e);
        lost(&mut e);
        assert_eq!(e.rerouted.len(), 3);
        // the fourth time within 10 seconds: the output has failed
        stream_error(&e.shared, &cpal::ErrorKind::DeviceNotAvailable.into());
        *e.shared.lost.lock().unwrap() = Some(Instant::now() - REROUTE_AFTER);
        e.poll();
        let events = e.take_events();
        assert!(
            matches!(&events[..], [Event::OutputError(m)] if m == "The audio output failed: The requested audio device is not available. It may have been disconnected."),
            "{events:?}"
        );
        // on the desktop (the flag off), a device that went away stops the song at once
        e.shared.reroute.store(false, Ordering::Relaxed);
        stream_error(&e.shared, &cpal::ErrorKind::DeviceNotAvailable.into());
        assert!(matches!(&e.take_events()[..], [Event::OutputError(_)]));
        // 2.38.2: the next song opens the output again, although the old one had what it needs
        let used = |e: &Engine| matches!(&e.output, Output::Manual { state, .. } if !state.scratch.is_empty());
        e.pull(441);
        e.stop();
        assert!(used(&e));
        e.play(&a, 0.0, rate(44_100));
        assert!(!used(&e), "a new output");
        e.pull(441);
        e.stop();
        e.play(&a, 0.0, rate(44_100));
        assert!(used(&e), "one that works stays open");
        drop(e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.6, 1z: FLAC files of several kinds (16- and 24-bit, high rates, an embedded cover,
    /// an ID3 tag or large padding in front, cut short) play to their end; stopping a song
    /// in every normal way (a seek, another song, Stop, quitting), also before its first
    /// sample, is never a failure and writes nothing to the log; a song that cannot be
    /// played fails with one sentence and a log entry that holds FFmpeg's whole output.
    /// `tests/test_playback_errors_26.py` checks the Python engine.
    #[test]
    fn playback_errors_26_flac_kinds_normal_stops_and_failures_in_a_sentence() {
        use realhires::{applog, playerror as pe};
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("rhr-audio-1z-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let logs = dir.join("logs");
        applog::use_folder(Some(logs.clone()));
        // (tests running beside this one may log failures of their own songs meanwhile)
        let mine = dir.to_string_lossy().into_owned();
        let playback = || applog::read_entries(&logs, 1000, |e| e.source == "playback" && e.message.starts_with(&mine));
        let stereo = ["-ac", "2"];
        let s16 = tone(&dir, "16-44.flac", 1.0, 44_100, &[&stereo[..], &["-sample_fmt", "s16"]].concat());
        let s24 = |name: &str, rate| {
            tone(&dir, name, 1.0, rate, &[&stereo[..], &["-sample_fmt", "s32", "-bits_per_raw_sample", "24"]].concat())
        };
        let mut kinds = vec![s16.clone(), s24("24-96.flac", 96_000), s24("24-192.flac", 192_000)];
        // an embedded cover
        let png = dir.join("cover.png");
        let made = |args: &[&str]| assert!(command(tool("ffmpeg")).args(args).status().unwrap().success(), "{args:?}");
        made(&["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x320", "-frames:v", "1", &png.to_string_lossy()]);
        let cover = dir.join("cover.flac").to_string_lossy().into_owned();
        made(&["-v", "error", "-y", "-i", &s16, "-i", &png.to_string_lossy(), "-map", "0", "-map", "1", "-c", "copy",
               "-disposition:v", "attached_pic", &cover]);
        kinds.push(cover);
        // an ID3v2 tag in front, and 1 MB of padding after STREAMINFO
        let data = std::fs::read(&s16).unwrap();
        let mut id3 = b"ID3\x04\x00\x00".to_vec();
        id3.extend([0u8, 0, 0x10, 0]); // 2048 bytes of tag (syncsafe)
        id3.extend(vec![0u8; 2048]);
        id3.extend(&data);
        let id3_path = dir.join("id3.flac");
        std::fs::write(&id3_path, id3).unwrap();
        kinds.push(id3_path.to_string_lossy().into_owned());
        assert_eq!(&data[..4], b"fLaC");
        let last = data[4] & 0x80 != 0; // STREAMINFO was the only block
        let mut padded = data[..4].to_vec();
        padded.push(data[4] & 0x7f);
        padded.extend(&data[5..42]);
        let pad_len = 1 << 20;
        padded.push(if last { 0x81 } else { 0x01 });
        padded.extend([(pad_len >> 16) as u8, (pad_len >> 8) as u8, pad_len as u8]);
        padded.extend(vec![0u8; pad_len]);
        padded.extend(&data[42..]);
        let pad_path = dir.join("padding.flac");
        std::fs::write(&pad_path, padded).unwrap();
        kinds.push(pad_path.to_string_lossy().into_owned());
        // cut short: it plays what is there and ends
        let cut = dir.join("cut.flac");
        std::fs::write(&cut, &data[..data.len() / 2]).unwrap();
        kinds.push(cut.to_string_lossy().into_owned());
        for path in &kinds {
            let mut e = Engine::manual();
            let token = e.play(path, 0.0, Song::default());
            let (got, events) = pull_until(&mut e, 4096, |ev| ev.iter().any(|x| matches!(x, Event::Ended { .. } | Event::Failed { .. })));
            assert!(events.iter().any(|x| matches!(x, Event::Ended { token: t, .. } if *t == token)), "{path}: {events:?}");
            assert!(got.iter().fold(0.0f32, |m, x| m.max(x.abs())) > 1e-3, "{path} was heard");
        }
        assert!(playback().is_empty(), "nothing logged: {:?}", playback());

        // normal stops, also before the first sample, are never failures
        let long = tone(&dir, "long.flac", 3.0, 44_100, &stereo);
        let mut e = Engine::manual();
        e.play(&long, 0.0, Song::default());
        e.play(&s16, 0.0, Song::default()); // another song at once
        e.seek(0.5); // a seek at once
        let _ = pull_until(&mut e, 2048, |_| true);
        e.seek(0.8);
        e.play(&long, 1.0, Song::default());
        let _ = pull_until(&mut e, 2048, |_| true);
        e.stop();
        e.play(&long, 0.0, Song::default());
        e.set_next(Some((&s16, Song::default())));
        let (_, events) = pull_until(&mut e, 2048, |_| true);
        drop(e); // quitting while it plays (and the next song is being prepared)
        assert!(events.iter().all(|x| !matches!(x, Event::Failed { .. })), "{events:?}");
        std::thread::sleep(Duration::from_millis(300)); // (a decoder thread that would still log)
        assert!(playback().is_empty(), "nothing logged: {:?}", playback());

        // a song FFmpeg reads no audio from: a sentence, and FFmpeg's whole output in the log
        let junk = dir.join("junk.flac");
        std::fs::write(&junk, b"this is not audio, only text".repeat(100)).unwrap();
        let junk = junk.to_string_lossy().into_owned();
        let mut e = Engine::manual();
        let token = e.play(&junk, 0.0, Song::default());
        let (_, events) = pull_until(&mut e, 1000, |ev| ev.iter().any(|x| matches!(x, Event::Failed { .. })));
        let (message, entry) = events
            .iter()
            .find_map(|x| match x {
                Event::Failed { token: t, message, entry, .. } if *t == token => Some((message.clone(), entry.clone())),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{events:?}"));
        assert_eq!(message, pe::sentence(pe::DAMAGED));
        let logged = playback();
        let i = applog::find_entry(&logged, &entry, "playback").unwrap_or_else(|| panic!("{entry:?} in {logged:?}"));
        let head = format!("{junk}: {}\nFFmpeg said:\n", pe::sentence(pe::DAMAGED));
        assert!(logged[i].level == applog::ERROR && logged[i].message.starts_with(&head), "{:?}", logged[i]);
        assert!(logged[i].message.lines().count() > 3, "all of FFmpeg's lines: {:?}", logged[i]);
        // a file that is gone
        let gone = dir.join("gone.flac").to_string_lossy().into_owned();
        let token = e.play(&gone, 0.0, Song::default());
        let (_, events) = pull_until(&mut e, 1000, |ev| ev.iter().any(|x| matches!(x, Event::Failed { .. })));
        assert!(
            events.iter().any(|x| matches!(x, Event::Failed { token: t, message, entry, .. }
                if *t == token && message == pe::sentence(pe::MISSING) && !entry.is_empty())),
            "{events:?}"
        );
        drop(e);
        applog::stop();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
