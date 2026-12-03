"""ReplayGain (2.5): one loudness for every song, or for every album.

With the setting ``replaygain`` on "Track" or "Album" the player turns each song
up or down so that all of them (or all albums) play about as loud.  The gain
comes, in this order, from

* the song's tags: ``REPLAYGAIN_TRACK_GAIN``, ``REPLAYGAIN_ALBUM_GAIN`` (dB) with
  ``REPLAYGAIN_TRACK_PEAK`` and ``REPLAYGAIN_ALBUM_PEAK`` (1.0 = full scale), in
  any case, in the file's or the stream's tags; and Opus' ``R128_TRACK_GAIN`` /
  ``R128_ALBUM_GAIN`` (whole numbers of 1/256 dB towards −23 LUFS, so 5 dB are
  added to reach ReplayGain's −18 LUFS).  "Album" uses the album gain and falls
  back to the track gain;
* the loudness the player measured itself (`measure()`: FFmpeg's ``ebur128``
  filter over the whole song, with the true peak): the gain is −18 LUFS minus
  the integrated loudness.  An album's loudness is the duration-weighted mean
  power of its measured songs (`album_measured()`).

A song with neither plays unchanged.  The pre-amp is added, the result is kept
within `MIN_GAIN_DB`..`MAX_GAIN_DB`, and with "Prevent clipping" it is lowered
until peak × gain ≤ 1 when the peak is known.  `choose()` makes that decision,
`volume_filter()` is the FFmpeg filter both players put first in a song's chain,
and `row_text()` is what the Playback info window says.  The measurements live
in the table ``loudness`` of ``library.sqlite`` (`LoudnessStore`), keyed by
path, size and modification time; a song's file is never changed.

The Rust core module ``replaygain.rs`` gives the same answers
(``rust/tools/gen_audio_vectors.py`` writes Python's into
``python_replaygain.json``).
"""

from __future__ import annotations

import json
import math
import os
import sqlite3
import subprocess
import tempfile
import threading
import time
from dataclasses import dataclass, field
from typing import Callable, Dict, Iterable, List, Mapping, Optional, Sequence, Tuple

OFF, TRACK, ALBUM = "Off", "Track", "Album"
MODES = (OFF, TRACK, ALBUM)            # the choices of the setting `replaygain`
REFERENCE_LUFS = -18.0                 # what ReplayGain 2 aims at
R128_OFFSET_DB = 5.0                   # R128 tags aim at −23 LUFS
SILENCE_LUFS = -70.0                   # ebur128's floor: nothing to measure
MIN_GAIN_DB, MAX_GAIN_DB = -60.0, 24.0  # no tag or measurement moves a song further
PREAMP_MIN_DB, PREAMP_MAX_DB = -12.0, 12.0
MEASURE_VERSION = 1                    # bumped when songs must be measured again

TAGS, MEASURED = "tags", "measured"
SOURCE_TEXT = {TAGS: "from the song's tags", MEASURED: "measured by the player"}
NOT_KNOWN = "No gain known for this song yet"
NOT_PLAYING = "Nothing is playing"
NO_ALBUM_GAIN = "This song has no album gain."
CHANGES = "ReplayGain is on, so the samples are changed."   # the Bit-perfect line's reason


def clean_mode(mode: str) -> str:
    return mode if mode in MODES else OFF


# ------------------------------------------------------------------ numbers ---
_SPACE = " \t\r\n"


def parse_number(text: str) -> Optional[float]:
    """A plain decimal number ("-6.48", "+3", ".5", "−2.1"): an optional sign, digits and
    at most one point; None for anything else (no exponent, no "nan", no words)."""
    s = text.strip(_SPACE).replace("−", "-")
    body = s[1:] if s[:1] in ("+", "-") else s
    if not body or len(body) > 24 or body.count(".") > 1:
        return None
    if not all(c in "0123456789." for c in body) or not any(c in "0123456789" for c in body):
        return None
    return float(s)


def parse_gain(text: str) -> Optional[float]:
    """A gain tag in dB: "-6.48 dB", "+3.20dB", "-6.48" (None when it is not one, or is
    beyond ±100 dB)."""
    s = text.strip(_SPACE)
    if s[-2:] in ("dB", "db", "DB", "Db"):
        s = s[:-2]
    v = parse_number(s)
    return v if v is not None and -100.0 <= v <= 100.0 else None


def parse_peak(text: str) -> Optional[float]:
    """A peak tag (1.0 = full scale; None when it is not a number above 0)."""
    v = parse_number(text)
    return v if v is not None and 0.0 < v <= 100.0 else None


def parse_r128(text: str) -> Optional[float]:
    """An R128_*_GAIN tag (a whole number of 1/256 dB towards −23 LUFS) as a ReplayGain dB."""
    s = text.strip(_SPACE)
    body = s[1:] if s[:1] in ("+", "-") else s
    if not body or len(body) > 6 or not all(c in "0123456789" for c in body):
        return None
    return int(s) / 256.0 + R128_OFFSET_DB


def round2(x: float) -> float:
    """Rounded to two decimals (halves up), the same way in both versions."""
    return math.floor(x * 100.0 + 0.5) / 100.0


def floor2(x: float) -> float:
    """Rounded down to two decimals (after rounding to four, so that 5.4799999 counts as 5.48)."""
    return math.floor(math.floor(x * 10000.0 + 0.5) / 100.0) / 100.0


def db_of_peak(peak: float) -> float:
    """A linear peak (1.0 = full scale) in dBFS."""
    return 20.0 * math.log10(peak)


def fmt_db(db: float) -> str:
    """'−6.48 dB', '+2.00 dB', '0.00 dB' (as the Playback info writes gains)."""
    return ("−" if db < -0.005 else "+" if db > 0.005 else "") + f"{abs(db):.2f} dB"


# --------------------------------------------------------------------- tags ---
@dataclass(frozen=True)
class TagGain:
    """What a song's tags say (None: not there, or not a number)."""
    track_gain: Optional[float] = None
    track_peak: Optional[float] = None    # linear, 1.0 = full scale
    album_gain: Optional[float] = None
    album_peak: Optional[float] = None

    @property
    def any(self) -> bool:
        return self.track_gain is not None or self.album_gain is not None


def _lower(text: str) -> str:
    return "".join(chr(ord(c) + 32) if "A" <= c <= "Z" else c for c in text)


def from_tags(tags: Mapping[str, str], stream_tags: Optional[Mapping[str, str]] = None) -> TagGain:
    """The gains and peaks in a file's tags (and, for what those lack, its audio stream's):
    the REPLAYGAIN_* tags in any case, else the R128_*_GAIN ones."""
    maps = []
    for m in (tags, stream_tags or {}):
        low: Dict[str, str] = {}
        for k in sorted(k for k in m if isinstance(k, str) and isinstance(m[k], str)):
            low.setdefault(_lower(k), m[k])   # sorted: of "Tag" and "TAG" the same one wins in both versions
        maps.append(low)

    def find(name: str, parse) -> Optional[float]:
        for m in maps:
            if name in m:
                v = parse(m[name])
                if v is not None:
                    return v
        return None

    def gain(kind: str) -> Optional[float]:
        v = find(f"replaygain_{kind}_gain", parse_gain)
        return v if v is not None else find(f"r128_{kind}_gain", parse_r128)

    return TagGain(gain("track"), find("replaygain_track_peak", parse_peak), gain("album"),
                   find("replaygain_album_peak", parse_peak))


def tags_command(path: str) -> List[str]:
    from .probe import tool

    return [tool("ffprobe"), "-v", "error", "-select_streams", "a:0", "-show_entries", "format_tags:stream_tags",
            "-of", "json", path]


def tags_of_probe(text: str) -> TagGain:
    """`from_tags()` of what `tags_command()` printed."""
    try:
        data = json.loads(text)
    except ValueError:
        return TagGain()
    if not isinstance(data, dict):
        return TagGain()
    fmt = data.get("format")
    file_tags = fmt.get("tags") if isinstance(fmt, dict) else None
    streams = data.get("streams")
    first = streams[0] if isinstance(streams, list) and streams and isinstance(streams[0], dict) else {}
    stream_tags = first.get("tags")
    return from_tags(file_tags if isinstance(file_tags, dict) else {},
                     stream_tags if isinstance(stream_tags, dict) else {})


def read_tags(path: str) -> TagGain:
    """The ReplayGain tags of a file (ffprobe); nothing when it cannot be read."""
    from .probe import _no_window

    try:
        out = subprocess.run(tags_command(path), capture_output=True, timeout=60, stdin=subprocess.DEVNULL,
                             **_no_window())
    except (OSError, subprocess.TimeoutExpired):
        return TagGain()
    if out.returncode != 0:
        return TagGain()
    return tags_of_probe(out.stdout.decode("utf-8", "replace"))


# ------------------------------------------------------------- measurements ---
@dataclass(frozen=True)
class Measured:
    """What the player measured: the integrated loudness (LUFS), the true peak (dBFS,
    None when FFmpeg gave none) and the length measured (seconds)."""
    lufs: float
    peak_db: Optional[float] = None
    duration: float = 0.0

    @property
    def silent(self) -> bool:
        return not self.lufs > SILENCE_LUFS


def gain_from_loudness(lufs: float) -> Optional[float]:
    """−18 LUFS minus the loudness; None for silence (nothing to bring to a level)."""
    if not lufs > SILENCE_LUFS:
        return None
    return round2(REFERENCE_LUFS - lufs)


def album_measured(songs: Iterable[Measured]) -> Optional[Measured]:
    """An album from its measured songs: the mean power, each song weighted by its length
    (songs without a length count as the others' average, silent songs not at all), the
    highest peak, and the lengths together.  None when no song has a loudness."""
    good = [s for s in songs if not s.silent]
    if not good:
        return None
    lengths = [s.duration for s in good if s.duration > 0]
    default = sum(lengths) / len(lengths) if lengths else 1.0
    total = power = 0.0
    for s in good:
        w = s.duration if s.duration > 0 else default
        total += w
        power += w * 10.0 ** (s.lufs / 10.0)
    peaks = [s.peak_db for s in good if s.peak_db is not None]
    return Measured(round2(10.0 * math.log10(power / total)), max(peaks) if peaks else None,
                    round2(sum(lengths)))


@dataclass(frozen=True)
class Known:
    """Everything known about a song's loudness."""
    tags: TagGain = field(default_factory=TagGain)
    measured: Optional[Measured] = None     # the song
    album: Optional[Measured] = None        # its album (`album_measured()`)


@dataclass(frozen=True)
class Applied:
    """The gain a song is played with: `gain_db` (what FFmpeg applies), whether it is the
    "track" or the "album" gain, where it came from (TAGS or MEASURED), the pre-amp it
    includes, and what it was before "Prevent clipping" lowered it (None: not lowered)."""
    gain_db: float
    kind: str = "track"
    source: str = TAGS
    preamp_db: float = 0.0
    lowered_from: Optional[float] = None
    fallback: bool = False                  # Album was asked for, but only a track gain is known


def choose(mode: str, known: Optional[Known], preamp_db: float = 0.0, prevent_clipping: bool = True
           ) -> Optional[Applied]:
    """The gain for a song, or None (the setting is off, or nothing is known)."""
    if mode not in (TRACK, ALBUM) or known is None:
        return None
    t = known.tags
    track_peak = db_of_peak(t.track_peak) if t.track_peak is not None else None
    album_peak = db_of_peak(t.album_peak) if t.album_peak is not None else track_peak
    found: Optional[Tuple[float, Optional[float], str, str]] = None
    if mode == ALBUM and t.album_gain is not None:
        found = (t.album_gain, album_peak, "album", TAGS)
    elif t.track_gain is not None:
        found = (t.track_gain, track_peak, "track", TAGS)
    elif t.album_gain is not None:          # Track was asked for, but the tags hold only the album's
        found = (t.album_gain, album_peak, "album", TAGS)
    if found is None:
        album_gain = gain_from_loudness(known.album.lufs) if known.album is not None else None
        song_gain = gain_from_loudness(known.measured.lufs) if known.measured is not None else None
        if mode == ALBUM and album_gain is not None:
            found = (album_gain, known.album.peak_db, "album", MEASURED)  # type: ignore[union-attr]
        elif song_gain is not None:
            found = (song_gain, known.measured.peak_db, "track", MEASURED)  # type: ignore[union-attr]
    if found is None:
        return None
    base, peak_db, kind, source = found
    pre = float(preamp_db)
    pre = 0.0 if pre != pre else max(PREAMP_MIN_DB, min(PREAMP_MAX_DB, pre))
    gain = round2(max(MIN_GAIN_DB, min(MAX_GAIN_DB, base + pre)))
    lowered = None
    if prevent_clipping and peak_db is not None:
        limit = floor2(-peak_db)
        if gain > limit:
            lowered, gain = gain, max(MIN_GAIN_DB, limit)
    return Applied(gain, kind, source, round2(pre), lowered, mode == ALBUM and kind == "track")


def volume_filter(applied: Optional[Applied]) -> Optional[str]:
    """The FFmpeg filter that applies the gain (in double precision), the first of a
    song's chain; None when there is nothing to apply (no gain, or exactly 0 dB)."""
    if applied is None or abs(applied.gain_db) < 0.005:
        return None
    return f"volume={applied.gain_db:.2f}dB:precision=double"


def changes(applied: Optional[Applied]) -> bool:
    """Whether the gain changes the song's samples."""
    return volume_filter(applied) is not None


def row_text(mode: str, applied: Optional[Applied], playing: bool = True) -> str:
    """The Playback info's ReplayGain row: "Off", "Track gain −6.48 dB (from the song's
    tags)", "Album gain −5.10 dB (measured by the player)", "No gain known for this song
    yet"; more sentences say what else happened to the gain."""
    if mode not in (TRACK, ALBUM):
        return OFF
    if not playing:
        return NOT_PLAYING
    if applied is None:
        return NOT_KNOWN
    head = f"{'Album' if applied.kind == 'album' else 'Track'} gain {fmt_db(applied.gain_db)} " \
           f"({SOURCE_TEXT.get(applied.source, applied.source)})"
    more = []
    if applied.fallback:
        more.append(NO_ALBUM_GAIN)
    if abs(applied.preamp_db) >= 0.005:
        more.append(f"The pre-amp of {fmt_db(applied.preamp_db)} is included.")
    if applied.lowered_from is not None:
        more.append(f"Lowered from {fmt_db(applied.lowered_from)} to prevent clipping.")
    return head if not more else head + ". " + " ".join(more)


# ----------------------------------------------------------- FFmpeg's meter ---
@dataclass(frozen=True)
class Meter:
    """What this FFmpeg's ebur128 filter can do."""
    present: bool = False
    peak: bool = False         # the option peak=true (the true peak)
    quiet: bool = False        # framelog=quiet (else "verbose" keeps the per-frame lines away)


def meter_of_help(text: str) -> Meter:
    """`Meter` from what `ffmpeg -h filter=ebur128` prints."""
    if "ebur128 AVOptions" not in text:
        return Meter()
    lines = [ln.split() for ln in text.splitlines()]
    words = {ln[0] for ln in lines if ln}
    return Meter(True, "peak" in words and "true" in words, "framelog" in words and "quiet" in words)


_METER: Dict[str, Meter] = {}
_METER_LOCK = threading.Lock()


def meter() -> Meter:
    """The ebur128 filter of the FFmpeg in use (asked once)."""
    from .probe import _no_window, tool

    exe = tool("ffmpeg")
    with _METER_LOCK:
        if exe not in _METER:
            try:
                out = subprocess.run([exe, "-hide_banner", "-h", "filter=ebur128"], capture_output=True, timeout=30,
                                     stdin=subprocess.DEVNULL, **_no_window()).stdout.decode("utf-8", "replace")
            except (OSError, subprocess.TimeoutExpired):
                out = ""
            _METER[exe] = meter_of_help(out)
        return _METER[exe]


def measure_filter(m: Meter, channels: int = 2) -> str:
    """The filter chain that measures a song: a mono song is copied to both channels first
    (as it is played), then ebur128 with what this FFmpeg has; without its true peak,
    volumedetect gives the highest sample."""
    parts = ["pan=stereo|c0=c0|c1=c0"] if channels == 1 else []
    opts = [f"framelog={'quiet' if m.quiet else 'verbose'}"]
    if m.peak:
        opts.insert(0, "peak=true")
    parts.append("ebur128=" + ":".join(opts))
    if not m.peak:
        parts.append("volumedetect")
    return ",".join(parts)


def measure_command(path: str, m: Meter, channels: int = 2) -> List[str]:
    from .probe import tool

    return [tool("ffmpeg"), "-hide_banner", "-nostdin", "-nostats", "-v", "info", "-threads", "1", "-i", path,
            "-map", "0:a:0", "-vn", "-af", measure_filter(m, channels), "-f", "null", "-"]


def _level(token: str) -> Optional[float]:
    """A level FFmpeg printed ("-23.4", "-inf", "nan"): None unless it is a finite number."""
    return parse_number(token)


def parse_measurement(log: str) -> Optional[Tuple[float, Optional[float]]]:
    """(integrated loudness in LUFS, peak in dBFS or None) from FFmpeg's log: the last
    ebur128 "Summary:" with its "I: … LUFS" line and, under "True peak:" (or "Sample
    peak:"), its "Peak: … dBFS" line; without one, volumedetect's "max_volume: … dB".
    None when the log holds no summary.  A loudness that is not a number (silence gives
    "-inf" in some versions) counts as `SILENCE_LUFS`."""
    lines = log.replace("\r", "\n").split("\n")
    start = -1
    for i, ln in enumerate(lines):
        if "Summary:" in ln:
            start = i
    if start < 0:
        return None
    lufs: Optional[float] = None
    have_lufs = False
    peak: Optional[float] = None
    for ln in lines[start + 1:]:
        words = ln.split()
        if len(words) >= 3 and words[0] == "I:" and words[2] == "LUFS" and not have_lufs:
            lufs, have_lufs = _level(words[1]), True
        elif len(words) >= 3 and words[0] == "Peak:" and words[2] == "dBFS" and peak is None:
            peak = _level(words[1])
    if not have_lufs:
        return None
    if peak is None:
        for ln in lines:
            words = ln.split()
            if "max_volume:" in words:
                at = words.index("max_volume:")
                if at + 2 < len(words) and words[at + 2] == "dB":
                    peak = _level(words[at + 1])
    if lufs is None or lufs < SILENCE_LUFS:
        lufs = SILENCE_LUFS
    return lufs, peak


class MeasureError(Exception):
    """A song could not be measured (the message is a full sentence)."""


NO_METER = "This FFmpeg has no ebur128 filter, so the player cannot measure loudness itself."


def measure(path: str, duration: float = 0.0, channels: int = 2) -> Measured:
    """Measure a whole song with FFmpeg, below normal priority (MeasureError)."""
    from .moods import _low_priority

    m = meter()
    if not m.present:
        raise MeasureError(NO_METER)
    cmd, kw = _low_priority(measure_command(path, m, channels))
    with tempfile.TemporaryFile() as err:
        try:
            proc = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=err, stdin=subprocess.DEVNULL, **kw)
        except OSError as exc:
            raise MeasureError(f"FFmpeg could not be started: {exc}") from exc
        err.seek(0)
        log = err.read().decode("utf-8", "replace")
    got = parse_measurement(log) if proc.returncode == 0 else None
    if got is None:
        last = [ln for ln in log.strip().splitlines() if ln.strip()]
        exc = MeasureError(f"The song could not be measured: {last[-1].strip() if last else 'no result'}")
        exc.output = log  # (the whole of FFmpeg's output, for the log: run_measurement())
        raise exc
    return Measured(got[0], got[1], round2(max(0.0, float(duration or 0.0))))


# ---------------------------------------------------------------- the table ---
_TABLE = ("CREATE TABLE IF NOT EXISTS loudness (path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, lufs REAL, "
          "peak_db REAL, duration REAL, tagged INTEGER, version INTEGER)")


class LoudnessStore:
    """The table `loudness` of library.sqlite: one row per song looked at (path, size,
    mtime_ns, lufs, peak_db, duration, tagged, version).  A song whose tags hold a gain is
    not measured: its row has `tagged` 1 and no loudness.  One per thread."""

    def __init__(self, path: Optional[str] = None):
        from .musiclib import default_path

        self.path = path or default_path()
        os.makedirs(os.path.dirname(os.path.abspath(self.path)), exist_ok=True)
        self.db = sqlite3.connect(self.path, timeout=30)
        self.db.execute(_TABLE)
        self.db.commit()

    def close(self) -> None:
        self.db.close()

    def put(self, path: str, size: int, mtime_ns: int, m: Optional[Measured]) -> None:
        """Keep a measurement; `m` None: the song has a gain in its tags and was not measured."""
        row = (path, int(size), int(mtime_ns), None if m is None else float(m.lufs),
               None if m is None or m.peak_db is None else float(m.peak_db),
               0.0 if m is None else float(m.duration), 1 if m is None else 0, MEASURE_VERSION)
        self.db.execute("INSERT OR REPLACE INTO loudness VALUES (?, ?, ?, ?, ?, ?, ?, ?)", row)
        self.db.commit()

    def get(self, path: str) -> Optional[Measured]:
        row = self.db.execute("SELECT lufs, peak_db, duration FROM loudness WHERE path = ? AND tagged = 0",
                              (path,)).fetchone()
        return _measured_of_row(row) if row else None

    def all(self) -> Dict[str, Measured]:
        """Every measured song."""
        out = {}
        for r in self.db.execute("SELECT path, lufs, peak_db, duration FROM loudness WHERE tagged = 0"):
            m = _measured_of_row(r[1:])
            if m is not None:
                out[r[0]] = m
        return out

    def todo(self, tracks: Iterable) -> list:
        """The tracks (musiclib.Track) not looked at yet, changed since, or looked at by
        another MEASURE_VERSION, in the order given."""
        known = {p: (s, m, v) for p, s, m, v in self.db.execute("SELECT path, size, mtime_ns, version FROM loudness")}
        return [t for t in tracks if known.get(t.path) != (t.size, t.mtime_ns, MEASURE_VERSION)]

    def counts(self) -> Tuple[int, int]:
        """(songs measured, songs left alone because their tags hold a gain)."""
        row = self.db.execute("SELECT SUM(tagged = 0), SUM(tagged = 1) FROM loudness").fetchone()
        return int(row[0] or 0), int(row[1] or 0)

    def forget(self) -> int:
        n = self.db.execute("DELETE FROM loudness").rowcount
        self.db.commit()
        return n


def _measured_of_row(row) -> Optional[Measured]:
    lufs, peak_db, duration = row
    if lufs is None:
        return None
    return Measured(float(lufs), None if peak_db is None else float(peak_db), float(duration or 0.0))


# ------------------------------------------------------ the background job ---
PAUSE_S = 0.05  # between two songs, so the job stays in the background


def run_measurement(tracks: Sequence, store: LoudnessStore, stop: Optional[threading.Event] = None,
                    progress: Optional[Callable[[int, int, str, Optional[Measured]], None]] = None,
                    pause: float = PAUSE_S, measure_song: Optional[Callable[[str, float, int], Measured]] = None,
                    tags_of: Callable[[str], TagGain] = read_tags) -> Tuple[int, int, int]:
    """Look at the tracks that need it, one at a time: a song whose tags hold a gain is
    only noted, every other one is measured and its result saved at once.
    `progress(done, total, path, measured)` after each song (measured None for a tagged
    song and for one that could not be measured: that one is tried again next time).
    Returns (measured, tagged, failed)."""
    measure_song = measure_song or measure
    todo = store.todo(tracks)
    done = tagged = failed = 0
    for i, t in enumerate(todo):
        if stop is not None and stop.is_set():
            break
        m: Optional[Measured] = None
        try:
            if tags_of(t.path).any:
                store.put(t.path, t.size, t.mtime_ns, None)
                tagged += 1
            else:
                m = measure_song(t.path, float(t.duration or 0.0), int(getattr(t, "channels", 2) or 2))
                store.put(t.path, t.size, t.mtime_ns, m)
                done += 1
        except Exception as exc:  # noqa: BLE001 - MeasureError, sqlite3.Error…: one bad file never stops the job
            from . import applog

            applog.failure("loudness", f"{t.path} could not be measured", exc)
            m = None
            failed += 1
        if progress is not None:
            progress(i + 1, len(todo), t.path, m)
        if pause > 0 and not (stop is not None and stop.is_set()):
            time.sleep(pause)
    return done, tagged, failed


__all__ = ["OFF", "TRACK", "ALBUM", "MODES", "REFERENCE_LUFS", "TagGain", "Measured", "Known", "Applied", "Meter",
           "parse_gain", "parse_peak", "parse_r128", "from_tags", "read_tags", "tags_of_probe", "gain_from_loudness",
           "album_measured", "choose", "volume_filter", "changes", "row_text", "fmt_db", "meter", "meter_of_help",
           "measure_filter", "measure_command", "parse_measurement", "measure", "MeasureError", "LoudnessStore",
           "run_measurement", "clean_mode", "NOT_KNOWN", "NOT_PLAYING", "CHANGES", "NO_METER"]
