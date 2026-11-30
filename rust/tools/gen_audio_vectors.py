#!/usr/bin/env python3
"""Write the Python answers of the 2.5 audio core modules for the Rust port to match
(rust/crates/core/tests/audio25_vectors.rs):

* python_replaygain.json: realhires/replaygain.py (tags, measurements, the gain, the texts)
* python_dither.json:     realhires/dither.py (the generator, TPDF and noise shaping)
* python_audioout.json:   realhires/audioout.py (resampling, the output format, the texts)

Run it after changing one of those modules (tests/test_audio_25.py checks that the files
are current; it passes another output folder).  FFmpeg is not involved.
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)

import numpy as np  # noqa: E402

from realhires import audioout, dither, replaygain as rg  # noqa: E402
from realhires import bitperfect as bp  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "rust", "crates", "core", "tests")


def write(name: str, data) -> None:
    with open(os.path.join(OUT, name), "w", encoding="utf-8", newline="\n") as fh:
        json.dump(data, fh, ensure_ascii=False, indent=1, sort_keys=True)
        fh.write("\n")


# ------------------------------------------------------------------ replaygain ---
def tag_json(t: rg.TagGain) -> list:
    return [t.track_gain, t.track_peak, t.album_gain, t.album_peak]


def measured_json(m):
    return None if m is None else {"lufs": m.lufs, "peak_db": m.peak_db, "duration": m.duration}


def applied_json(a):
    if a is None:
        return None
    return {"gain_db": a.gain_db, "kind": a.kind, "source": a.source, "preamp_db": a.preamp_db,
            "lowered_from": a.lowered_from, "fallback": a.fallback}


NUMBERS = ["-6.48 dB", "+3.20dB", "-6.48", " 2.5 DB ", "−7.1 dB", ".5", "5.", "+.25 dB", "", "dB", "abc", "1e3", "nan",
           "inf", "1_000", "--1", "1.2.3", "0.988", "1.0", "0", "-1", "250", "100", "100.1", "-100", "-100.01", "0.0",
           "1,5", "12345678901234567890123456", "+", "-", ".", "−", "3 dB dB", "6 d b", "٣"]
R128 = ["-1280", "0", "256", "+512", " -300 ", "12.5", "x", "", "1234567", "-0", "−256", "999999", "-999999"]
TAG_SETS = [
    ({"REPLAYGAIN_TRACK_GAIN": "-6.48 dB", "REPLAYGAIN_TRACK_PEAK": "0.988553", "REPLAYGAIN_ALBUM_GAIN": "-5.10 dB",
      "REPLAYGAIN_ALBUM_PEAK": "1.000000", "TITLE": "x"}, {}),
    ({"replaygain_track_gain": "+2.31 dB", "replaygain_track_peak": "0.5"}, {}),
    ({"ReplayGain_Track_Gain": "-3.00 dB"}, {"REPLAYGAIN_ALBUM_GAIN": "-2.00 dB", "REPLAYGAIN_TRACK_GAIN": "9 dB"}),
    ({}, {"R128_TRACK_GAIN": "-1280", "R128_ALBUM_GAIN": "256"}),
    ({"R128_TRACK_GAIN": "-512", "REPLAYGAIN_TRACK_GAIN": "-1.00 dB"}, {}),
    ({"REPLAYGAIN_TRACK_GAIN": "loud", "R128_TRACK_GAIN": "512"}, {"REPLAYGAIN_TRACK_GAIN": "-4 dB"}),
    ({"REPLAYGAIN_TRACK_PEAK": "0", "REPLAYGAIN_ALBUM_PEAK": "-1"}, {}),
    ({"replaygain_track_gain": "-1 dB", "REPLAYGAIN_TRACK_GAIN": "-2 dB", "Replaygain_Track_Gain": "-3 dB"}, {}),
    ({}, {}),
    ({"REPLAYGAIN_ALBUM_GAIN": "-7.5 dB", "REPLAYGAIN_ALBUM_PEAK": "0.9"}, {}),
]
PROBES = [
    '{"streams": [{"tags": {"R128_TRACK_GAIN": "-900"}}], "format": {"tags": {"title": "Song", '
    '"REPLAYGAIN_ALBUM_GAIN": "-4.20 dB"}}}',
    '{"streams": [], "format": {}}', '{"streams": [{}], "format": {"tags": {"replaygain_track_gain": "1.5 dB"}}}',
    'not json', '[1, 2]', '{"streams": "x", "format": {"tags": []}}', '{}',
    '{"format": {"tags": {"REPLAYGAIN_TRACK_GAIN": "-8.00 dB", "REPLAYGAIN_TRACK_PEAK": "1.023"}}}',
]
ALBUMS = [
    [(-10.0, -0.5, 200.0), (-14.0, -1.2, 100.0), (-20.0, None, 300.0)],
    [(-9.3, -0.1, 0.0), (-12.7, 0.3, 0.0)],
    [(-70.0, None, 100.0), (-33.8, -33.1, 4.9)],
    [(-70.0, -80.0, 10.0)], [],
    [(-16.5, None, 251.3), (-18.2, None, 0.0), (-12.0, None, 187.9)],
    [(-23.0, -3.0, 600.0)],
]


def known(tags=None, measured=None, album=None) -> rg.Known:
    return rg.Known(rg.TagGain(*tags) if tags else rg.TagGain(), rg.Measured(*measured) if measured else None,
                    rg.Measured(*album) if album else None)


KNOWN = [
    ((-6.48, 0.988553, -5.10, 1.0), None, None),
    ((2.31, 0.5, None, None), None, None),
    ((6.0, 0.9, 4.0, 0.95), None, None),
    ((None, None, -7.5, 0.9), None, None),
    ((3.0, None, None, None), (-10.0, -1.0, 100.0), (-11.0, -0.5, 400.0)),
    (None, (-23.8, -6.1, 201.0), (-21.4, -2.3, 2400.0)),
    (None, (-9.9, 0.4, 180.0), None),
    (None, None, (-12.0, -0.2, 900.0)),
    (None, (-70.0, None, 3.0), None),
    (None, (-41.5, -30.2, 60.0), (-38.0, -24.0, 120.0)),
    (None, (-18.0, -1.0, 60.0), (-18.0, -1.0, 60.0)),
    (None, None, None),
    ((-80.0, 1.0, 90.0, 0.001), None, None),
    ((0.0, 1.0, 0.004, 1.0), None, None),
    ((5.4799999, 0.5321, 5.48, 0.5321), None, None),
]
SETTINGS = [("Track", 0.0, True), ("Album", 0.0, True), ("Track", 3.0, True), ("Album", -4.5, True),
            ("Track", 12.0, False), ("Album", 20.0, False), ("Off", 0.0, True), ("Other", 0.0, True),
            ("Track", float("nan"), True)]

choose = []
for k in KNOWN:
    for mode, pre, prevent in SETTINGS:
        a = rg.choose(mode, known(*k), pre, prevent)
        choose.append({"tags": list(k[0]) if k[0] else None, "measured": list(k[1]) if k[1] else None,
                       "album": list(k[2]) if k[2] else None, "mode": mode,
                       "preamp": None if pre != pre else pre, "prevent": prevent, "out": applied_json(a),
                       "filter": rg.volume_filter(a), "changes": rg.changes(a), "row": rg.row_text(mode, a),
                       "idle": rg.row_text(mode, a, False)})

HELPS = [
    "Filter ebur128\n  EBU R128 scanner.\nebur128 AVOptions:\n   video  <boolean> ..FV.... set video output\n"
    "   framelog  <int> ..FVA...... force frame logging level\n     quiet  -8  ..FVA...... logging disabled\n"
    "     info   32  ..FVA......\n     verbose 40 ..FVA......\n   peak  <flags> ..F.A...... set peak mode\n"
    "     none   ..F.A......\n     sample ..F.A......\n     true   ..F.A...... enable true-peak mode\n",
    "Filter ebur128\nebur128 AVOptions:\n  video <int> ..FV..\n  framelog <int> ..FVA.\n     info 32\n     verbose 40\n"
    "  peak <flags> ..F.A.\n     none\n     sample\n     true\n",
    "Filter ebur128\nebur128 AVOptions:\n  video <int>\n  meter <int>\n  framelog <int>\n     info\n     verbose\n",
    "Unknown filter 'ebur128'.\n", "",
]
LOGS = [
    "[Parsed_ebur128_0 @ 0x55] Summary:\n\n  Integrated loudness:\n    I:         -33.8 LUFS\n    Threshold: -43.8 LUFS\n\n"
    "  Loudness range:\n    LRA:         0.0 LU\n    Threshold: -53.8 LUFS\n    LRA low:   -33.8 LUFS\n"
    "    LRA high:  -33.8 LUFS\n\n  True peak:\n    Peak:      -33.1 dBFS\n",
    "Input #0, flac\n  Metadata:\n    I: -1.0 LUFS\n[Parsed_ebur128_0 @ 0x1] Summary:\r\n\r\n  Integrated loudness:\r\n"
    "    I:          -9.4 LUFS\r\n    Threshold: -19.9 LUFS\r\n\r\n  True peak:\r\n    Peak:        0.7 dBFS\r\n",
    "[Parsed_ebur128_1 @ 0x1] Summary:\n  Integrated loudness:\n    I:         -70.0 LUFS\n    Threshold:   0.0 LUFS\n"
    "  Sample peak:\n    Peak:       -inf dBFS\n",
    "[Parsed_ebur128_0 @ 0x1] Summary:\n  Integrated loudness:\n    I:         -inf LUFS\n",
    "[Parsed_ebur128_0 @ 0x1] Summary:\n  Integrated loudness:\n    I:         -14.2 LUFS\n    Threshold: -24.4 LUFS\n"
    "[Parsed_volumedetect_1 @ 0x2] n_samples: 882000\n[Parsed_volumedetect_1 @ 0x2] mean_volume: -17.5 dB\n"
    "[Parsed_volumedetect_1 @ 0x2] max_volume: -0.3 dB\n[Parsed_volumedetect_1 @ 0x2] histogram_0db: 12\n",
    "[Parsed_ebur128_0 @ 0x1] Summary:\n  I: -20.0 LUFS\n[Parsed_ebur128_0 @ 0x1] Summary:\n  Integrated loudness:\n"
    "    I:         -12.5 LUFS\n  True peak:\n    Peak:       -1.5 dBFS\n    Peak:       -9.9 dBFS\n",
    "x.flac: No such file or directory\n", "", "Summary:\n  nothing here\n",
    "[Parsed_ebur128_0 @ 0x1] Summary:\n  Integrated loudness:\n    I:         -75.3 LUFS\n  True peak:\n"
    "    Peak:       nan dBFS\n",
]
meters = [rg.meter_of_help(h) for h in HELPS]
write("python_replaygain.json", {
    "numbers": [[t, rg.parse_gain(t), rg.parse_peak(t), rg.parse_number(t)] for t in NUMBERS],
    "r128": [[t, rg.parse_r128(t)] for t in R128],
    "tags": [{"tags": a, "stream": b, "out": tag_json(rg.from_tags(a, b))} for a, b in TAG_SETS],
    "probes": [[p, tag_json(rg.tags_of_probe(p))] for p in PROBES],
    "albums": [{"songs": [list(s) for s in songs],
                "out": measured_json(rg.album_measured(rg.Measured(*s) for s in songs))} for songs in ALBUMS],
    "loudness": [[x, rg.gain_from_loudness(x)] for x in (-33.8, -18.0, -9.37, -70.0, -70.1, -69.9, 0.0, 3.5)],
    "choose": choose,
    "rounding": [[x, rg.round2(x), rg.floor2(x), rg.fmt_db(x)] for x in
                 (-6.48, 6.479999, 5.4799999, 5.48, 0.004, -0.004, 0.005, -0.005, 0.0, 12.345, -12.345, 1.005, 23.999,
                  -60.0, 0.125, -0.125)],
    "peaks": [[x, rg.db_of_peak(x)] for x in (1.0, 0.5, 0.988553, 2.0, 0.001, 1.023)],
    "meters": [{"help": h, "out": [m.present, m.peak, m.quiet],
                "filters": [rg.measure_filter(m, c) for c in (1, 2, 6)] if m.present else []}
               for h, m in zip(HELPS, meters)],
    "logs": [[log, (lambda r: None if r is None else list(r))(rg.parse_measurement(log))] for log in LOGS],
    "texts": {"not_known": rg.NOT_KNOWN, "not_playing": rg.NOT_PLAYING, "changes": rg.CHANGES,
              "no_meter": rg.NO_METER, "modes": list(rg.MODES)},
})


# ---------------------------------------------------------------------- dither ---
def lcg_samples(n: int, seed: int, scale: float) -> list:
    """Floats that 32-bit floats hold exactly: a 24-bit LCG number / 2^23 - 1, times `scale`."""
    out = []
    x = seed & 0xFFFFFFFF
    for _ in range(n):
        x = (x * 1664525 + 1013904223) & 0xFFFFFFFF
        out.append(float(np.float32(((x >> 8) / 8388608.0 - 1.0) * scale)))
    return out


cases = []
for bits in (16, 24, 32):
    for mode in (dither.TPDF, dither.SHAPED):
        for seed, n, channels, scale in ((1, 64, 2, 0.5), (0xDEADBEEFCAFEF00D, 96, 2, 1.25), (7, 33, 1, 0.001),
                                         (2 ** 64 - 1, 40, 2, 1.0)):
            x = lcg_samples(n, seed + bits, scale)
            if n > 40:
                x[5], x[6], x[7], x[8] = float("nan"), 3.5, -9.0, 1.0
            want = dither.quantise_scalar(x, bits, mode, seed, channels)
            d = dither.Dither(seed, channels)
            got = d.quantise(np.array(x, np.float32).reshape(-1, channels), bits, mode).reshape(-1).tolist()
            assert got == want, (bits, mode, seed)
            cases.append({"bits": bits, "mode": mode, "seed": str(seed), "channels": channels,
                          "samples": [None if v != v else v for v in x], "out": want, "state": d.state()})
# a stream in several blocks goes on where it stopped
d = dither.Dither(99, 2)
x = np.array(lcg_samples(400, 5, 0.9), np.float32).reshape(-1, 2)
blocks, pos = [], 0
for n in (1, 2, 7, 90, 100):
    blocks.append({"frames": n, "out": d.quantise(x[pos:pos + n], 16, dither.SHAPED).reshape(-1).tolist(),
                   "state": d.state()})
    pos += n
assert sum((b["out"] for b in blocks), []) == dither.quantise_scalar(x.reshape(-1).tolist(), 16, dither.SHAPED, 99)
write("python_dither.json", {
    "splitmix": [[str(seed), n, str(dither.splitmix(n, seed))] for seed in (0, 1, 0xDEADBEEFCAFEF00D, 2 ** 64 - 1)
                 for n in (1, 2, 3, 1000, 2 ** 33)],
    "fixed": [[x, bits, str(dither.fixed(x, bits))] for bits in (16, 24, 32)
              for x in (0.0, 1.0, -1.0, 0.5, 1e-9, -1e-9, 0.123456789, 2.5, -7.0, 1.52587890625e-05, 7.62939453125e-06)],
    "cases": cases,
    "stream": {"seed": "99", "samples": x.reshape(-1).tolist(), "blocks": blocks},
    "round": [{"bits": bits, "samples": s, "out": dither.round_samples(np.array(s).reshape(-1, 2), bits)
               .reshape(-1).tolist()} for bits in (16, 24, 32)
              for s in ([0.0, 1.0, -1.0, 0.5, 1.52587890625e-05, 4.57763671875e-05, -1.52587890625e-05, 9.0, -9.0, 0.3],)],
    "modes": list(dither.MODES), "default": dither.DEFAULT,
    "clean": [[m, dither.clean_mode(m)] for m in ("Off", "TPDF", "Noise shaping", "", "tpdf")],
})

# -------------------------------------------------------------------- audioout ---
SONGS = [bp.Song(44100, 2, 16), bp.Song(96000, 2, 24), bp.Song(48000, 2, 32), bp.Song(48000, 2, 32, is_float=True),
         bp.Song(44100, 2, 0, is_lossy=True), bp.Song(44100, 1, 16), bp.Song(48000, 6, 24), bp.Song(44100, 2, 0)]


def song_json(s: bp.Song) -> list:
    return [s.rate, s.channels, s.bits, s.is_float, s.is_lossy]


statuses = []
for song, modes, access, device in (
        (SONGS[0], [bp.Mode(bp.I16, 44100, 44100, 2)], bp.WASAPI, ""),
        (SONGS[1], [bp.Mode(bp.I32, 96000, 96000, 2)], bp.ALSA, "hw:0"),
        (SONGS[1], [bp.Mode(bp.I16, 48000, 48000, 2)], bp.DIRECT, "Test output"),
        (SONGS[4], [bp.Mode(bp.F32, 44100, 192000, 0)], bp.COREAUDIO, "")):
    plan = bp.plan(song, modes)
    for eq_on in (False, True):
        for more in ([], [rg.CHANGES], ["", audioout.fixed_reason(song.rate, 96000, 96000)],
                     [rg.CHANGES, audioout.fixed_reason(44100, 96000, 96000)]):
            statuses.append({"song": song_json(song), "modes": [[m.format, m.min_rate, m.max_rate, m.channels]
                                                               for m in modes],
                             "access": access, "device": device, "eq_on": eq_on, "more": more,
                             "out": audioout.status(song, plan, access, device, True, eq_on, more),
                             "off": audioout.status(song, plan, access, device, False, eq_on, more)})
write("python_audioout.json", {
    "qualities": list(audioout.QUALITIES), "default_quality": audioout.DEFAULT_QUALITY,
    "resample_choices": list(audioout.RESAMPLE_CHOICES), "output_formats": list(audioout.OUTPUT_FORMATS),
    "filters": [[rate, q, soxr, audioout.resample_filter(rate, q, soxr)] for rate in (44100, 96000)
                for q in list(audioout.QUALITIES) + ["", "Best"] for soxr in (True, False)],
    "fixed": [[c, audioout.fixed_rate(c)] for c in list(audioout.RESAMPLE_CHOICES) + ["", "96000", "96 khz", "22 kHz"]],
    "usable": [[f, rates, audioout.fixed_usable(f, rates)] for f in (0, 44100, 96000)
               for rates in ([], [0], [44100, 48000], [96000], [48000, 0])],
    "resampling": [[a, b, soxr, q, fixed, audioout.resampling_text(a, b, soxr, q, fixed)]
                   for a, b, fixed in ((44100, 44100, 0), (44100, 48000, 0), (44100, 96000, 96000), (96000, 96000, 96000),
                                       (44100, 44100, 192000), (44100, 48000, 192000), (0, 48000, 0), (44100, 0, 0),
                                       (96000, 44100, 44100), (88200, 88200, 0))
                   for soxr in (True, False) for q in ("Standard", "High", "Very high", "x")],
    "wanted": [[s, audioout.wanted_format(s)] for s in list(audioout.OUTPUT_FORMATS) + ["", "64-bit"]],
    "pick": [[w, off, audioout.pick_format(w, off)] for w in bp.FORMATS + ("x",)
             for off in ([], ["f32"], ["i16"], ["i16", "f32"], ["i24", "i32"], ["i32"], ["i16", "i24", "i32", "f32"],
                         ["u8"], ["u8", "i24"])],
    "notes": [[w, g, audioout.format_note(w, g)] for w in bp.FORMATS + ("x",) for g in bp.FORMATS],
    "fit": [[song_json(s), f, audioout.exact_fit(s, f)] for s in SONGS for f in bp.FORMATS],
    "status": statuses,
    "idle": [audioout.status(None, None, bp.DIRECT, "", True, False, [rg.CHANGES]),
             audioout.status(None, None, bp.DIRECT, "", False, True, [rg.CHANGES])],
    "fixed_reason": [[a, b, f, audioout.fixed_reason(a, b, f)] for a, b, f in
                     ((44100, 96000, 96000), (96000, 96000, 96000), (44100, 48000, 96000), (44100, 96000, 0),
                      (0, 96000, 96000), (44100, 176400, 176400))],
    "controls": {"volume": [list(audioout.volume_control(b)) for b in (False, True)],
                 "format": [list(audioout.format_control(b)) for b in (False, True)],
                 # [setting, bit-perfect, the format in use ("": no device open), the answer]
                 "dither": [[f, b, u, list(audioout.dither_control(f, b, u))]
                            for f in list(audioout.OUTPUT_FORMATS) + ["x"] for b in (False, True)
                            for u in ("",) + bp.FORMATS]},
})
print("wrote python_replaygain.json, python_dither.json and python_audioout.json to", OUT)
