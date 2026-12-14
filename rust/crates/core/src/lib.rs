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

pub mod addonindex;
pub mod addons;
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
pub mod dither;
pub mod dsp;
pub mod dspchain;
pub mod embed;
pub mod fidelity;
pub mod eq;
pub mod eta;
pub mod fix;
pub mod genremap;
pub mod i18n;
pub mod imaging;
pub mod jacket;
pub mod jacketcolour;
pub mod json;
pub mod layout;
pub mod library;
pub mod lyrics;
pub mod lyricsqueue;
pub mod moods;
pub mod musicbrainz;
pub mod musiclib;
pub mod netplay;
pub mod netshare;
pub mod remote;
pub mod connlib;
pub mod paths;
pub mod places;
pub mod playerror;
pub mod playerstate;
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
pub mod settings;
pub mod smarttabs;
pub mod stats;
pub mod streaks;
pub mod recap;
pub mod store;
pub mod tagedit;
pub mod tagformat;
pub mod taskbar;
pub mod textmatch;
pub mod themes;
pub mod trash;
pub mod update;
pub mod upnp;
pub mod scrobble;
// 2.8 (issue #13 item 13): likes, playlists and history travel with the library
pub mod librarydata;
pub mod verdict;
pub mod webinfo;
pub mod vsthost;

/// The version of Real-Hi-Res this port corresponds to (also written into
/// saved results).  Kept equal to `realhires.__version__`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Number of jobs to run: 0 = one per CPU core, otherwise clamped to 1..512.
pub fn effective_jobs(jobs: i64) -> usize {
    if jobs <= 0 {
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
    } else {
        (jobs as usize).clamp(1, 512)
    }
}
