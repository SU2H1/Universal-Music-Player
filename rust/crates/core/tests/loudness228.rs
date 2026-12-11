//! 2.28 (the user's report of 2026-12-10: "stuck on Measuring loudness: 109 of 7,007 songs"):
//! a program that does not finish is ended after its time (`probe::output_within()`), so one
//! song FFmpeg never finishes cannot hold up the loudness measurement; the time a song may
//! take follows its length (`replaygain::measure_limit()`).

use std::time::{Duration, Instant};

use realhires::probe;
use realhires::replaygain::measure_limit;

#[test]
fn a_program_that_runs_too_long_is_ended() {
    // FFmpeg reading 60 s of sound at its real speed (-re): ended after one second
    let mut cmd = probe::command(probe::tool("ffmpeg"));
    cmd.args(["-v", "error", "-nostdin", "-re", "-f", "lavfi", "-i", "sine=duration=60", "-f", "null", "-"]);
    let t0 = Instant::now();
    let out = probe::output_within(&mut cmd, Duration::from_secs(1)).expect("FFmpeg starts");
    assert!(out.is_none(), "given up");
    assert!(t0.elapsed() < Duration::from_secs(15), "ended at once: {:?}", t0.elapsed());
    // one that finishes in time gives its output and errors, as Command::output() does
    let mut cmd = probe::command(probe::tool("ffmpeg"));
    cmd.args(["-hide_banner", "-nostdin", "-f", "lavfi", "-i", "sine=duration=1", "-af", "volumedetect", "-f", "null", "-"]);
    let out = probe::output_within(&mut cmd, Duration::from_secs(60)).unwrap().expect("finished");
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("max_volume"));
}

#[test]
fn the_time_a_song_may_take_follows_its_length() {
    assert_eq!(measure_limit(240.0), Duration::from_secs(120));
    assert_eq!(measure_limit(3600.0), Duration::from_secs(960));
    assert_eq!(measure_limit(0.0), Duration::from_secs(1800), "length not known");
    assert_eq!(measure_limit(f64::NAN), Duration::from_secs(1800));
}
