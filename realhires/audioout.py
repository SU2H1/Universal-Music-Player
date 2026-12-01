"""Resampling quality, a fixed output rate and the output format (2.5): the
decisions and the texts, shared by both players.

* ``resampler_quality`` ("Standard", "High", "Very high"): the FFmpeg resampler
  of a song that does not play at its own rate: soxr with a precision of 20, 28
  or 33 bits, or, in an FFmpeg built without soxr, its own resampler with a
  32-, 64- or 128-tap filter (`resample_filter()`).
* ``resample_to``: "Only when the device needs it", or a rate every song is
  converted to when the device takes it (`fixed_rate()`, `fixed_usable()`).
* ``output_format`` ("32-bit float", "16-bit", "24-bit", "32-bit"): the sample
  format the device is opened with where it offers it, else the nearest one it
  has (`pick_format()`), which `format_note()` says.
* `exact_fit()`: whether a song's own integers fit an integer format unchanged
  (then, without processing and at full volume, they are not dithered; otherwise they
  are, on the normal path and with bit-perfect playback alike).
* The Playback info window's texts: `resampling_text()`, `status()` (the
  Bit-perfect line with everything that changes the samples), and which of its
  controls cannot apply and why (`volume_control()`, `format_control()`,
  `dither_control()`).

No sound code here; the engines are ``realhires/player.py`` and
``rust/crates/gui/src/audio.rs``.  The Rust core module ``audioout.rs`` gives
the same answers (vectors ``python_audioout.json``).
"""

from __future__ import annotations

from typing import List, Optional, Sequence, Tuple

from . import bitperfect as bp

QUALITIES = ("Standard", "High", "Very high")     # the choices of `resampler_quality`
DEFAULT_QUALITY = "High"
SOXR_PRECISION = {"Standard": 20, "High": 28, "Very high": 33}
SWR_FILTER_SIZE = {"Standard": 32, "High": 64, "Very high": 128}

RESAMPLE_AUTO = "Only when the device needs it"
RESAMPLE_RATES = (44100, 48000, 88200, 96000, 176400, 192000)
RESAMPLE_CHOICES = (RESAMPLE_AUTO,) + tuple(bp.fmt_khz(r) for r in RESAMPLE_RATES)   # of `resample_to`

FLOAT32 = "32-bit float"
OUTPUT_FORMATS = (FLOAT32, "16-bit", "24-bit", "32-bit")     # the choices of `output_format`
_FORMAT_OF = {FLOAT32: bp.F32, "16-bit": bp.I16, "24-bit": bp.I24, "32-bit": bp.I32}
_NAME_OF = {bp.F32: "32-bit float", bp.I16: "16-bit", bp.I24: "24-bit", bp.I32: "32-bit"}
# when the device lacks the format asked for: the next larger integers, then float, then smaller ones
_NEAREST = {bp.I16: (bp.I16, bp.I24, bp.I32, bp.F32), bp.I24: (bp.I24, bp.I32, bp.F32, bp.I16),
            bp.I32: (bp.I32, bp.F32, bp.I24, bp.I16), bp.F32: (bp.F32, bp.I32, bp.I24, bp.I16)}

FIXED_CHANGES = "The song is resampled to {rate} as set in Settings, so the samples are changed."
VOLUME_OFF = "Not used with bit-perfect playback: set the volume on your amplifier or DAC."
FORMAT_OFF = "Bit-perfect playback chooses the format: the song's own where the device has it."
DITHER_OFF = "Only used when the output format is 16-, 24- or 32-bit."


def clean_quality(quality: str) -> str:
    return quality if quality in QUALITIES else DEFAULT_QUALITY


# --------------------------------------------------------------- resampling ---
def resample_filter(out_rate: int, quality: str = DEFAULT_QUALITY, soxr: bool = True) -> str:
    """The FFmpeg filter that converts a song to `out_rate`."""
    q = clean_quality(quality)
    if soxr:
        return f"aresample={out_rate}:resampler=soxr:precision={SOXR_PRECISION[q]}"
    return f"aresample={out_rate}:filter_size={SWR_FILTER_SIZE[q]}"


def fixed_rate(setting: str) -> int:
    """The rate of a `resample_to` value in Hz; 0 for "Only when the device needs it"."""
    for choice, rate in zip(RESAMPLE_CHOICES[1:], RESAMPLE_RATES):
        if setting == choice:
            return rate
    return 0


def fixed_usable(fixed: int, device_rates: Sequence[int]) -> bool:
    """Whether a device that runs at `device_rates` ([] or a 0 in it: any rate) takes the fixed rate."""
    return fixed > 0 and (not device_rates or 0 in device_rates or fixed in device_rates)


def resampler_label(soxr: bool) -> str:
    return "soxr" if soxr else "FFmpeg's resampler"


def resampling_text(song_rate: int, out_rate: int, soxr: bool = True, quality: str = DEFAULT_QUALITY,
                    fixed: int = 0) -> str:
    """The Playback info's Resampling row.  `fixed`: the rate chosen in `resample_to` (0: none)."""
    if not song_rate or not out_rate:
        return "—"
    refused = (f" The device cannot run at {bp.fmt_khz(fixed)}, so the rate chosen in Settings is not used."
               if fixed and fixed != out_rate else "")
    if song_rate == out_rate:
        if fixed == out_rate:
            return f"None: the song already has the rate chosen in Settings, {bp.fmt_khz(out_rate)}"
        return "None: the device runs at the song's rate" + ("." + refused if refused else "")
    text = (f"From {bp.fmt_khz(song_rate)} to {bp.fmt_khz(out_rate)} ({resampler_label(soxr)}, "
            f"{clean_quality(quality)} quality)")
    if fixed == out_rate:
        return text + ". This rate is chosen in Settings."
    return text + ("." + refused if refused else "")


# ------------------------------------------------------------ output format ---
def wanted_format(setting: str) -> str:
    """The sample format of an `output_format` value (`bitperfect.F32`, I16, I24 or I32)."""
    return _FORMAT_OF.get(setting, bp.F32)


def pick_format(wanted: str, offered: Sequence[str]) -> str:
    """The format the device is opened with: the one asked for when the device offers it
    (or says nothing: []), else the nearest it offers."""
    order = _NEAREST.get(wanted, _NEAREST[bp.F32])
    have = [f for f in offered if f in bp.FORMATS]
    if not have:
        return order[0]
    return next((f for f in order if f in have), order[0])


def format_note(wanted: str, got: str) -> str:
    """Why the device does not get the format asked for ("" when it does)."""
    if wanted == got or wanted not in _NAME_OF or got not in _NAME_OF:
        return ""
    return f"The device has no {_NAME_OF[wanted]} format, so {_NAME_OF[got]} is used."


def exact_fit(song: bp.Song, fmt: str) -> bool:
    """Whether the song's samples are integers that the format holds unchanged."""
    bits = song.bits if song.bits > 0 and not song.is_float and not song.is_lossy else 0
    return fmt in bp.CONTAINER_BITS and 0 < bits <= min(bp.CONTAINER_BITS[fmt], 24) and song.channels <= 2


# --------------------------------------------------- the Playback info window ---
def status(song: Optional[bp.Song], plan: Optional[bp.Plan], access: str = bp.DIRECT, device: str = "",
           enabled: bool = True, eq_on: bool = False, more: Sequence[str] = ()) -> str:
    """The Bit-perfect line: `bitperfect.status()`, and with `more` (other things that
    change the samples: ReplayGain, a fixed rate, later the DSP chain) "No: " with every
    reason, and what the device still does when the plan itself has no reason."""
    more = [m for m in more if m]
    if not more or not enabled or song is None or plan is None:
        return bp.status(song, plan, access, device, enabled, eq_on)
    reasons: List[str] = list(plan.reasons)
    if eq_on:
        reasons.append(bp.EQ_ON)
    reasons += more
    if not plan.reasons:
        reasons.append(bp.still_runs(plan.rate, access, device))
    if song.is_lossy:
        reasons.append(bp.LOSSY_NOTE)
    return "No: " + " ".join(reasons)


def fixed_reason(song_rate: int, out_rate: int, fixed: int) -> str:
    """The Bit-perfect line's reason when the rate chosen in Settings resamples the song ("" otherwise)."""
    if fixed and fixed == out_rate and song_rate and song_rate != out_rate:
        return FIXED_CHANGES.replace("{rate}", bp.fmt_khz(fixed))
    return ""


def volume_control(bit_perfect: bool) -> Tuple[bool, str]:
    """(whether the volume can be set, why not)."""
    return (False, VOLUME_OFF) if bit_perfect else (True, "")


def format_control(bit_perfect: bool) -> Tuple[bool, str]:
    return (False, FORMAT_OFF) if bit_perfect else (True, "")


def dither_control(output_format: str, bit_perfect: bool, in_use: str = "") -> Tuple[bool, str]:
    """Dither applies when the app itself may convert to integers: a device opened with
    integers, or bit-perfect playback (whose device often takes integers).  `in_use` is
    the format the device runs with now (`bitperfect.F32`, I16, I24 or I32): a device
    without a float format gets integers even when `output_format` asks for float.  While
    no device is open ("" or an unknown name), the format `output_format` asks for counts."""
    fmt = in_use if in_use in bp.FORMATS else wanted_format(output_format)
    if bit_perfect or fmt != bp.F32:
        return True, ""
    return False, DITHER_OFF


__all__ = ["QUALITIES", "DEFAULT_QUALITY", "RESAMPLE_AUTO", "RESAMPLE_RATES", "RESAMPLE_CHOICES", "OUTPUT_FORMATS",
           "FLOAT32", "resample_filter", "fixed_rate", "fixed_usable", "resampling_text", "wanted_format",
           "pick_format", "format_note", "exact_fit", "status", "fixed_reason", "volume_control", "format_control",
           "dither_control", "clean_quality", "resampler_label"]
