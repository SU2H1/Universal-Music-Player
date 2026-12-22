//! A playback error in a sentence (2.6, item 1z of docs/player-spec.md).
//!
//! The port of `realhires/playerror.py`, checked by `rust/tools/gen_playerror_vectors.py`
//! → `tests/python_playerror.json` (`playerror_vectors.rs`).  When a song cannot be
//! played, the LCD shows one short sentence instead of FFmpeg's own last line, the queue
//! goes on with the next song as before, and the whole output goes to the log
//! (`applog`, source "playback"), where a click on the sentence opens its entry.
//!
//! `classify()` is a pure function of whether the file still exists, where it failed
//! (`stage`: `DECODE`, `START` or `STAGE_DEVICE`) and what FFmpeg or the sound output said;
//! FFmpeg's texts are matched by markers, case-insensitively for ASCII letters only, in
//! the order of its rules.

pub const MISSING: &str = "missing";
pub const LOCKED: &str = "locked";
pub const UNSUPPORTED: &str = "unsupported";
pub const DAMAGED: &str = "damaged";
pub const DEVICE: &str = "device";
pub const NO_OUTPUT: &str = "no-output";
pub const FFMPEG: &str = "ffmpeg";
pub const KINDS: [&str; 7] = [MISSING, LOCKED, UNSUPPORTED, DAMAGED, DEVICE, NO_OUTPUT, FFMPEG];

/// The sentence of each kind, in the order of `KINDS`.
pub const SENTENCES: [&str; 7] = [
    "This song could not be played: the file is missing.",
    "This song could not be played: another program has locked the file.",
    "This song could not be played: its format is not supported.",
    "This song could not be played: the file is damaged.",
    "This song could not be played: the sound device refused its format.",
    "This song could not be played: there is no sound output.",
    "This song could not be played: FFmpeg could not read it.",
];

/// The cause alone, in the order of `KINDS`, which the LCD shows when the whole sentence
/// does not fit (the song's title stands above it, and the tooltip holds the sentence).
pub const CAUSES: [&str; 7] = [
    "The file is missing.",
    "Another program has locked the file.",
    "Its format is not supported.",
    "The file is damaged.",
    "The sound device refused its format.",
    "There is no sound output.",
    "FFmpeg could not read it.",
];

/// FFmpeg or ffprobe read the file and gave no audio.
pub const DECODE: &str = "decode";
/// FFmpeg itself could not be run.
pub const START: &str = "start";
/// The sound output could not be opened for the song.
pub const STAGE_DEVICE: &str = "device";
pub const STAGES: [&str; 3] = [DECODE, START, STAGE_DEVICE];

pub const MISSING_MARKERS: [&str; 4] =
    ["no such file or directory", "cannot find the file", "cannot find the path", "does not exist"];
pub const LOCKED_MARKERS: [&str; 6] = [
    "permission denied",
    "access is denied",
    "being used by another process",
    "sharing violation",
    "resource busy",
    "operation not permitted",
];
/// FFmpeg 8's FLAC decoder with frame threads says "patches welcome" when its parser glued
/// two frames together, which damage does.
pub const DAMAGED_FIRST: [&str; 1] = ["frame threads need one flac frame per packet"];
pub const UNSUPPORTED_MARKERS: [&str; 13] = [
    "matches no streams",
    "does not contain any stream",
    "has no audio",
    "decoder (codec",
    "unknown decoder",
    "decoder not found",
    "no decoder",
    "unsupported",
    "not supported",
    "patches welcome",
    "not implemented",
    "unknown codec",
    "unknown format",
];
pub const DAMAGED_MARKERS: [&str; 20] = [
    "invalid data found when processing input",
    "decode_frame() failed",
    "decode error rate",
    "decoding error",
    "error while decoding",
    "invalid residual",
    "invalid sync code",
    "invalid frame",
    "header missing",
    "corrupt",
    "overread",
    "crc mismatch",
    "cannot determine format of input",
    "error during demuxing",
    "failed to find two consecutive",
    "failed to read frame size",
    "moov atom not found",
    "truncated",
    "could not find codec parameters",
    "end of file",
];
pub const NO_OUTPUT_MARKERS: [&str; 4] =
    ["no audio output device", "miniaudio package", "has no output device", "no output device"];

fn has(text: &str, markers: &[&str]) -> bool {
    markers.iter().any(|m| text.contains(m))
}

/// The kind of failure (one of `KINDS`).  `text`: what FFmpeg or the sound output said;
/// `exists`: whether the song's file is still there; `stage`: one of `STAGES`.
pub fn classify(text: &str, exists: bool, stage: &str) -> &'static str {
    if !exists {
        return MISSING;
    }
    let low = text.to_ascii_lowercase();
    if stage == START {
        return FFMPEG;
    }
    if stage == STAGE_DEVICE {
        return if has(&low, &NO_OUTPUT_MARKERS) { NO_OUTPUT } else { DEVICE };
    }
    if has(&low, &MISSING_MARKERS) {
        MISSING
    } else if has(&low, &LOCKED_MARKERS) {
        LOCKED
    } else if has(&low, &DAMAGED_FIRST) {
        DAMAGED
    } else if has(&low, &UNSUPPORTED_MARKERS) {
        UNSUPPORTED
    } else if has(&low, &DAMAGED_MARKERS) {
        DAMAGED
    } else {
        FFMPEG
    }
}

/// The sentence the LCD shows (English; the apps translate it with `tr_text()`).
pub fn sentence(kind: &str) -> &'static str {
    KINDS.iter().position(|k| *k == kind).map(|i| SENTENCES[i]).unwrap_or(SENTENCES[6])
}

/// The cause alone ("The file is damaged."), for an LCD too narrow for `sentence()`.
pub fn cause(kind: &str) -> &'static str {
    KINDS.iter().position(|k| *k == kind).map(|i| CAUSES[i]).unwrap_or(CAUSES[6])
}

/// 2.13 (item 10): a song of another computer on the network that did not come.
pub const NETWORK_SENTENCE: &str = "This song could not be played: the other device did not send it (it may be off or no longer sharing).";
pub const NETWORK_CAUSE: &str = "The other device did not send it.";

/// 2.13 (item 10, batch 2): a song the network player it was sent to did not take or play.
pub const PLAYER_SENTENCE: &str = "This song could not be played: the network player did not take it.";
pub const PLAYER_CAUSE: &str = "The network player did not take it.";

/// 2.38.2: a song that ended before its end, said while the next one plays: its file, a file
/// that is gone (its drive was taken out), and a song of another computer.
pub const CUT_SENTENCE: &str = "The last song ended early: its file is damaged or cut off.";
pub const CUT_GONE_SENTENCE: &str = "The last song ended early: its file can no longer be read.";
pub const CUT_NETWORK_SENTENCE: &str = "The last song ended early: the other device stopped sending it.";
pub const CUTS: [&str; 3] = [CUT_SENTENCE, CUT_GONE_SENTENCE, CUT_NETWORK_SENTENCE];
/// All three for an LCD too narrow for them.
pub const CUT_CAUSE: &str = "The last song ended early.";

/// The most a song may end before the length its file gives, in seconds: encoders and
/// decoders do not agree to the last frame.
const CUT_SECONDS: f64 = 2.0;

/// Whether a song that was decoded up to `at` seconds of its `length` (0: not known) ended
/// before its end.  `ok`: FFmpeg ended without an error, which it nearly always does there, so
/// the length decides.  A lossy file's length may be an estimate (an MP3 without a Xing
/// header), so for one FFmpeg must have complained (`errors`) too.  `effects`: sound effects
/// may have changed the length, so it says nothing.
pub fn cut_short(at: f64, length: f64, lossy: bool, ok: bool, errors: &str, effects: bool) -> bool {
    if length > 0.0 && at + CUT_SECONDS >= length {
        return false;
    }
    !ok || (length > 0.0 && !effects && (!lossy || !errors.trim().is_empty()))
}

/// Whether a failure of a song of another computer is the other device's (it did not
/// answer or refused), rather than the song's own (`kind` from `classify()`).
pub fn is_network_failure(kind: &str) -> bool {
    kind == MISSING || kind == FFMPEG
}

/// The cause of a message that is one of the sentences; any other message as it is.
pub fn cause_of(message: &str) -> &str {
    if message == NETWORK_SENTENCE {
        return NETWORK_CAUSE;
    }
    if message == PLAYER_SENTENCE {
        return PLAYER_CAUSE;
    }
    if CUTS.contains(&message) {
        return CUT_CAUSE;
    }
    SENTENCES.iter().position(|s| *s == message).map(|i| CAUSES[i]).unwrap_or(message)
}

/// The label of the output in the log entry.
pub fn said(stage: &str) -> &'static str {
    match stage {
        START => "FFmpeg could not be started:",
        STAGE_DEVICE => "The sound output said:",
        _ => "FFmpeg said:",
    }
}

/// The text of the log entry: the file and the sentence, then the whole output.
pub fn log_text(path: &str, kind: &str, output: &str, stage: &str) -> String {
    let head = format!("{path}: {}", sentence(kind));
    let output = output.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n'));
    if output.is_empty() {
        head
    } else {
        format!("{head}\n{}\n{output}", said(stage))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_that_end_before_their_end_2382() {
        let cut = |at, length, lossy, ok, said| cut_short(at, length, lossy, ok, said, false);
        assert!(cut(100.0, 200.0, false, true, ""), "a FLAC file cut off at a frame: FFmpeg says nothing");
        assert!(cut(100.0, 200.0, true, true, "Header missing") && !cut(100.0, 200.0, true, true, " \n"), "an MP3's length may be an estimate");
        assert!(cut(150.0, 200.0, true, false, "") && cut(5.0, 0.0, true, false, ""), "FFmpeg gave up");
        assert!(!cut(198.5, 200.0, false, true, "invalid residual") && !cut(200.4, 200.0, false, false, "x"), "to its end");
        assert!(!cut(100.0, 0.0, false, true, "invalid residual"), "a length nobody knows");
        assert!(!cut_short(100.0, 200.0, false, true, "", true), "played faster by an effect");
        assert!(cut_short(100.0, 200.0, false, false, "", true));
        assert!(CUTS.iter().all(|s| cause_of(s) == CUT_CAUSE));
    }

    #[test]
    fn the_users_ffmpeg_8_line_alone_names_no_cause() {
        let text = "[aost#0:0/pcm_f32le @ 000002d18ef69d40] Task finished with error: Invalid argument";
        assert_eq!(classify(text, true, DECODE), FFMPEG);
        assert_eq!(classify(text, false, DECODE), MISSING);
        assert_eq!(sentence("nonsense"), SENTENCES[6]);
        assert_eq!(log_text("/a.flac", DAMAGED, "  \n", DECODE), "/a.flac: This song could not be played: the file is damaged.");
    }
}
