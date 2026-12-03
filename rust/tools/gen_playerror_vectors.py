#!/usr/bin/env python3
"""Write rust/crates/core/tests/python_playerror.json: the Python answers of
realhires/playerror.py (2.6, item 1z: a playback error in a sentence) for the Rust port to
match (playerror_vectors.rs): the kinds, sentences, stages and markers, `classify()` for
what FFmpeg 6.1 and FFmpeg 8 (BtbN master) printed for files that gave no audio, for texts
of Windows and of the sound outputs, and for edge cases, and `log_text()`.

Run it after changing realhires/playerror.py (tests/test_playback_errors_26.py checks that
the file is current; it passes another output path).
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)

from realhires import playerror as pe  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "rust", "crates", "core", "tests", "python_playerror.json")

# What FFmpeg printed (`-v error`, the engines' commands) for files that gave no audio.
FFMPEG8_NOTHING_DECODED = (
    "[af#0:0 @ 0x559ae23fad40] Cannot determine format of input 0:0 after EOF\n"
    "[af#0:0 @ 0x559ae23fad40] Task finished with error: Invalid data found when processing input\n"
    "[af#0:0 @ 0x559ae23fad40] Terminating thread with error: Invalid data found when processing input\n"
    "[aost#0:0/pcm_f32le @ 0x559ae23fa580] [enc:pcm_f32le @ 0x559ae23fab00] Could not open encoder before EOF\n"
    "[aost#0:0/pcm_f32le @ 0x559ae23fa580] Task finished with error: Invalid argument\n"
    "[aost#0:0/pcm_f32le @ 0x559ae23fa580] Terminating thread with error: Invalid argument\n"
    "[out#0/f32le @ 0x559ae23f9980] Nothing was written into output file, because at least one of its streams "
    "received no packets.")
FFMPEG6_NOTHING_DECODED = (
    "Cannot determine format of input stream 0:0 after EOF\nError marking filters as finished\n"
    "Error while filtering: Invalid data found when processing input\n"
    "[out#0/f32le @ 0x55c29c1edb80] Nothing was written into output file, because at least one of its streams "
    "received no packets.")
FFMPEG8_BAD_FRAMES = (
    "[flac @ 0x563bf97bc3c0] invalid residual\n[flac @ 0x563bf97bc3c0] decode_frame() failed\n"
    "[aist#0:0/flac @ 0x563bf97bbac0] [dec:flac @ 0x563bf97bf080] Decoding error: Invalid data found when processing "
    "input\n[aist#0:0/flac @ 0x563bf97bbac0] [dec:flac @ 0x563bf97bf080] Decode error rate 1 exceeds maximum 0.666667\n"
    "[aist#0:0/flac @ 0x563bf97bbac0] [dec:flac @ 0x563bf97bf080] Task finished with error: Error number -1145393733 "
    "occurred")
FFMPEG8_GLUED = (
    "[flac @ 0x55b291137740] frame threads need one FLAC frame per packet\n"
    "[aist#0:0/flac @ 0x55b29110aac0] [dec:flac @ 0x55b291112c40] Decoding error: Not yet implemented in FFmpeg, "
    "patches welcome")
NO_AUDIO = ("Stream map '0:a:0' matches no streams.\nTo ignore this, add a trailing '?' to the map.\n"
            "Failed to set value '0:a:0' for option 'map': Invalid argument\nError parsing options for output file "
            "pipe:1.\nError opening output files: Invalid argument")
NOT_RECOGNISED = ("[in#0 @ 0x55d861e8a580] Failed to find two consecutive MPEG audio frames.\n"
                  "[in#0 @ 0x55d861e8a280] Error opening input: Invalid data found when processing input\n"
                  "Error opening input file text.mp3.\nError opening input files: Invalid data found when processing "
                  "input")
FFMPEG6_NOT_RECOGNISED = ("[mp3 @ 0x55ea0d4cafc0] Failed to read frame size: Could not seek to 1041.\n"
                          "[in#0 @ 0x55ea0d4caec0] Error opening input: Invalid argument\nError opening input file "
                          "text.mp3.\nError opening input files: Invalid argument")
MISSING = ("[in#0 @ 0x55efcd3b4280] Error opening input: No such file or directory\nError opening input file "
           "nope.flac.\nError opening input files: No such file or directory")
WINDOWS_LOCKED = ("[in#0 @ 000001e7c1a2b3c0] Error opening input: Permission denied\nError opening input file "
                  "C:\\Music\\a.flac.\nError opening input files: Permission denied")
NO_DECODER = ("[aist#0:0/dsd_lsbf @ 0x1] Decoder (codec dsd_lsbf) not found for input stream #0:0\n"
              "Error while opening decoder for input stream #0:0 : Invalid argument")
USERS_LINE = "[aost#0:0/pcm_f32le @ 000002d18ef69d40] Task finished with error: Invalid argument"

DECODE_TEXTS = [
    FFMPEG8_NOTHING_DECODED, FFMPEG6_NOTHING_DECODED, FFMPEG8_BAD_FRAMES, FFMPEG8_GLUED, NO_AUDIO, NOT_RECOGNISED,
    FFMPEG6_NOT_RECOGNISED, MISSING, WINDOWS_LOCKED, NO_DECODER, USERS_LINE, "",
    "The file a.flac does not exist any more.", "The file a.flac has no audio that can be played.",
    "The file a.flac could not be read: Invalid data found when processing input.",
    "The process cannot access the file because it is being used by another process.",
    "Error opening input: Sharing violation", "Error opening input: The system cannot find the path specified.",
    "Error opening input: Device or resource busy", "Error opening input: Input/output error",
    "[mov,mp4,m4a,3gp,3g2,mj2 @ 0x1] moov atom not found", "[mp3float @ 0x1] Header missing",
    "Unknown decoder 'x'", "Unsupported codec with id 0 for input stream 0", "[flac] invalid sync code",
    "DAMAGED FILE: CORRUPT", "PERMISSION DENIED", "permiſsion denied", "\u212a\u212a unknown format",
    "Error opening input: End of file", "Could not find codec parameters for stream 0", "ファイルが壊れています",
]
DEVICE_TEXTS = [
    "No audio output device was found.", "Sound output needs the miniaudio package, which is not installed "
    "(pip install miniaudio).", "CoreAudio has no output device 'USB DAC'",
    "No sound output device could be opened (Device busy).", "The audio output could not be opened: "
    "The requested stream configuration is not supported by the device.", "The audio output could not start: x.",
    "", "No such file or directory",
]
START_TEXTS = ["FFmpeg could not be started: No such file or directory (os error 2).",
               "FFmpeg could not be started: [Errno 13] Permission denied: '/x/ffmpeg'.", ""]

classify = []
for stage, texts in ((pe.DECODE, DECODE_TEXTS), (pe.STAGE_DEVICE, DEVICE_TEXTS), (pe.START, START_TEXTS),
                     ("other", DECODE_TEXTS[:4])):
    for text in texts:
        for exists in (True, False):
            classify.append({"text": text, "exists": exists, "stage": stage, "kind": pe.classify(text, exists, stage)})

logs = []
for path, kind, output, stage in [
    ("/music/a.flac", pe.DAMAGED, FFMPEG8_NOTHING_DECODED, pe.DECODE),
    ("C:\\Music\\1. That Old Feeling.flac", pe.FFMPEG, USERS_LINE + "\n\n", pe.DECODE),
    ("/music/b.flac", pe.MISSING, "", pe.DECODE),
    ("/music/c.flac", pe.DEVICE, "The audio output could not be opened: x.", pe.STAGE_DEVICE),
    ("/music/d.flac", pe.FFMPEG, "No such file or directory (os error 2)", pe.START),
    ("/music/e.flac", "nonsense", " \t\r\n", "nonsense"),
    ("/music/f.flac", pe.LOCKED, "\n  two\nlines  \n", "nonsense"),
]:
    logs.append({"path": path, "kind": kind, "output": output, "stage": stage,
                 "out": pe.log_text(path, kind, output, stage)})

data = {
    "kinds": list(pe.KINDS),
    "sentences": [pe.SENTENCES[k] for k in pe.KINDS],
    "stages": list(pe.STAGES),
    "markers": {"missing": list(pe.MISSING_MARKERS), "locked": list(pe.LOCKED_MARKERS),
                "damaged_first": list(pe.DAMAGED_FIRST), "unsupported": list(pe.UNSUPPORTED_MARKERS),
                "damaged": list(pe.DAMAGED_MARKERS), "no_output": list(pe.NO_OUTPUT_MARKERS)},
    "causes": [pe.CAUSES[k] for k in pe.KINDS],
    "sentence": [{"kind": k, "out": pe.sentence(k), "cause": pe.cause(k)} for k in pe.KINDS + ("", "nonsense")],
    "cause_of": [{"message": m, "out": pe.cause_of(m)} for m in list(pe.SENTENCES.values())
                 + ["The audio output failed: x.", "", "This song could not be played: the file is damaged"]],
    "classify": classify,
    "log_text": logs,
}
with open(OUT, "w", encoding="utf-8") as f:
    json.dump(data, f, ensure_ascii=False, indent=1)
    f.write("\n")
print(f"wrote {OUT}")
