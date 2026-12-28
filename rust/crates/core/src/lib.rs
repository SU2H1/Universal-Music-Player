//! Universal Music Player (formerly Real-Hi-Res): a music player that also
//! detects fake high-resolution audio files; this crate is its core.
//!
//! The Rust port of the Python package `realhires`.  It decodes audio with
//! FFmpeg and runs the same forensic tests: a spectral test for the brick-wall
//! low-pass left by upsampling or a lossy source, a bit-depth test for padded
//! samples, and a value-grid test for 16-bit masters given a gain change or
//! dither.  Verdicts, reasons, settings and saved results are shared with the
//! Python version.

// The rules compare floats the way the Python version does, NaN included:
// `!(a <= b)` is true for NaN on purpose.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::type_complexity, clippy::needless_range_loop)]

/// The product name (2.0; the quality checker keeps the name Real-Hi-Res).
pub const APP_NAME: &str = "Universal Music Player";
pub const PROJECT_URL: &str = "https://github.com/SU2H1/Universal-Music-Player";

pub mod aacback;
pub mod aacfile;
mod aacsolve;
pub mod aacsource;
mod aactables;
pub mod addonindex;
pub mod addonreach;
pub mod addonremote;
pub mod addons;
pub mod addonscene;
pub mod addonstage;
pub mod addonwindow;
mod ahead;
pub mod analysis;
pub mod applog;
pub mod audioout;
pub mod bitperfect;
pub mod cdburn;
pub mod cdrip;
pub mod coverart;
pub mod convert;
pub mod covers;
pub mod deviceeq;
pub mod discord;
pub mod dither;
pub mod download;
pub mod dsp;
pub mod dspchain;
pub mod embed;
pub mod fidelity;
pub mod eq;
pub mod eta;
pub mod fix;
pub mod genremap;
pub mod genreplace;
pub mod i18n;
pub mod imaging;
pub mod jacket;
pub mod jacketcolour;
pub mod json;
pub mod keepfile;
pub mod layout;
pub mod learn;
pub mod library;
pub mod link;
mod linkport;
pub mod lyrics;
pub mod lyricsqueue;
pub mod moodnet;
pub mod moods;
pub mod musicbrainz;
pub mod musiclib;
pub mod netplay;
pub mod netshare;
pub mod remote;
pub mod connlib;
pub mod paths;
pub mod phoneusb;
pub mod places;
pub mod playerror;
pub mod playerstate;
pub mod playthere;
pub mod profiles;
pub mod playqueue;
pub mod plcover;
pub mod probe;
pub mod replaygain;
pub mod rgscan;
pub mod pyfmt;
pub mod pyunicode;
pub mod rail;
pub mod recommend;
pub mod report;
// 2.62: two artists with the same name kept apart
pub mod samename;
pub mod settings;
pub mod smarttabs;
pub mod smaller;
pub mod songslike;
pub mod stats;
pub mod streaks;
pub mod recap;
pub mod store;
pub mod tagchunks;
pub mod tagedit;
pub mod tagformat;
pub mod taskbar;
pub mod taste;
pub mod textmatch;
pub mod themes;
pub mod transfer;
pub mod trash;
pub mod update;
pub mod upnp;
pub mod scrobble;
// 2.8 (issue #13 item 13): likes, playlists and history travel with the library
pub mod librarydata;
pub mod verdict;
// 2.54: what a music video's address leads to
pub mod videolink;
// Android 1.3.0: the shape of a song for the phone's waveform seek bar
pub mod waveform;
pub mod webinfo;
pub mod wikigenres;
pub mod vsthost;

/// The version of Real-Hi-Res this port corresponds to (also written into
/// saved results).  Kept equal to `realhires.__version__`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Number of jobs to run: 0 = one per CPU core, otherwise clamped to 1..512. On Android, 0 is
/// half the cores and at most 4 (issue #13 item 9: a phone's first library scan, with the
/// Quality Check, moods and loudness after it, left nothing for the screen).
pub fn effective_jobs(jobs: i64) -> usize {
    if jobs <= 0 {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        if cfg!(target_os = "android") {
            (cores / 2).clamp(1, 4)
        } else {
            cores
        }
    } else {
        (jobs as usize).clamp(1, 512)
    }
}

/// The nice value of background work on Android (`background_thread()`): below the app's own
/// threads, which draw the screen and play the music.
#[cfg(target_os = "android")]
const BACKGROUND_NICE: std::os::raw::c_int = 10;

/// Issue #13 item 9 (the user's report of 2026-12-11: "extreme lag when scanning the library for
/// the first time"): on Android the calling thread does background work (reading the library,
/// the Quality Check, moods, loudness, covers) at a lower priority, and so do the threads and
/// FFmpeg programs it starts (Linux gives a new thread or process the nice value of the thread
/// that makes it), so the screen keeps answering the finger. Elsewhere it does nothing.
pub fn background_thread() {
    #[cfg(target_os = "android")]
    {
        extern "C" {
            fn setpriority(which: std::os::raw::c_int, who: std::os::raw::c_uint, prio: std::os::raw::c_int) -> std::os::raw::c_int;
        }
        // PRIO_PROCESS (0) with who 0: on Linux, the nice value of the calling thread only
        unsafe {
            setpriority(0, 0, BACKGROUND_NICE);
        }
    }
}
