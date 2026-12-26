//! When the app may fetch from the internet what it looks up by itself (Android 1.3.0, the
//! user's ask of 2026-12-15: "Add option to download metadata/properties when on WiFi only, etc",
//! then "The latter please" to a choice of three ways): Settings → Library → Download from the
//! internet (`internet_downloads`, `settings::DOWNLOAD_CHOICES`), on a phone.
//!
//! "On Wi-Fi only" holds the lookups back while the network in use is metered (mobile data;
//! `android::unmetered()`, asked at most every `CHECK_EVERY`), "Never" always. What it covers:
//! the artist and album information and photos (`webinfo.rs`: the store still answers, the
//! worker only waits before the internet), song information from MusicBrainz after a library
//! update (`Player::lookup_library()`) and lyrics while scanning (`App::lyrics_after_result()`).
//! What the user starts by hand and the app's updates are not held back. A computer counts as on
//! Wi-Fi.

use realhires::settings::{Settings, DOWNLOAD_CHOICES};

/// How often a phone is asked which network it uses.
#[cfg(target_os = "android")]
const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

/// Whether the app may look things up on the internet by itself now.
pub fn allowed(cfg: &Settings) -> bool {
    match cfg.internet_downloads.as_str() {
        c if c == DOWNLOAD_CHOICES[2] => false,
        c if c == DOWNLOAD_CHOICES[1] => unmetered(),
        _ => true,
    }
}

/// Whether the network in use costs by the byte (mobile data, or a hotspot of another phone).
/// A computer never says so.
pub fn on_mobile_data() -> bool {
    !unmetered()
}

/// Tests: the network in use is metered (mobile data) while this is set.
#[cfg(test)]
pub static TEST_METERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The network in use costs nothing by the byte (Wi-Fi, Ethernet). Unknown counts as not.
fn unmetered() -> bool {
    #[cfg(test)]
    {
        !TEST_METERED.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(all(not(test), target_os = "android"))]
    {
        use std::sync::Mutex;
        use std::time::Instant;
        static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        match *last {
            Some((at, v)) if at.elapsed() < CHECK_EVERY => v,
            _ => {
                let v = crate::android::unmetered().unwrap_or(false);
                *last = Some((Instant::now(), v));
                v
            }
        }
    }
    #[cfg(all(not(test), not(target_os = "android")))]
    {
        true
    }
}
