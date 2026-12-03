"""A playback error in a sentence (2.6, item 1z of docs/player-spec.md).

When a song cannot be played, the LCD shows one short sentence instead of FFmpeg's own
last line ("[aost#0:0/pcm_f32le @ 000002d18ef69d40] Task finished with error: Invalid
argument" told the user nothing), the queue goes on with the next song as before, and
the whole output goes to the log (`applog`, source "playback"), where a click on the
sentence opens its entry.

`classify()` is a pure function of what went wrong: whether the file still exists, where
it failed (`stage`) and what FFmpeg (or the sound output) said.  The Rust port
(`rust/crates/core/src/playerror.rs`) gives the same answers, checked by
`rust/tools/gen_playerror_vectors.py` -> `python_playerror.json`.

The stages:

* `DECODE`: FFmpeg or ffprobe read the file and gave no audio (its output is the text);
* `START`: FFmpeg itself could not be run (always `FFMPEG`: the file is not to blame);
* `DEVICE`: the sound output could not be opened for the song (`NO_OUTPUT` when there
  is none at all, else `DEVICE`).

FFmpeg's texts are matched by markers, case-insensitively for ASCII letters only (so
both versions agree on every text), in the order of `classify()`'s rules.  What FFmpeg
8 prints when nothing was decoded ("Could not open encoder before EOF", "Task finished
with error: Invalid argument", "Nothing was written into output file") names no cause,
so it is no marker: such a failure is `FFMPEG` unless an earlier line says more.
"""

from __future__ import annotations

from typing import Dict, Tuple

# the kinds of failure, each with its sentence
MISSING = "missing"
LOCKED = "locked"
UNSUPPORTED = "unsupported"
DAMAGED = "damaged"
DEVICE = "device"
NO_OUTPUT = "no-output"
FFMPEG = "ffmpeg"
KINDS = (MISSING, LOCKED, UNSUPPORTED, DAMAGED, DEVICE, NO_OUTPUT, FFMPEG)

SENTENCES: Dict[str, str] = {
    MISSING: "This song could not be played: the file is missing.",
    LOCKED: "This song could not be played: another program has locked the file.",
    UNSUPPORTED: "This song could not be played: its format is not supported.",
    DAMAGED: "This song could not be played: the file is damaged.",
    DEVICE: "This song could not be played: the sound device refused its format.",
    NO_OUTPUT: "This song could not be played: there is no sound output.",
    FFMPEG: "This song could not be played: FFmpeg could not read it.",
}

# the cause alone, which the LCD shows when the whole sentence does not fit (the song's
# title stands above it, and the tooltip holds the sentence)
CAUSES: Dict[str, str] = {
    MISSING: "The file is missing.",
    LOCKED: "Another program has locked the file.",
    UNSUPPORTED: "Its format is not supported.",
    DAMAGED: "The file is damaged.",
    DEVICE: "The sound device refused its format.",
    NO_OUTPUT: "There is no sound output.",
    FFMPEG: "FFmpeg could not read it.",
}

# where it failed
DECODE = "decode"
START = "start"
STAGE_DEVICE = "device"
STAGES = (DECODE, START, STAGE_DEVICE)

# the label of the output in the log entry, by stage
SAID: Dict[str, str] = {DECODE: "FFmpeg said:", START: "FFmpeg could not be started:",
                        STAGE_DEVICE: "The sound output said:"}

# markers (lower case), checked in this order
MISSING_MARKERS: Tuple[str, ...] = (
    "no such file or directory", "cannot find the file", "cannot find the path", "does not exist",
)
LOCKED_MARKERS: Tuple[str, ...] = (
    "permission denied", "access is denied", "being used by another process", "sharing violation",
    "resource busy", "operation not permitted",
)
# FFmpeg's FLAC decoder with frame threads (FFmpeg 8) says "Not yet implemented in FFmpeg,
# patches welcome" when its parser glued two frames together, which damage does
DAMAGED_FIRST: Tuple[str, ...] = ("frame threads need one flac frame per packet",)
UNSUPPORTED_MARKERS: Tuple[str, ...] = (
    "matches no streams", "does not contain any stream", "has no audio", "decoder (codec", "unknown decoder",
    "decoder not found", "no decoder", "unsupported", "not supported", "patches welcome", "not implemented",
    "unknown codec", "unknown format",
)
DAMAGED_MARKERS: Tuple[str, ...] = (
    "invalid data found when processing input", "decode_frame() failed", "decode error rate", "decoding error",
    "error while decoding", "invalid residual", "invalid sync code", "invalid frame", "header missing", "corrupt",
    "overread", "crc mismatch", "cannot determine format of input", "error during demuxing",
    "failed to find two consecutive", "failed to read frame size", "moov atom not found", "truncated",
    "could not find codec parameters", "end of file",
)
NO_OUTPUT_MARKERS: Tuple[str, ...] = (
    "no audio output device", "miniaudio package", "has no output device", "no output device",
)


def _lower(text: str) -> str:
    """ASCII letters in lower case, every other character as it is (as Rust's
    `to_ascii_lowercase()`)."""
    return "".join(chr(ord(c) + 32) if "A" <= c <= "Z" else c for c in text)


def _has(text: str, markers: Tuple[str, ...]) -> bool:
    return any(m in text for m in markers)


def classify(text: str, exists: bool = True, stage: str = DECODE) -> str:
    """The kind of failure (one of `KINDS`).  `text`: what FFmpeg or the sound output
    said; `exists`: whether the song's file is still there; `stage`: one of `STAGES`."""
    if not exists:
        return MISSING
    low = _lower(text)
    if stage == START:
        return FFMPEG
    if stage == STAGE_DEVICE:
        return NO_OUTPUT if _has(low, NO_OUTPUT_MARKERS) else DEVICE
    if _has(low, MISSING_MARKERS):
        return MISSING
    if _has(low, LOCKED_MARKERS):
        return LOCKED
    if _has(low, DAMAGED_FIRST):
        return DAMAGED
    if _has(low, UNSUPPORTED_MARKERS):
        return UNSUPPORTED
    if _has(low, DAMAGED_MARKERS):
        return DAMAGED
    return FFMPEG


def sentence(kind: str) -> str:
    """The sentence the LCD shows (English; the apps translate it with `tr_text()`)."""
    return SENTENCES.get(kind, SENTENCES[FFMPEG])


def cause(kind: str) -> str:
    """The cause alone ("The file is damaged."), for an LCD too narrow for `sentence()`."""
    return CAUSES.get(kind, CAUSES[FFMPEG])


def cause_of(message: str) -> str:
    """The cause of a message that is one of the sentences; any other message as it is."""
    kind = next((k for k, v in SENTENCES.items() if v == message), None)
    return cause(kind) if kind is not None else message


def log_text(path: str, kind: str, output: str, stage: str = DECODE) -> str:
    """The text of the log entry: the file and the sentence, then the whole output."""
    head = f"{path}: {sentence(kind)}"
    output = output.strip(" \t\r\n")
    if not output:
        return head
    return f"{head}\n{SAID.get(stage, SAID[DECODE])}\n{output}"


__all__ = ["KINDS", "SENTENCES", "CAUSES", "STAGES", "MISSING", "LOCKED", "UNSUPPORTED", "DAMAGED", "DEVICE", "NO_OUTPUT",
           "FFMPEG", "DECODE", "START", "STAGE_DEVICE", "classify", "sentence", "cause", "cause_of", "log_text"]
