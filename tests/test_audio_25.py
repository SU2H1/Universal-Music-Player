"""2.5, items 7 and 8: ReplayGain, resampling, the output format and dither in the
playback engine (realhires/player.py with a hand-pulled output), their core modules
(replaygain.py, dither.py, audioout.py), the loudness table and job, and the settings.
The Playback info window's controls are tested in tests/test_audio_gui_25.py."""

import hashlib
import json
import math
import os
import shutil
import subprocess
import sys
import threading

import numpy as np
import pytest

from realhires import audioout, dither, eq, player
from realhires import bitperfect as bp
from realhires import replaygain as rg
from realhires.musiclib import Track
from realhires.player import ManualOutput, Player
from realhires.settings import Settings
from realhires.store import settings_key
from test_playback import decoded, int_song, ints, pull_all, song

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def tagged(src, dst, **tags):
    """A copy of a song with these tags (the audio is not touched)."""
    cmd = ["ffmpeg", "-v", "error", "-y", "-i", str(src), "-c", "copy"]
    for k, v in tags.items():
        cmd += ["-metadata", f"{k}={v}"]
    subprocess.run(cmd + [str(dst)], check=True)
    return str(dst)


def gained(path, db, extra=()):
    """What FFmpeg decodes with the gain the engine applies (its own filter, so exactly)."""
    return decoded(path, extra=("-af", ",".join([f"volume={db:.2f}dB:precision=double", *extra])))


def rms_db(x):
    return 10 * math.log10(float(np.mean(np.asarray(x, np.float64) ** 2)))


# ------------------------------------------------------------------ settings ---
def test_the_new_settings_follow_bit_perfect_and_are_not_detection_settings():
    names = [f["name"] for f in Settings.field_info() if f["group"] == "Playback"]
    at = names.index("bit_perfect")
    assert names[at + 1:at + 8] == ["replaygain", "replaygain_preamp_db", "replaygain_prevent_clipping",
                                    "resampler_quality", "resample_to", "output_format", "dither"]
    cfg = Settings()
    assert (cfg.replaygain, cfg.replaygain_preamp_db, cfg.replaygain_prevent_clipping) == ("Off", 0.0, True)
    assert (cfg.resampler_quality, cfg.resample_to, cfg.output_format, cfg.dither) == (
        "High", "Only when the device needs it", "32-bit float", "TPDF")
    info = {f["name"]: f for f in Settings.field_info()}
    assert tuple(info["replaygain"]["choices"]) == rg.MODES
    assert tuple(info["resampler_quality"]["choices"]) == audioout.QUALITIES
    assert tuple(info["resample_to"]["choices"]) == audioout.RESAMPLE_CHOICES
    assert tuple(info["output_format"]["choices"]) == audioout.OUTPUT_FORMATS
    assert tuple(info["dither"]["choices"]) == dither.MODES
    assert (info["replaygain_preamp_db"]["min"], info["replaygain_preamp_db"]["max"]) == (-12, 12)
    changed = Settings.from_dict({"replaygain": "Album", "replaygain_preamp_db": 3.5, "dither": "Noise shaping",
                                  "resample_to": "96 kHz", "output_format": "24-bit", "resampler_quality": "Very high",
                                  "replaygain_prevent_clipping": False})
    assert (changed.replaygain, changed.replaygain_preamp_db, changed.dither) == ("Album", 3.5, "Noise shaping")
    assert settings_key(changed) == settings_key(cfg), "they must never make saved results outdated"
    bad = Settings.from_dict({"replaygain": "Loud", "replaygain_preamp_db": 40, "output_format": "8-bit"})
    assert (bad.replaygain, bad.replaygain_preamp_db, bad.output_format) == ("Off", 0.0, "32-bit float")


def test_the_rust_vectors_are_current(tmp_path):
    subprocess.run([sys.executable, os.path.join(ROOT, "rust", "tools", "gen_audio_vectors.py"), str(tmp_path)],
                   check=True, capture_output=True)
    for name in ("python_replaygain.json", "python_dither.json", "python_audioout.json"):
        new = json.loads((tmp_path / name).read_text(encoding="utf-8"))
        with open(os.path.join(ROOT, "rust", "crates", "core", "tests", name), encoding="utf-8") as fh:
            diff = _first_difference(new, json.load(fh))
        assert diff is None, f"run rust/tools/gen_audio_vectors.py ({name}): {diff}"


def _first_difference(a, b, path="$"):
    """Where two JSON values differ (floats within 1e-9 relative), or None."""
    if isinstance(a, bool) or isinstance(b, bool) or a is None or b is None or isinstance(a, str):
        return None if a == b and type(a) is type(b) else f"{path}: {a!r} != {b!r}"
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return None if abs(a - b) <= 1e-9 * max(abs(a), abs(b), 1e-3) else f"{path}: {a!r} != {b!r}"
    if type(a) is not type(b) or len(a) != len(b):
        return f"{path}: {type(a).__name__} of {len(a)} != {type(b).__name__} of {len(b)}"
    keys = sorted(a) if isinstance(a, dict) else range(len(a))
    if isinstance(a, dict) and sorted(b) != keys:
        return f"{path}: other keys"
    for k in keys:
        d = _first_difference(a[k], b[k], f"{path}.{k}")
        if d:
            return d
    return None


# -------------------------------------------------------------------- dither ---
@pytest.mark.parametrize("bits", [16, 24, 32])
@pytest.mark.parametrize("mode", [dither.TPDF, dither.SHAPED])
def test_the_block_dither_is_the_sample_by_sample_one(bits, mode):
    rng = np.random.default_rng(bits)
    x = rng.uniform(-1.3, 1.3, (3000, 2)).astype(np.float32)
    x[10] = [np.nan, 3.0]
    x[11] = [-5.0, 1.0]
    x[50:90] = 1.0 - 2.0 ** -20
    want = dither.quantise_scalar(x.reshape(-1).tolist(), bits, mode, 2026)
    d = dither.Dither(2026)
    got, pos = [], 0
    for n in (1, 1, 2, 3, 700, 1, 2292):   # a stream goes on where the block before stopped
        got.append(d.quantise(x[pos:pos + n], bits, mode))
        pos += n
    assert pos == len(x) and np.concatenate(got).reshape(-1).tolist() == want
    assert d.state() == [4 * len(x)] + d.state()[1:] and len(d.quantise(x[:0], bits, mode)) == 0
    top = 1 << (bits - 1)
    assert min(want) == -top and max(want) == top - 1, "clamped to the format"


def test_dither_noise_is_small_centred_and_shaped():
    t = np.arange(44100) / 44100
    x = (0.25 * np.sin(2 * np.pi * 1000 * t))[:, None].repeat(2, 1)
    exact = x[:, 0] * 32768
    f = np.fft.rfftfreq(len(t), 1 / 44100)

    def band(err, lo, hi):
        sp = np.abs(np.fft.rfft(err * np.hanning(len(err)))) ** 2
        return 10 * np.log10(sp[(f >= lo) & (f < hi)].mean())

    plain = dither.round_samples(x, 16)[:, 0] - exact
    tpdf = dither.Dither(1).quantise(x, 16, dither.TPDF)[:, 0] - exact
    shaped = dither.Dither(1).quantise(x, 16, dither.SHAPED)[:, 0] - exact
    assert np.abs(plain).max() <= 0.5 and np.abs(tpdf).max() <= 1.5
    assert abs(tpdf.std() - 0.5) < 0.02 and abs(tpdf.mean()) < 0.02 and abs(shaped.mean()) < 0.02
    # TPDF noise is flat; shaping takes about 15 dB off below 4 kHz and puts it above 15 kHz
    assert abs(band(tpdf, 100, 4000) - band(tpdf, 15000, 22000)) < 1.5
    assert band(shaped, 100, 4000) < band(tpdf, 100, 4000) - 12
    assert band(shaped, 15000, 22000) > band(tpdf, 15000, 22000) + 8
    # two streams with the same seed are the same; another seed is another noise
    a = dither.Dither(5).quantise(x[:500], 16, dither.TPDF)
    assert np.array_equal(a, dither.Dither(5).quantise(x[:500], 16, dither.TPDF))
    assert not np.array_equal(a, dither.Dither(6).quantise(x[:500], 16, dither.TPDF))
    # a file's own integers come back from round_samples(), also shifted into a wider format
    own = np.array([[-32768, 32767], [1, -1], [12345, -4321]], np.int64)
    assert np.array_equal(dither.round_samples(own / 32768.0, 16), own)
    assert np.array_equal(dither.round_samples(own / 32768.0, 24), own * 256)


# ----------------------------------------------------- ReplayGain: the core ---
def test_gain_from_tags_measurements_and_albums():
    t = rg.from_tags({"replaygain_track_gain": "-6.48 dB", "REPLAYGAIN_TRACK_PEAK": "0.988553"},
                     {"REPLAYGAIN_ALBUM_GAIN": "-5.10 dB"})
    assert (t.track_gain, t.track_peak, t.album_gain, t.album_peak) == (-6.48, 0.988553, -5.10, None)
    known = rg.Known(t)
    track, album = rg.choose("Track", known), rg.choose("Album", known)
    assert rg.row_text("Track", track) == "Track gain −6.48 dB (from the song's tags)"
    assert rg.row_text("Album", album) == "Album gain −5.10 dB (from the song's tags)"
    assert rg.volume_filter(track) == "volume=-6.48dB:precision=double"
    assert rg.row_text("Off", track) == "Off" and rg.choose("Off", known) is None
    assert rg.row_text("Track", None) == "No gain known for this song yet"
    # Opus: 1/256 dB towards −23 LUFS, so 5 dB more
    opus = rg.from_tags({}, {"R128_TRACK_GAIN": "-1280"})
    assert opus.track_gain == 0.0 and rg.volume_filter(rg.choose("Track", rg.Known(opus))) is None
    # Album falls back to the track's gain, and says so
    only_track = rg.Known(rg.TagGain(track_gain=-3.0))
    a = rg.choose("Album", only_track)
    assert (a.kind, a.gain_db, a.fallback) == ("track", -3.0, True)
    assert rg.row_text("Album", a) == "Track gain −3.00 dB (from the song's tags). This song has no album gain."
    # measured: −18 LUFS minus the loudness; an album is the mean power of its songs by length
    m = rg.Known(measured=rg.Measured(-12.9, -0.4, 200.0), album=rg.Measured(-11.4, -0.1, 2400.0))
    assert rg.row_text("Track", rg.choose("Track", m)) == "Track gain −5.10 dB (measured by the player)"
    assert rg.row_text("Album", rg.choose("Album", m)) == "Album gain −6.60 dB (measured by the player)"
    alb = rg.album_measured([rg.Measured(-10.0, -1.0, 300.0), rg.Measured(-20.0, -3.0, 100.0)])
    want = 10 * math.log10((300 * 10 ** -1.0 + 100 * 10 ** -2.0) / 400)
    assert alb.lufs == round(want, 2) and alb.peak_db == -1.0 and alb.duration == 400.0
    assert rg.album_measured([rg.Measured(-70.0, None, 5.0)]) is None and rg.gain_from_loudness(-70.0) is None
    # prevent clipping: peak × gain ≤ 1; the pre-amp is added first
    hot = rg.Known(rg.TagGain(track_gain=6.0, track_peak=0.9))
    a = rg.choose("Track", hot, 2.0, True)
    assert a.gain_db == 0.91 and a.lowered_from == 8.0 and 0.9 * 10 ** (a.gain_db / 20) <= 1.0
    assert rg.row_text("Track", a) == ("Track gain +0.91 dB (from the song's tags). The pre-amp of +2.00 dB is "
                                       "included. Lowered from +8.00 dB to prevent clipping.")
    assert rg.choose("Track", hot, 2.0, False).gain_db == 8.0
    assert rg.choose("Track", rg.Known(rg.TagGain(track_gain=90.0))).gain_db == rg.MAX_GAIN_DB


def test_ffmpegs_meter_is_checked_and_its_summary_parsed():
    full = rg.meter_of_help("ebur128 AVOptions:\n  framelog <int>\n     quiet -8\n  peak <flags>\n     true\n")
    old = rg.meter_of_help("ebur128 AVOptions:\n  framelog <int>\n     info\n     verbose\n")
    assert (full.present, full.peak, full.quiet) == (True, True, True) and not rg.meter_of_help("nope").present
    assert rg.measure_filter(full, 2) == "ebur128=peak=true:framelog=quiet"
    assert rg.measure_filter(full, 1) == "pan=stereo|c0=c0|c1=c0,ebur128=peak=true:framelog=quiet"
    assert rg.measure_filter(old, 2) == "ebur128=framelog=verbose,volumedetect", "an old FFmpeg: the sample peak"
    log = ("  Stream #0:0: Audio: flac\n[Parsed_ebur128_0 @ 0x1] Summary:\n\n  Integrated loudness:\n"
           "    I:         -14.3 LUFS\n    Threshold: -24.5 LUFS\n\n  Loudness range:\n    LRA:         5.2 LU\n"
           "    LRA low:   -18.0 LUFS\n\n  True peak:\n    Peak:        0.4 dBFS\n")
    assert rg.parse_measurement(log) == (-14.3, 0.4)
    assert rg.parse_measurement(log.replace("0.4 dBFS", "-inf dBFS").replace("-14.3 LUFS", "-70.0 LUFS")) == (-70.0, None)
    assert rg.parse_measurement("[Parsed_ebur128_0 @ 0x1] Summary:\n    I:   -9.0 LUFS\n"
                                "[Parsed_volumedetect_1 @ 0x2] max_volume: -1.5 dB\n") == (-9.0, -1.5)
    assert rg.parse_measurement("x.flac: Invalid data found when processing input\n") is None


@needs_ffmpeg
def test_songs_are_measured_kept_in_the_library_and_never_changed(tmp_path, monkeypatch):
    m = rg.meter()
    if not m.present:
        pytest.skip("this FFmpeg has no ebur128 filter")
    loud = song(tmp_path / "loud.flac", 3.0, seed=1)
    quiet = str(tmp_path / "quiet.flac")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", loud, "-af", "volume=-10dB", quiet], check=True)
    has_tags = tagged(loud, tmp_path / "tags.flac", REPLAYGAIN_TRACK_GAIN="-4.00 dB")
    mono = song(tmp_path / "mono.flac", 3.0, channels=1, seed=1)
    a, b = rg.measure(loud, 3.0), rg.measure(quiet, 3.0)
    assert abs((a.lufs - b.lufs) - 10.0) < 0.3 and -25 < a.lufs < -5 and a.duration == 3.0
    # the true peak of noise lies between its samples: above their highest (−12 dBFS), below full scale
    assert a.peak_db is not None and -12.1 <= a.peak_db < -3 and abs((a.peak_db - b.peak_db) - 10.0) < 0.3
    with pytest.raises(rg.MeasureError):
        rg.measure(str(tmp_path / "missing.flac"))
    # a mono song is measured as it is played: in both channels
    assert abs(rg.measure(mono, 3.0, 1).lufs - rg.measure(mono, 3.0, 2).lufs - 3.0) < 0.3
    # the job: tagged songs are only noted, the others measured; files are not touched
    monkeypatch.setenv("REALHIRES_LIBRARY", str(tmp_path / "library.sqlite"))
    files = [loud, quiet, has_tags, str(tmp_path / "gone.flac")]
    before = {p: hashlib.sha256(open(p, "rb").read()).hexdigest() for p in files[:3]}
    tracks = [Track(p, size=os.path.getsize(p) if os.path.exists(p) else 1,
                    mtime_ns=os.stat(p).st_mtime_ns if os.path.exists(p) else 1, duration=3.0, channels=2)
              for p in files]
    store = rg.LoudnessStore()
    seen = []
    res = rg.run_measurement(tracks, store, None, lambda i, n, p, got: seen.append((i, n, p, got)), pause=0)
    assert res == (2, 1, 1) and [s[:3] for s in seen] == [(i + 1, 4, p) for i, p in enumerate(files)]
    assert seen[2][3] is None and seen[3][3] is None and seen[0][3] == a
    assert store.counts() == (2, 1) and set(store.all()) == {loud, quiet} and store.get(has_tags) is None
    assert [t.path for t in store.todo(tracks)] == [files[3]], "only the song that failed is tried again"
    assert before == {p: hashlib.sha256(open(p, "rb").read()).hexdigest() for p in files[:3]}
    tracks[0].size += 1   # a changed file is measured again
    assert [t.path for t in store.todo(tracks)] == [loud, files[3]]
    stop = threading.Event()
    stop.set()
    assert rg.run_measurement(tracks, store, stop, pause=0) == (0, 0, 0)
    store.close()
    other = rg.LoudnessStore()   # another connection (the engine's thread) sees the rows
    assert other.get(quiet) == b and other.forget() == 3
    other.close()


# ------------------------------------------------- ReplayGain in the engine ---
@needs_ffmpeg
def test_replaygain_from_tags_is_the_first_filter_and_changes_the_level(tmp_path):
    plain = song(tmp_path / "plain.flac", 1.0, seed=3)
    a = tagged(plain, tmp_path / "a.flac", REPLAYGAIN_TRACK_GAIN="-6.48 dB", REPLAYGAIN_TRACK_PEAK="0.25",
               REPLAYGAIN_ALBUM_GAIN="-3.00 dB", REPLAYGAIN_ALBUM_PEAK="0.5")
    ref = decoded(a)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.play(a)                                    # the default: Off, exactly the decoded samples
    assert np.array_equal(out.pull(2000), ref[:2000]) and p.output_info()["replaygain"] == "Off"
    p.set_replaygain("Track")                    # heard at once: the song restarts where it is
    assert p.wait_replaygain()                   # (its tags are read in a thread, never the caller's)
    got = out.pull(2000)
    assert np.array_equal(got, gained(a, -6.48)[2000:4000])
    assert abs(rms_db(got) - rms_db(ref[2000:4000]) + 6.48) < 0.01
    info = p.output_info()
    assert info["replaygain"] == "Track gain −6.48 dB (from the song's tags)" and info["replaygain_db"] == -6.48
    p.set_replaygain("Album")
    assert p.wait_replaygain()
    assert np.array_equal(out.pull(1000), gained(a, -3.0)[4000:5000])
    assert p.output_info()["replaygain"] == "Album gain −3.00 dB (from the song's tags)"
    # the pre-amp is added; Prevent clipping keeps peak × gain within full scale
    p.set_replaygain("Track", 12.0, False)
    assert p.wait_replaygain()
    assert np.array_equal(out.pull(1000), gained(a, 5.52)[5000:6000])
    p.set_replaygain("Album", 12.0, True)        # −3 + 12 = +9, but the album's peak is 0.5: +6.02 at most
    assert p.wait_replaygain()
    assert np.array_equal(out.pull(1000), gained(a, 6.02)[6000:7000])
    assert p.output_info()["replaygain"] == ("Album gain +6.02 dB (from the song's tags). The pre-amp of +12.00 dB "
                                             "is included. Lowered from +9.00 dB to prevent clipping.")
    # a song with no gain plays unchanged, and the row says so
    p.set_replaygain("Track")
    p.play(plain)
    assert np.array_equal(out.pull(1000), decoded(plain)[:1000])
    assert p.output_info()["replaygain"] == "No gain known for this song yet"
    # the chain: ReplayGain first, then the copy of a mono song, the resampler and the equalizer
    info_mono = player.SongInfo(a, 44100, 1, 1.0, 16)
    state = eq.apply_preset(eq.default_state(), "Rock")
    state["enabled"] = True
    chain = player.filter_chain(info_mono, 48000, state, rg.choose("Track", rg.Known(rg.read_tags(a))), "Very high")
    parts = chain.split(",")
    assert parts[0] == "volume=-6.48dB:precision=double" and parts[1] == "pan=stereo|c0=c0|c1=c0"
    assert parts[2].startswith("aresample=48000") and parts[3] == "aformat=sample_fmts=dbl" and len(parts) > 4
    assert player.chain_changes(info_mono, 44100, None) is False
    assert player.chain_changes(info_mono, 44100, None, rg.Applied(-1.0)) and player.chain_changes(info_mono, 48000, None)
    p.close()


@needs_ffmpeg
def test_measured_loudness_is_used_for_songs_without_tags_and_albums_stay_gapless(tmp_path):
    a = song(tmp_path / "1.flac", 0.6, seed=1)
    b = song(tmp_path / "2.flac", 0.5, seed=2)
    known = {a: rg.Measured(-12.0, -12.1, 0.6), b: rg.Measured(-20.0, -12.1, 0.5)}
    album = rg.album_measured(known.values())
    asked = []

    def loudness(path):
        asked.append(path)
        return known.get(path), album

    out = ManualOutput()
    p = Player(out)
    p.loudness = loudness
    p.set_volume(1.0)
    p.set_replaygain("Track", 0.0, False)
    p.play(a)
    assert np.array_equal(out.pull(1000), gained(a, -6.0)[:1000])
    assert p.output_info()["replaygain"] == "Track gain −6.00 dB (measured by the player)" and asked[0] == a
    # Album: both songs get the album's gain and play into each other without a gap
    gain = rg.gain_from_loudness(album.lufs)
    p.set_replaygain("Album", 0.0, False)
    p.play(a)
    p.set_next(b)
    got, events = pull_all(p, out, block=777)
    assert [e[0] for e in events] == ["advanced", "finished"] and out.opened == [44100]
    want = np.concatenate([gained(a, gain), gained(b, gain)])
    assert np.array_equal(got, want), "the album's level is the same on both sides of the join"
    # Prevent clipping lowers a measured gain by the measured peak
    known[b] = rg.Measured(-30.0, -3.0, 0.5)
    p.set_replaygain("Track", 0.0, True)
    p.play(b)
    out.pull(500)
    assert p.output_info()["replaygain"] == ("Track gain +3.00 dB (measured by the player). Lowered from +12.00 dB "
                                             "to prevent clipping.")
    # a table that fails never stops a song
    p.loudness = lambda path: 1 / 0
    p.play(a)
    assert np.array_equal(out.pull(500), decoded(a)[:500])
    p.close()


# ------------------------------------------------------------- resampling ---
@needs_ffmpeg
def test_resampling_quality_and_a_fixed_rate(tmp_path, monkeypatch):
    a = song(tmp_path / "a.flac", 0.5)
    info = player.SongInfo(a, 44100, 2, 0.5, 16)
    monkeypatch.setitem(player._FACTS, "soxr", True)
    assert player.filter_chain(info, 48000, None) == "aresample=48000:resampler=soxr:precision=28", "as before"
    assert player.filter_chain(info, 48000, None, None, "Standard") == "aresample=48000:resampler=soxr:precision=20"
    assert player.filter_chain(info, 48000, None, None, "Very high") == "aresample=48000:resampler=soxr:precision=33"
    monkeypatch.setitem(player._FACTS, "soxr", False)
    assert [player.filter_chain(info, 48000, None, None, q) for q in audioout.QUALITIES] == [
        "aresample=48000:filter_size=32", "aresample=48000:filter_size=64", "aresample=48000:filter_size=128"]
    monkeypatch.delitem(player._FACTS, "soxr")
    # every quality is a chain this FFmpeg accepts
    for q in audioout.QUALITIES:
        got = decoded(a, extra=("-af", player.filter_chain(info, 96000, None, None, q), "-ar", "96000"))
        assert abs(len(got) - 48000) < 200, q
    # a fixed rate: every song is converted when the device takes it
    out = ManualOutput()
    p = Player(out)
    p.set_resampling("High", "96 kHz")
    p.play(a)
    got, _ = pull_all(p, out)
    assert out.opened == [96000] and abs(len(got) - 48000) < 200
    p.play(a)
    out.pull(100)
    soxr = player.has_soxr()
    name = "soxr" if soxr else "FFmpeg's resampler"
    assert p.output_info()["resampling"] == (f"From 44.1 kHz to 96 kHz ({name}, High quality). This rate is chosen "
                                             "in Settings.")
    p.set_resampling("Very high", "96 kHz")      # the quality alone: the song restarts with the other filter
    out.pull(100)
    assert p.output_info()["resampling"].startswith(f"From 44.1 kHz to 96 kHz ({name}, Very high quality)")
    p.set_resampling("Very high", "44.1 kHz")
    out.pull(100)
    assert out.opened[-1] == 44100
    assert p.output_info()["resampling"] == "None: the song already has the rate chosen in Settings, 44.1 kHz"
    p.set_resampling("High", audioout.RESAMPLE_AUTO)
    out.pull(100)
    assert p.output_info()["resampling"] == "None: the device runs at the song's rate"
    p.close()
    # a device that cannot run at the chosen rate plays as before, and the row says why
    out = ManualOutput(rates=[44100, 48000])
    p = Player(out)
    p.set_resampling("High", "192 kHz")
    p.play(a)
    out.pull(100)
    assert out.opened == [44100]
    assert p.output_info()["resampling"] == ("None: the device runs at the song's rate. The device cannot run at "
                                             "192 kHz, so the rate chosen in Settings is not used.")
    p.close()


# ------------------------------------------------- output format and dither ---
@needs_ffmpeg
def test_an_integer_output_format_is_exact_for_a_song_that_fits_and_dithered_otherwise(tmp_path):
    cd = int_song(tmp_path / "cd.flac", 0.5, 44100, 16)
    hi = int_song(tmp_path / "hi.flac", 0.5, 44100, 24, seed=6)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.set_output_format("16-bit")
    p.play(cd)
    got, _ = pull_all(p, out, block=999)
    assert out.opened_formats == ["i16"] and out.exclusive_opened == [False] and got.dtype == np.int16
    assert np.array_equal(got.reshape(-1), ints(cd, 16)), "a 16-bit song at full volume is not dithered"
    p.play(cd)
    out.pull(100)
    info = p.output_info()
    assert info["format"] == "16-bit integer" and info["format_note"] == "" and info["dither"] == "TPDF"
    # the same song into 24 bits: its integers, shifted
    p.set_output_format("24-bit")
    p.play(cd)
    got, _ = pull_all(p, out, block=999)
    assert out.opened_formats[-1] == "i24" and np.array_equal(got.reshape(-1), ints(cd, 16).astype(np.int32) * 256)
    # a 24-bit song into 16 bits is dithered: the engine's stream is the core's, sample for sample
    p.set_output_format("16-bit")
    ref = decoded(hi).astype(np.float64)
    for mode in (dither.TPDF, dither.SHAPED):
        p.set_dither(mode)
        p._dither = dither.Dither(77)
        p.play(hi)
        got, _ = pull_all(p, out, block=999)
        want = dither.Dither(77).quantise(ref, 16, mode)
        assert np.array_equal(got, want), mode
        err = got - ref * 32768
        assert abs(err.mean()) < 0.05 and np.abs(err).max() <= (1.5 if mode == dither.TPDF else 6.0)
    p.set_dither("Off")
    p.play(hi)
    got, _ = pull_all(p, out, block=999)
    assert np.array_equal(got, dither.round_samples(ref, 16)) and p.output_info()["dither"] == "Off"
    # the volume changes the samples, so they are dithered even for a song that fits
    p.set_dither("TPDF")
    p.set_volume(0.5)
    p._dither = dither.Dither(5)
    p.play(cd)
    got, _ = pull_all(p, out, block=999)
    cd_ref = decoded(cd).astype(np.float64) * 0.25
    assert np.array_equal(got, dither.Dither(5).quantise(cd_ref, 16, dither.TPDF))
    p.set_volume(0.5, muted=True)
    p.play(cd)
    assert not np.any(out.pull(500)), "muted: silence, without noise"
    p.close()


@needs_ffmpeg
def test_the_nearest_format_is_used_when_the_device_lacks_the_one_asked_for(tmp_path):
    a = song(tmp_path / "a.flac", 0.3)
    out = ManualOutput(shared_formats=["f32"])
    p = Player(out)
    p.set_volume(1.0)
    p.set_output_format("24-bit")
    p.play(a)
    got = out.pull(500)
    assert out.opened_formats == ["f32"] and np.array_equal(got, decoded(a)[:500])
    assert p.output_info()["format_note"] == "The device has no 24-bit format, so 32-bit float is used."
    p.close()
    out = ManualOutput(shared_formats=["i16", "i32"])
    p = Player(out)
    p.set_output_format("24-bit")
    p.play(a)
    out.pull(100)
    assert out.opened_formats == ["i32"]
    assert p.output_info()["format_note"] == "The device has no 24-bit format, so 32-bit is used."
    p.set_output_format("32-bit float")          # float is asked for: this device's nearest is 32-bit too
    out.pull(100)
    assert out.opened_formats == ["i32"], "the device already runs that way and stays open"
    assert p.output_info()["format_note"] == "The device has no 32-bit float format, so 32-bit is used."
    p.set_output_format("16-bit")                # changed while playing: the device opens again
    out.pull(100)
    assert out.opened_formats == ["i32", "i16"] and p.output_info()["format_note"] == ""
    p.close()
    assert audioout.pick_format(bp.I16, []) == bp.I16 and audioout.pick_format(bp.I16, [bp.F32, bp.I32]) == bp.I32
    assert audioout.dither_control("32-bit float", False) == (False, audioout.DITHER_OFF)
    assert audioout.dither_control("16-bit", False) == (True, "") == audioout.dither_control("32-bit float", True)
    # what counts is the format the device was opened with, once one is open
    assert audioout.dither_control("32-bit float", False, bp.I16) == (True, "")
    assert audioout.dither_control("16-bit", False, bp.F32) == (False, audioout.DITHER_OFF)
    assert audioout.dither_control("16-bit", True, bp.F32) == (True, "")


@needs_ffmpeg
def test_a_device_without_float_is_dithered_and_playback_info_says_so(tmp_path):
    """The default "32-bit float" on a device that offers only 16-bit integers (a PulseAudio
    sink in s16le): the device gets integers, the engine dithers what does not fit, and the
    Dither control is enabled, as it follows the format in use (review of 2.5)."""
    format_in_use = player.format_in_use
    hi = int_song(tmp_path / "hi.flac", 0.5, 44100, 24, seed=8)
    out = ManualOutput(shared_formats=["i16"])
    p = Player(out)
    p.set_volume(1.0)
    assert format_in_use(p.output_info()) == ""                  # nothing is open yet: the setting counts
    assert audioout.dither_control(audioout.FLOAT32, False, format_in_use(p.output_info()))[0] is False
    p._dither = dither.Dither(31)
    p.play(hi)
    got, _ = pull_all(p, out, block=999)
    assert out.opened_formats == ["i16"]
    want = dither.Dither(31).quantise(decoded(hi).astype(np.float64), 16, dither.TPDF)
    assert np.array_equal(got, want), "a 24-bit song on a 16-bit device is dithered"
    p.play(hi)
    out.pull(100)
    info = p.output_info()
    assert format_in_use(info) == bp.I16 and info["format_note"] == ("The device has no 32-bit float format, so "
                                                                    "16-bit is used.")
    assert audioout.dither_control(audioout.FLOAT32, False, format_in_use(info)) == (True, "")
    p.close()


# ------------------------------------------------------ with bit-perfect on ---
@needs_ffmpeg
def test_bit_perfect_applies_replaygain_and_a_fixed_rate_and_says_so(tmp_path):
    plain = int_song(tmp_path / "plain.flac", 0.5, 44100, 16)
    a = tagged(plain, tmp_path / "a.flac", REPLAYGAIN_TRACK_GAIN="-6.00 dB")
    out = ManualOutput()
    p = Player(out)
    p.set_bit_perfect(True)
    p.set_replaygain("Track")
    # a song without a gain stays bit-perfect
    p.play(plain)
    got, _ = pull_all(p, out, block=999)
    assert np.array_equal(got.reshape(-1), ints(plain, 16))
    p.play(plain)
    out.pull(100)
    assert p.output_info()["bit_perfect"] == "Yes: 16-bit, 44.1 kHz, Test output"
    # with a gain: applied, dithered, the device still the app's alone at the song's rate
    p._dither = dither.Dither(9)
    p.play(a)
    got, _ = pull_all(p, out, block=999)
    assert out.opened == [44100] and out.opened_formats == ["i16"] and out.exclusive_opened == [True]
    ref = gained(a, -6.0).astype(np.float64)
    assert np.array_equal(got, dither.Dither(9).quantise(ref, 16, dither.TPDF))
    assert abs(rms_db(got) - rms_db(ints(a, 16).astype(np.float64)) + 6.0) < 0.05
    p.play(a)
    out.pull(100)
    assert p.output_info()["bit_perfect"] == ("No: ReplayGain is on, so the samples are changed. The device still "
                                              "runs at 44.1 kHz.")
    assert p.gain == 1.0
    p.set_replaygain("Off")                       # off again while playing: exact again
    assert p.wait_replaygain()
    assert np.array_equal(out.pull(1000).reshape(-1), ints(a, 16)[200:2200])
    assert p.output_info()["bit_perfect"].startswith("Yes: ")
    # a fixed rate: the song is resampled, the device runs at that rate, and the line says why
    p.set_resampling("High", "96 kHz")
    out.pull(200)
    assert out.opened[-1] == 96000 and out.exclusive_opened[-1] is True
    info = p.output_info()
    assert info["bit_perfect"] == ("No: The song is resampled to 96 kHz as set in Settings, so the samples are "
                                   "changed. The device still runs at 96 kHz.")
    assert info["resampling"].endswith("This rate is chosen in Settings.") and info["format_note"] == ""
    p.close()
    # a device without that rate: the song's own rate, bit-perfect as before
    out = ManualOutput(rates=[44100, 48000], formats=["i16"])
    p = Player(out)
    p.set_bit_perfect(True)
    p.set_resampling("High", "96 kHz")
    p.play(plain)
    got, _ = pull_all(p, out, block=999)
    assert out.opened == [44100] and np.array_equal(got.reshape(-1), ints(plain, 16))
    p.close()
    assert audioout.volume_control(True) == (False, audioout.VOLUME_OFF) and audioout.volume_control(False)[0]
    assert audioout.format_control(True) == (False, audioout.FORMAT_OFF)


@needs_ffmpeg
def test_bit_perfect_dithers_a_song_the_device_format_does_not_hold(tmp_path):
    """Bit-perfect playback on an exclusive device that has only 16-bit integers: a
    24-bit song is converted with the dither of the setting (it used to be only rounded),
    while a 16-bit song still reaches the device exactly (review of 2.5)."""
    cd = int_song(tmp_path / "cd.flac", 0.4, 44100, 16)
    hi = int_song(tmp_path / "hi.flac", 0.4, 44100, 24, seed=6)
    out = ManualOutput(formats=["i16"])
    p = Player(out)
    p.set_bit_perfect(True)
    p.play(cd)
    got, _ = pull_all(p, out, block=999)
    assert out.exclusive_opened == [True] and out.opened_formats == ["i16"]
    assert np.array_equal(got.reshape(-1), ints(cd, 16)), "a song that fits stays bit-perfect"
    ref = decoded(hi).astype(np.float64)
    for mode in (dither.TPDF, dither.SHAPED):
        p.set_dither(mode)
        p._dither = dither.Dither(41)
        p.play(hi)
        got, _ = pull_all(p, out, block=999)
        assert out.exclusive_opened[-1] is True and out.opened_formats[-1] == "i16"
        assert np.array_equal(got, dither.Dither(41).quantise(ref, 16, mode)), mode
    p.play(hi)
    out.pull(100)
    assert p.output_info()["bit_perfect"] == "No: The device has no 24-bit format, so the samples are converted."
    p.set_dither("Off")                           # Off: rounding alone, as before
    p.play(hi)
    got, _ = pull_all(p, out, block=999)
    assert np.array_equal(got, dither.round_samples(ref, 16))
    p.close()


@needs_ffmpeg
def test_switching_replaygain_on_never_reads_tags_on_the_callers_thread(tmp_path, monkeypatch):
    """A song started with ReplayGain off never had its tags read; turning ReplayGain on
    reads them (ffprobe, which a slow disk can hold up for seconds) in a thread, never in
    the window's, and the song then goes on with the gain at its position (review of 2.5)."""
    plain = song(tmp_path / "plain.flac", 1.0, seed=3)
    a = tagged(plain, tmp_path / "a.flac", REPLAYGAIN_TRACK_GAIN="-6.48 dB")
    read_on = []
    real = rg.read_tags

    def slow_read(path):
        read_on.append(threading.current_thread())
        return real(path)

    monkeypatch.setattr(player.rg_mod, "read_tags", slow_read)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.play(a)
    assert np.array_equal(out.pull(2000), decoded(a)[:2000]) and not read_on, "Off: the tags are not read"
    p.set_replaygain("Track")
    assert threading.current_thread() not in read_on
    assert p.wait_replaygain()
    assert read_on and threading.current_thread() not in read_on, "ffprobe ran on the caller's thread"
    assert np.array_equal(out.pull(2000), gained(a, -6.48)[2000:4000]), "heard at its position"
    assert p.output_info()["replaygain"] == "Track gain −6.48 dB (from the song's tags)"
    # a change that keeps the level only changes the row's text, without a restart
    p.set_replaygain("Album")                     # no album gain: the track's, said the new way
    assert p.wait_replaygain()
    assert np.array_equal(out.pull(1000), gained(a, -6.48)[4000:5000])
    assert p.output_info()["replaygain"] == "Track gain −6.48 dB (from the song's tags). This song has no album gain."
    assert threading.current_thread() not in read_on
    p.close()
