"""DSP components and the DSP chain (2.5, docs/player-spec.md "11a" and "11b").

A **component** is a description, not code: an id, a name, an author, a description,
parameters and an FFmpeg audio-filter template with ``{key}`` placeholders.  The
components that are switched on form the **chain**, which both apps run inside the
song's FFmpeg decode (``-af``), after ReplayGain and the equalizer::

    {"format": "universal-music-player-component", "version": 1, "type": "dsp",
     "id": "ann.presence", "name": "Vocal presence", "author": "Ann",
     "description": "Lifts voices a little.", "homepage": "https://example.org",
     "params": [{"key": "gain", "label": "Boost", "kind": "number", "min": 0, "max": 8,
                 "step": 0.5, "default": 3, "unit": "dB"}],
     "filter": "equalizer=f=3000:g={gain}:w=1.2"}

A component file comes from a stranger, so `check_component()` makes sure it can do
nothing but process samples:

* the template is parsed into filters, options and values (`parse_template()`) and
  the filter text FFmpeg gets is written again from that parse (`render()`), so
  nothing of the file is passed on as text except names from this module's tables;
* only the filters of `ALLOWED_FILTERS` and only the options listed there can be
  used: sample-processing filters that read no file, load no library, open no device
  or network, run no command, and do not change a song's timing (only ``aecho``
  changes its length: the tail of its echo, at most `ECHO_MAX_MS`, follows the
  song's last sample);
* every option has limits (no gain above +12 dB, frequencies within the audible
  band), which the literal values and the parameters' ranges must keep;
* a parameter's value is always a number this module formats itself (`fmt()`), or
  one of the words the option knows; a frequency is never above 45 % of the playing
  sample rate (`NYQUIST_PART`), where a filter would become unstable.

The chain is kept in ``player.json`` under ``dsp`` (`clean_state()`):
``{"on", "chain": [{"id", "on", "params"}], "presets": [{"name", "chain"}], "vst"}``
(``vst``: the VST plugins of item 11c, cleaned by `clean_vst()`).  The components folder
(`components_folder()`: "components" in `store.data_dir()`, or
``$REALHIRES_COMPONENTS``) holds one .json file per third-party component, read in
file-name order (`load_components()`); chain presets are exported and imported as
``universal-music-player-dsp-chain`` files.  The Rust version
(`rust/crates/core/src/dspchain.rs`) gives the same answers and writes the same bytes
(vectors `python_dspchain.json`, from `rust/tools/gen_dspchain_vectors.py`).
"""

from __future__ import annotations

import json
import math
import os
import re
import subprocess
import tempfile
from typing import Dict, Iterable, List, Optional, Sequence, Set, Tuple

COMPONENTS_ENV = "REALHIRES_COMPONENTS"
FOLDER_NAME = "components"
COMPONENT_FORMAT = "universal-music-player-component"
COMPONENT_VERSION = 1
COMPONENT_TYPE = "dsp"
CHAIN_FORMAT = "universal-music-player-dsp-chain"
CHAIN_VERSION = 1
BUILTIN_PREFIX = "builtin."

MAX_CHAIN = 16            # entries of the chain
MAX_PRESETS = 100         # chain presets kept in player.json
MAX_FILE_BYTES = 1 << 20
MAX_ID = 64
MAX_NAME = 60             # characters of a component's name
MAX_PRESET_NAME = 80
MAX_AUTHOR = 80
MAX_DESCRIPTION = 400
MAX_HOMEPAGE = 200
MAX_LABEL = 40            # a parameter's or a choice's label
MAX_UNIT = 8
MAX_PARAMS = 16
MAX_CHOICES = 32
MAX_FILTERS = 8           # filters in one component's template
MAX_FILTER_CHARS = 1000
MAX_WORD = 24
MAX_NUMBER = 1e9          # no number of a component is larger
SHOWN_CHARS = 60          # how much of a wrong name a message repeats
NYQUIST_PART = 0.45       # a frequency is at most this part of the sample rate
GAIN_MAX = 4.0            # the largest factor a gain option takes (+12 dB)
PAN_GAIN_MAX = 4.0
ECHO_MAX_MS = 1000.0      # the longest echo delay (aecho adds this much after a song's end)
MAX_VST = 16              # VST plugins (11c)
MAX_VST_PARAMS = 1024     # parameter values kept per plugin
MAX_VST_CHUNK = 2_000_000  # characters of a plugin's chunk (base64)
MAX_VST_PATH = 4096
MAX_VST_NAME = 64
# what the chain's filter text starts with: its filters work on 64-bit floats (so nothing
# is rounded or clipped between them) and on stereo (a song with more channels is mixed
# down first, as `-ac 2` would do at the end)
PREFIX = "aformat=sample_fmts=dbl:channel_layouts=stereo"


# -------------------------------------------------------- allowed filters ---
def _num(lo: float, hi: float) -> tuple:
    return ("num", float(lo), float(hi))


def _int(lo: float, hi: float) -> tuple:
    return ("int", float(lo), float(hi))


def _freq(lo: float, hi: float) -> tuple:
    """A frequency in Hz: never above NYQUIST_PART of the sample rate when rendered."""
    return ("freq", float(lo), float(hi))


def _gain(lo: float, hi: float) -> tuple:
    """A factor (1 = unchanged), which a template may also write in dB ("-6dB", "{gain}dB")."""
    return ("gain", float(lo), float(hi))


def _word(*words: str) -> tuple:
    return ("word",) + words


def _both(options: dict, pairs: Sequence[Tuple[str, str]]) -> dict:
    """`options` with FFmpeg's short names too (("f", "frequency")...)."""
    out = dict(options)
    for short, long_name in pairs:
        out[short] = options[long_name]
    return out


_F = _freq(10, 20000)
_MIX = _num(0, 1)
_LEVEL = _gain(0.015625, GAIN_MAX)
_DB = _num(-30, 12)      # the gain of a shelf or a peak, in dB
_ONOFF = _int(0, 1)
_BQ = (("f", "frequency"), ("w", "width"), ("m", "mix"))


def _shelf() -> dict:
    return _both({"frequency": _F, "gain": _DB, "width": _num(0.1, 0.71), "poles": _int(1, 2), "mix": _MIX},
                 _BQ + (("g", "gain"), ("p", "poles")))


def _pass() -> dict:
    return _both({"frequency": _F, "width": _num(0.1, 1.5), "poles": _int(1, 2), "mix": _MIX}, _BQ + (("p", "poles"),))


def _band() -> dict:
    return _both({"frequency": _F, "width": _num(0.1, 30), "mix": _MIX}, _BQ)


# name → (options, fixed, ensure).  `options`: option name → what its value may be.
# `fixed`: options the player always adds (a template cannot set them).  `ensure`:
# ((names), "name=value") added when the template sets none of `names`.
# The width of the biquad filters is always a Q (FFmpeg's default width type), limited
# so that a shelf never overshoots its gain and no other filter resonates by more than
# a few dB.
ALLOWED_FILTERS: Dict[str, tuple] = {
    "volume": ({"volume": _gain(0, GAIN_MAX)}, ("precision=double",), ()),
    "bass": (_shelf(), (), ()),
    "lowshelf": (_shelf(), (), ()),
    "treble": (_shelf(), (), ()),
    "highshelf": (_shelf(), (), ()),
    "tiltshelf": (_both({"frequency": _F, "gain": _num(-12, 12), "width": _num(0.1, 0.71), "poles": _int(1, 2),
                         "mix": _MIX}, _BQ + (("g", "gain"), ("p", "poles"))), (), ()),
    "equalizer": (_both({"frequency": _F, "gain": _DB, "width": _num(0.1, 30), "mix": _MIX}, _BQ + (("g", "gain"),)),
                  (), ()),
    "highpass": (_pass(), (), ()),
    "lowpass": (_pass(), (), ()),
    "bandpass": (_band(), (), ()),
    "bandreject": (_band(), (), ()),
    "allpass": (_both({"frequency": _F, "width": _num(0.1, 10), "mix": _MIX, "order": _int(1, 2)},
                      _BQ + (("o", "order"),)), (), ()),
    "crossfeed": ({"strength": _num(0, 1), "range": _num(0, 1), "slope": _num(0.01, 1), "level_in": _gain(0, 1),
                   "level_out": _gain(0, 1)}, (), ()),
    "extrastereo": ({"m": _num(0, 4), "c": _ONOFF}, (), ()),
    "stereotools": ({"level_in": _LEVEL, "level_out": _LEVEL, "balance_in": _num(-1, 1), "balance_out": _num(-1, 1),
                     "softclip": _ONOFF, "mutel": _ONOFF, "muter": _ONOFF, "phasel": _ONOFF, "phaser": _ONOFF,
                     "mode": _int(0, 10), "slev": _LEVEL, "sbal": _num(-1, 1), "mlev": _LEVEL, "mpan": _num(-1, 1),
                     "base": _num(-1, 1), "phase": _num(0, 360),
                     "bmode_in": _word("balance", "amplitude", "power"),
                     "bmode_out": _word("balance", "amplitude", "power")}, (), ()),
    "acompressor": ({"level_in": _LEVEL, "threshold": _gain(0.000976563, 1), "ratio": _num(1, 20),
                     "attack": _num(0.01, 2000), "release": _num(0.01, 9000), "makeup": _gain(1, GAIN_MAX),
                     "knee": _gain(1, 8), "link": _word("average", "maximum"), "detection": _word("peak", "rms"),
                     "mix": _MIX}, (), ()),
    # level=0: the limit is the ceiling (FFmpeg would raise the level to full scale again);
    # latency=1: the look-ahead is taken out again, so the song keeps its timing
    "alimiter": ({"level_in": _LEVEL, "level_out": _LEVEL, "limit": _gain(0.0625, 1), "attack": _num(0.1, 80),
                  "release": _num(1, 8000), "asc": _ONOFF, "asc_level": _num(0, 1)}, ("level=0", "latency=1"), ()),
    "dynaudnorm": (_both({"framelen": _int(10, 8000), "gausssize": _int(3, 301), "peak": _gain(0.05, 1),
                          "maxgain": _gain(1, GAIN_MAX), "targetrms": _num(0, 1), "coupling": _ONOFF,
                          "correctdc": _ONOFF, "altboundary": _ONOFF, "compress": _num(0, 30),
                          "threshold": _num(0, 1)},
                         (("f", "framelen"), ("g", "gausssize"), ("p", "peak"), ("m", "maxgain"), ("r", "targetrms"),
                          ("n", "coupling"), ("c", "correctdc"), ("b", "altboundary"), ("s", "compress"),
                          ("t", "threshold"))), (), ((("m", "maxgain"), "maxgain=4"),)),
    "asoftclip": ({"type": _word("hard", "tanh", "atan", "cubic", "exp", "alg", "quintic", "sin", "erf"),
                   "threshold": _gain(0.01, 1), "output": _gain(0.01, GAIN_MAX), "param": _num(0.01, 3)}, (), ()),
    "aexciter": ({"level_in": _gain(0, GAIN_MAX), "level_out": _gain(0, GAIN_MAX), "amount": _gain(0, GAIN_MAX),
                  "drive": _num(0.1, 10), "blend": _num(-10, 10), "freq": _freq(2000, 12000)}, (), ()),
    "deesser": ({"i": _num(0, 1), "m": _num(0, 1), "f": _num(0, 1)}, (), ()),
    # mode=reproduction: the curve that lowers the highs again (the other one raises them by 20 dB)
    "aemphasis": ({"level_in": _gain(0, GAIN_MAX), "level_out": _gain(0, GAIN_MAX),
                   "type": _word("cd", "50fm", "75fm")}, ("mode=reproduction",), ()),
    "acrusher": ({"level_in": _LEVEL, "level_out": _LEVEL, "bits": _num(1, 64), "mix": _MIX,
                  "mode": _word("lin", "log"), "dc": _num(0.25, 4), "aa": _num(0, 1), "samples": _num(1, 250),
                  "lfo": _ONOFF, "lforange": _num(1, 250), "lforate": _num(0.01, 200)}, (), ()),
    "tremolo": ({"f": _num(0.1, 20), "d": _num(0, 1)}, (), ()),
    "apulsator": ({"level_in": _LEVEL, "level_out": _LEVEL,
                   "mode": _word("sine", "triangle", "square", "sawup", "sawdown"), "amount": _num(0, 1),
                   "offset_l": _num(0, 1), "offset_r": _num(0, 1), "width": _num(0, 2),
                   "timing": _word("bpm", "ms", "hz"), "bpm": _num(30, 300), "ms": _int(10, 2000),
                   "hz": _num(0.01, 100)}, (), ()),
    # one echo (a single delay and decay): the only filter that changes a song's length, by
    # adding its tail of at most a second (ECHO_MAX_MS) after the song's last sample
    "aecho": ({"in_gain": _num(0, 1), "out_gain": _num(0, 1), "delays": _num(1, ECHO_MAX_MS),
               "decays": _num(0.01, 1)}, (), ()),
    # pan has its own grammar (parse_pan()): stereo out, each side a mix of the two inputs
    "pan": ({}, (), ()),
}

TEMPLATE_CHARS = "abcdefghijklmnopqrstuvwxyz0123456789_.-+*|<=:,{}B"
_ID = re.compile(r"[a-z0-9]+(?:[._-][a-z0-9]+)*\Z")
_KEY = re.compile(r"[a-z][a-z0-9_]{0,23}\Z")
_NAME = re.compile(r"[a-z][a-z0-9_]*\Z")
_NUMBER = re.compile(r"-?[0-9]{1,9}(?:\.[0-9]{1,6})?\Z")
_WORD = re.compile(r"[a-z0-9_]{1,24}\Z")
_PAN_OUT = re.compile(r"c([01])([=<])(.+)\Z", re.S)

# ---------------------------------------------------------------- messages ---
# those without values (the apps show them translated; those with values have patterns)
NOT_A_COMPONENT = "This file is not a component of Universal Music Player."
UNKNOWN_VERSION = "This component has a format version that Universal Music Player does not know."
NEWER_VERSION = "This component was made for a newer version of Universal Music Player. Update the app to use it."
BAD_TYPE = "This component is of a kind that Universal Music Player does not know (it knows “dsp”)."
BAD_ID = ("A component needs an id such as “author.name”: lowercase letters and digits, with dots, hyphens or "
          "underscores between them, at most 64 characters.")
RESERVED_ID = "Ids that start with “builtin.” are kept for the components that come with the app."
NO_NAME = "Give the component a name."
BAD_HOMEPAGE = "The homepage of a component must be a web address that starts with https:// or http://."
PARAMS_NOT_A_LIST = "The parameters of a component must be a list."
TOO_MANY_PARAMS = "A component can have at most 16 parameters."
NO_FILTER = "A component needs a filter: the FFmpeg audio filters it runs."
FILTER_TOO_LONG = "The filter of a component can have at most 1000 characters."
TOO_MANY_FILTERS = "A component can run at most 8 filters."
EMPTY_FILTER = "The filter has an empty part: write the filters one after the other with a comma between them."
BAD_PLACEHOLDER = "A placeholder such as {gain} must be the whole value of an option (or of a gain in pan)."
BAD_PAN = ("The filter “pan” must be written as pan=stereo|c0=…|c1=…, each side a sum of c0 and c1 with a gain "
           "from 0 to 4 in front (0.5*c0+0.5*c1, c0-c1).")
TOO_LARGE = "The file is larger than 1 MB, which no component is."
UNREADABLE = "The file could not be read."
IN_FOLDER = "This component is in the components folder already."
NOT_A_CHAIN = "This file is not a DSP chain of Universal Music Player."
CHAIN_UNKNOWN_VERSION = "This DSP chain has a format version that Universal Music Player does not know."
CHAIN_NEWER_VERSION = "This DSP chain was made by a newer version of Universal Music Player. Update the app to use it."
CHAIN_NOT_A_LIST = "The chain of a DSP chain file must be a list."
CHAIN_TOO_LONG = "A DSP chain can have at most 16 components."
NO_PRESET_NAME = "Give the chain a name."
TOO_MANY_PRESETS = "You can keep at most 100 chains."
CHAIN_TOO_LARGE = "The file is larger than 1 MB, which no DSP chain is."
DSP_ON = "The DSP chain is on, so the samples are changed."
REFUSED = "FFmpeg refused the DSP chain, so the music plays without it until the chain is changed."
OFF = "Off"
FIXED_MESSAGES = (NOT_A_COMPONENT, UNKNOWN_VERSION, NEWER_VERSION, BAD_TYPE, BAD_ID, RESERVED_ID, NO_NAME,
                  BAD_HOMEPAGE, PARAMS_NOT_A_LIST, TOO_MANY_PARAMS, NO_FILTER, FILTER_TOO_LONG, TOO_MANY_FILTERS,
                  EMPTY_FILTER, BAD_PLACEHOLDER, BAD_PAN, TOO_LARGE, UNREADABLE, IN_FOLDER, NOT_A_CHAIN,
                  CHAIN_UNKNOWN_VERSION, CHAIN_NEWER_VERSION, CHAIN_NOT_A_LIST, CHAIN_TOO_LONG, NO_PRESET_NAME,
                  TOO_MANY_PRESETS, CHAIN_TOO_LARGE, DSP_ON, REFUSED, OFF)


class ComponentError(ValueError):
    """A component, a chain file or a name that cannot be used; the message says why in
    a full sentence."""


# ------------------------------------------------------------------ numbers ---
def _number(v) -> Optional[float]:
    """A number of a component as it is kept (a float), or None: not a number, not
    finite, or beyond MAX_NUMBER."""
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        return None
    try:
        f = float(v)
    except OverflowError:
        return None
    if not math.isfinite(f) or abs(f) > MAX_NUMBER:
        return None
    return f


def q6(v: float) -> float:
    """`v` rounded to six decimals (the precision every value of a chain has)."""
    return float(f"{v:.6f}")


def fmt(v: float) -> str:
    """A number as the filter text holds it: at most six decimals, no exponent, no
    trailing zeros ("3", "-1.5", "0.707")."""
    s = f"{v:.6f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else s


def _whole(v: float) -> bool:
    return v == math.floor(v)


def _linear(v: float, db: bool) -> float:
    return 10.0 ** (v / 20.0) if db else v


def _within(v: float, lo: float, hi: float) -> bool:
    tol = 1e-9 * max(abs(lo), abs(hi), 1.0)
    return lo - tol <= v <= hi + tol


def clean_text(value, limit: int) -> str:
    """A text of a component: its words with single spaces, at most `limit` characters."""
    return " ".join(str(value or "").split())[:limit].rstrip()


def _shown(text: str) -> str:
    text = " ".join(str(text).split())
    return text if len(text) <= SHOWN_CHARS else text[:SHOWN_CHARS - 1] + "…"


# --------------------------------------------------------------- parameters ---
def check_param(p, n: int, keys: Set[str]) -> dict:
    """Parameter number `n` of a component, checked (ComponentError) and as it is kept."""
    if not isinstance(p, dict):
        raise ComponentError(f"Parameter {n} is not a parameter: a parameter has a key, a label and a kind.")
    key = p.get("key")
    if not isinstance(key, str) or not _KEY.match(key):
        raise ComponentError(f"Parameter {n} needs a key: a lowercase letter, then letters, digits or "
                             "underscores, at most 24 characters.")
    if key in keys:
        raise ComponentError(f"Two parameters have the key “{key}”.")
    label = p.get("label", key)
    if not isinstance(label, str):
        raise ComponentError(f"The label of the parameter “{key}” must be a text.")
    label = clean_text(label, MAX_LABEL) or key
    kind = p.get("kind")
    if kind == "number":
        lo, hi, default = _number(p.get("min")), _number(p.get("max")), _number(p.get("default"))
        if lo is None or hi is None:
            raise ComponentError(f"The parameter “{key}” needs a smallest and a largest value (min and max).")
        if not lo < hi:
            raise ComponentError(f"The largest value of the parameter “{key}” must be above its smallest value.")
        if default is None:
            raise ComponentError(f"The parameter “{key}” needs a default value.")
        if not lo <= default <= hi:
            raise ComponentError(f"The default of the parameter “{key}” must lie between its smallest and its "
                                 "largest value.")
        step = _number(p.get("step", 0.0))
        if step is None or step < 0 or step > hi - lo:
            raise ComponentError(f"The step of the parameter “{key}” must be a number from 0 to the width of its "
                                 "range (0: any value).")
        unit = p.get("unit", "")
        if not isinstance(unit, str):
            raise ComponentError(f"The unit of the parameter “{key}” must be a text.")
        return {"key": key, "label": label, "kind": "number", "min": lo, "max": hi, "step": step,
                "default": default, "unit": clean_text(unit, MAX_UNIT)}
    if kind == "choice":
        choices = p.get("choices")
        if not isinstance(choices, list) or not choices:
            raise ComponentError(f"The parameter “{key}” needs a list of choices.")
        if len(choices) > MAX_CHOICES:
            raise ComponentError(f"The parameter “{key}” can have at most 32 choices.")
        out: List[dict] = []
        for c in choices:
            if not isinstance(c, dict) or "value" not in c:
                raise ComponentError(f"Every choice of the parameter “{key}” needs a value.")
            value = _choice_value(c["value"])
            if value is None:
                raise ComponentError(f"A choice of the parameter “{key}” has a value that is neither a number nor "
                                     "a word of lowercase letters, digits and underscores.")
            if any(_same_value(value, x["value"]) for x in out):
                raise ComponentError(f"Two choices of the parameter “{key}” have the same value.")
            text = c.get("label", "")
            if not isinstance(text, str):
                raise ComponentError(f"The label of a choice of the parameter “{key}” must be a text.")
            out.append({"value": value, "label": clean_text(text, MAX_LABEL) or value_text(value)})
        default = _choice_value(p.get("default", out[0]["value"]))
        if default is None or not any(_same_value(default, x["value"]) for x in out):
            raise ComponentError(f"The default of the parameter “{key}” must be one of its choices.")
        return {"key": key, "label": label, "kind": "choice", "choices": out, "default": default}
    raise ComponentError(f"The parameter “{key}” must be of the kind “number” or “choice”.")


def _choice_value(v):
    """A choice's value as it is kept: a float, or a word; None when it is neither."""
    if isinstance(v, str):
        return v if _WORD.match(v) else None
    return _number(v)


def _same_value(a, b) -> bool:
    return isinstance(a, str) == isinstance(b, str) and a == b


def value_text(value) -> str:
    """A value as text ("tanh", "3", "0.5")."""
    return value if isinstance(value, str) else fmt(value)


# ----------------------------------------------------------------- template ---
def _value(text: str, what: str) -> list:
    """One value of a template: ["param", key, dB], ["num", number, dB] or ["word", word]."""
    db = text.endswith("dB")
    core = text[:-2] if db else text
    if core.startswith("{") and core.endswith("}") and _KEY.match(core[1:-1]):
        return ["param", core[1:-1], db]
    if "{" in text or "}" in text:
        raise ComponentError(BAD_PLACEHOLDER)
    if _NUMBER.match(core):
        return ["num", float(core), db]
    if not db and _WORD.match(core):
        return ["word", core]
    raise ComponentError(f"{what} has the value “{_shown(text)}”, which is neither a number, a word nor a "
                         "placeholder.")


def _check_value(value: list, spec: tuple, params: Dict[str, dict], what: str) -> None:
    """A parsed value against what its option takes (ComponentError)."""
    kind = spec[0]
    if value[0] == "word":
        if kind != "word":
            raise ComponentError(f"{what} takes a number, not “{value[1]}”.")
        if value[1] not in spec[1:]:
            raise ComponentError(f"{what} cannot be “{value[1]}”: it is one of {', '.join(spec[1:])}.")
        return
    db = value[2]
    if db and kind != "gain":
        raise ComponentError(f"{what} is not a level, so its value cannot be written in dB.")
    if value[0] == "num":
        if kind == "word":
            raise ComponentError(f"{what} takes one of {', '.join(spec[1:])}, not a number.")
        _check_number(value[1], db, spec, what, f"the value {fmt(value[1])}{'dB' if db else ''}")
        return
    p = params.get(value[1])
    if p is None:
        raise ComponentError(f"The filter uses the placeholder {{{value[1]}}}, but the component has no "
                             "parameter of that key.")
    name = f"the parameter “{p['key']}”"
    if p["kind"] == "choice":
        for c in p["choices"]:
            v = c["value"]
            if kind == "word":
                if not isinstance(v, str) or v not in spec[1:]:
                    raise ComponentError(f"{what} cannot be “{value_text(v)}”, a choice of {name}: it is one of "
                                         f"{', '.join(spec[1:])}.")
            elif isinstance(v, str):
                raise ComponentError(f"{what} takes a number, not “{v}”, a choice of {name}.")
            else:
                _check_number(v, db, spec, what, f"the choice {fmt(v)} of {name}")
        return
    if kind == "word":
        raise ComponentError(f"{what} takes one of {', '.join(spec[1:])}, so {name} must be a choice.")
    _check_number(p["min"], db, spec, what, f"the smallest value of {name}")
    _check_number(p["max"], db, spec, what, f"the largest value of {name}")
    if kind == "int" and not (_whole(p["default"]) and _whole(p["step"]) and p["step"] >= 1):
        raise ComponentError(f"{what} takes whole numbers, so the default and the step of {name} must be whole "
                             "numbers (the step at least 1).")


def _check_number(v: float, db: bool, spec: tuple, what: str, whose: str) -> None:
    kind, lo, hi = spec[0], spec[1], spec[2]
    if kind == "int" and not _whole(v):
        raise ComponentError(f"{what} takes whole numbers, but {whose} is not one.")
    if not _within(_linear(v, db), lo, hi):
        if db:
            raise ComponentError(f"{what} takes a level from {fmt(lo)} to {fmt(hi)} (as a factor; +12 dB is "
                                 f"{fmt(GAIN_MAX)}), but {whose} is outside it.")
        raise ComponentError(f"{what} takes values from {fmt(lo)} to {fmt(hi)}, but {whose} is outside it.")


def parse_pan(args: str, params: Dict[str, dict]) -> dict:
    """`pan`'s arguments, checked: "stereo|c0=…|c1=…", each side a sum (or difference) of
    c0 and c1, each with an optional gain (a number from 0 to 4 or a placeholder)."""
    parts = args.split("|")
    if len(parts) != 3 or parts[0] != "stereo":
        raise ComponentError(BAD_PAN)
    outputs = []
    for i, part in enumerate(parts[1:]):
        m = _PAN_OUT.match(part)
        if not m or int(m.group(1)) != i:
            raise ComponentError(BAD_PAN)
        terms, seen = [], set()
        tokens = re.split(r"([+-])", m.group(3))     # term, sign, term, sign, term...
        for j in range(0, len(tokens), 2):
            piece = tokens[j]
            sign = -1 if j and tokens[j - 1] == "-" else 1
            gain_text, star, ch = piece.rpartition("*")
            if ch not in ("c0", "c1") or ch in seen or (star and not gain_text):
                if "{" in piece and not (star and ch in ("c0", "c1")):
                    raise ComponentError(BAD_PLACEHOLDER)
                raise ComponentError(BAD_PAN)
            seen.add(ch)
            gain = ["num", 1.0, False]
            if star:
                gain = _value(gain_text, "A gain of the filter “pan”")
                if gain[0] == "word" or gain[2]:
                    raise ComponentError(BAD_PAN)
                _check_value(gain, _num(0, PAN_GAIN_MAX), params, "A gain of the filter “pan”")
            terms.append([sign, gain, int(ch[1])])
        outputs.append({"op": m.group(2), "terms": terms})
    return {"name": "pan", "outputs": outputs}


def parse_template(text, params: Sequence[dict]) -> List[dict]:
    """The filter template of a component as filters, options and values, checked
    against ALLOWED_FILTERS and the component's parameters (ComponentError)."""
    if not isinstance(text, str) or not text.strip():
        raise ComponentError(NO_FILTER)
    if len(text) > MAX_FILTER_CHARS:
        raise ComponentError(FILTER_TOO_LONG)
    for ch in text:
        if ch not in TEMPLATE_CHARS:
            shown = "a space" if ch == " " else "a line break" if ch in "\r\n" else f"“{ch}”" if ch.isprintable() \
                else "a control character"
            raise ComponentError("The filter may only contain lowercase letters, digits and the characters "
                                 f"_ . - + * | < = : , {{ }} and dB after a level; it contains {shown}.")
    by_key = {p["key"]: p for p in params}
    pieces = text.split(",")
    if len(pieces) > MAX_FILTERS:
        raise ComponentError(TOO_MANY_FILTERS)
    plan: List[dict] = []
    for piece in pieces:
        if not piece:
            raise ComponentError(EMPTY_FILTER)
        name, eq, args = piece.partition("=")
        if not _NAME.match(name):
            if "{" in name or "}" in name:
                raise ComponentError(BAD_PLACEHOLDER)
            raise ComponentError(f"“{_shown(name)}” is not the name of a filter.")
        if name not in ALLOWED_FILTERS:
            raise ComponentError(f"The FFmpeg filter “{_shown(name)}” cannot be used in a component: components "
                                 "may only use the sample-processing filters that docs/components.md lists.")
        if name == "pan":
            plan.append(parse_pan(args, by_key))
            continue
        specs = ALLOWED_FILTERS[name][0]
        options: List[list] = []
        if eq and not args:
            raise ComponentError(f"The filter “{name}” has an “=” but no options after it.")
        for opt in args.split(":") if args else []:
            key, eq2, value = opt.partition("=")
            if not eq2 or not key or not value:
                if "{" in opt and not eq2:
                    raise ComponentError(BAD_PLACEHOLDER)
                raise ComponentError(f"The options of the filter “{name}” must be written as name=value with "
                                     "colons between them.")
            if key not in specs:
                if "{" in key or "}" in key:
                    raise ComponentError(BAD_PLACEHOLDER)
                raise ComponentError(f"The filter “{name}” has no option “{_shown(key)}” that a component may use.")
            if any(o[0] == key for o in options):
                raise ComponentError(f"The filter “{name}” sets its option “{key}” twice.")
            what = f"The option “{key}” of the filter “{name}”"
            parsed = _value(value, what)
            _check_value(parsed, specs[key], by_key, what)
            options.append([key, parsed])
        plan.append({"name": name, "options": options})
    used = {v[1] for f in plan for v in _values(f) if v[0] == "param"}
    for p in params:
        if p["key"] not in used:
            raise ComponentError(f"The parameter “{p['key']}” is not used by the filter.")
    return plan


def _values(f: dict) -> List[list]:
    if f["name"] == "pan":
        return [t[1] for o in f["outputs"] for t in o["terms"]]
    return [o[1] for o in f["options"]]


def filters_of(component: dict) -> List[str]:
    """The names of the FFmpeg filters a component runs, in order, each once."""
    out: List[str] = []
    for f in component.get("plan", []):
        if f["name"] not in out:
            out.append(f["name"])
    return out


# --------------------------------------------------------------- components ---
def _text_field(data: dict, key: str, limit: int) -> str:
    v = data.get(key, "")
    if not isinstance(v, str):
        raise ComponentError(f"The {key} of a component must be a text.")
    return clean_text(v, limit)


def check_component(data, builtin: bool = False) -> dict:
    """The component as it is kept (with its parsed filter as "plan"), or
    ComponentError saying in a full sentence what is wrong: not a component, a format
    version or kind this app does not know, a bad id or name, a wrong parameter, or a
    filter that uses something a component may not use."""
    if not isinstance(data, dict) or data.get("format") != COMPONENT_FORMAT:
        raise ComponentError(NOT_A_COMPONENT)
    version = data.get("version")
    if isinstance(version, bool) or not isinstance(version, int) or version < 1:
        raise ComponentError(UNKNOWN_VERSION)
    if version > COMPONENT_VERSION:
        raise ComponentError(NEWER_VERSION)
    if data.get("type", COMPONENT_TYPE) != COMPONENT_TYPE:
        raise ComponentError(BAD_TYPE)
    cid = data.get("id")
    if not isinstance(cid, str) or len(cid) > MAX_ID or not _ID.match(cid):
        raise ComponentError(BAD_ID)
    if cid.startswith(BUILTIN_PREFIX) != builtin:
        raise ComponentError(RESERVED_ID)
    name = clean_text(data.get("name"), MAX_NAME) if isinstance(data.get("name"), str) else ""
    if not name:
        raise ComponentError(NO_NAME)
    author = _text_field(data, "author", MAX_AUTHOR)
    description = _text_field(data, "description", MAX_DESCRIPTION)
    homepage = _text_field(data, "homepage", MAX_HOMEPAGE)
    if homepage and not (homepage.startswith(("https://", "http://")) and " " not in homepage
                         and len(homepage) > len("https://")):
        raise ComponentError(BAD_HOMEPAGE)
    given = data.get("params", [])
    if not isinstance(given, list):
        raise ComponentError(PARAMS_NOT_A_LIST)
    if len(given) > MAX_PARAMS:
        raise ComponentError(TOO_MANY_PARAMS)
    params: List[dict] = []
    for i, p in enumerate(given):
        params.append(check_param(p, i + 1, {x["key"] for x in params}))
    text = data.get("filter")
    plan = parse_template(text, params)
    return {"format": COMPONENT_FORMAT, "version": COMPONENT_VERSION, "type": COMPONENT_TYPE, "id": cid,
            "name": name, "author": author, "description": description, "homepage": homepage, "params": params,
            "filter": text, "plan": plan, "builtin": builtin}


def _c(cid: str, name: str, description: str, filter_text: str, params: Sequence[dict] = ()) -> dict:
    return check_component({"format": COMPONENT_FORMAT, "version": 1, "type": "dsp", "id": BUILTIN_PREFIX + cid,
                            "name": name, "author": "Universal Music Player", "description": description,
                            "params": list(params), "filter": filter_text}, builtin=True)


def _n(key: str, label: str, lo: float, hi: float, step: float, default: float, unit: str = "") -> dict:
    return {"key": key, "label": label, "kind": "number", "min": lo, "max": hi, "step": step, "default": default,
            "unit": unit}


# The components that come with the app.  Their ranges are safe for the ears: none can
# raise the level by more than 12 dB (tests/test_dsp_25.py measures each one at its
# default and at its extremes), and none changes the length or the timing of a song.
BUILTIN: List[dict] = [
    _c("crossfeed", "Crossfeed for headphones",
       "Lets a little of each channel into the other one, as speakers do, so headphones tire the ears less.",
       "crossfeed=strength={strength}:range={range}:level_in=0.9:level_out=1",
       [_n("strength", "Strength", 0, 1, 0.05, 0.3), _n("range", "Width of the stage", 0, 1, 0.05, 0.5)]),
    _c("width", "Stereo width",
       "Makes the stereo image wider or narrower (1: unchanged, 0: mono).",
       "extrastereo=m={width}:c=0", [_n("width", "Width", 0, 3, 0.05, 1.5, "×")]),
    _c("bass", "Bass boost", "Raises the low frequencies.",
       "bass=g={gain}:f={freq}:w=0.5",
       [_n("gain", "Boost", 0, 12, 0.5, 4, "dB"), _n("freq", "Up to", 40, 250, 5, 100, "Hz")]),
    _c("treble", "Treble", "Raises or lowers the high frequencies.",
       "treble=g={gain}:f={freq}:w=0.5",
       [_n("gain", "Gain", -12, 12, 0.5, 3, "dB"), _n("freq", "From", 2000, 10000, 100, 5000, "Hz")]),
    _c("compressor", "Compressor",
       "Makes loud passages quieter, so the difference between quiet and loud is smaller.",
       "acompressor=threshold={threshold}dB:ratio={ratio}:attack={attack}:release={release}:makeup={makeup}dB",
       [_n("threshold", "Threshold", -40, 0, 1, -18, "dB"), _n("ratio", "Ratio", 1, 10, 0.5, 3, ":1"),
        _n("attack", "Attack", 1, 200, 1, 20, "ms"), _n("release", "Release", 20, 2000, 10, 250, "ms"),
        _n("makeup", "Make-up gain", 0, 12, 0.5, 0, "dB")]),
    _c("limiter", "Limiter", "Keeps the peaks below a ceiling, so nothing clips.",
       "alimiter=level_in={gain}dB:limit={ceiling}dB:attack=5:release={release}",
       [_n("ceiling", "Ceiling", -12, 0, 0.5, -1, "dB"), _n("gain", "Input gain", 0, 12, 0.5, 0, "dB"),
        _n("release", "Release", 10, 1000, 10, 50, "ms")]),
    _c("leveller", "Volume leveller",
       "Evens out the volume within a song and between songs, without squashing the peaks.",
       "dynaudnorm=framelen=500:gausssize={speed}:peak={peak}dB:maxgain={boost}dB",
       [_n("boost", "Largest boost", 0, 12, 0.5, 9, "dB"), _n("peak", "Target peak", -12, 0, 0.5, -1, "dB"),
        {"key": "speed", "label": "Response", "kind": "choice", "default": 31,
         "choices": [{"value": 11, "label": "Fast"}, {"value": 31, "label": "Normal"},
                     {"value": 101, "label": "Slow"}]}]),
    _c("mono", "Mono", "Plays both channels as one, the same on the left and on the right.",
       "pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1"),
    _c("swap", "Swap left and right", "Plays the left channel on the right and the right one on the left.",
       "pan=stereo|c0=c1|c1=c0"),
    _c("balance", "Balance", "Moves the sound to the left or to the right.",
       "stereotools=balance_out={balance}", [_n("balance", "Balance", -1, 1, 0.05, 0)]),
    _c("subsonic", "Subsonic filter",
       "Removes rumble below the audible bass, which only moves the speakers.",
       "highpass=f={freq}:p=2:w=0.707", [_n("freq", "Below", 10, 80, 1, 20, "Hz")]),
    _c("echo", "Echo",
       "Repeats the sound once after a short delay, as a large room does. The echo of a song's last note is "
       "heard before the next song.",
       "aecho=in_gain=1:out_gain=1:delays={delay}:decays={level}",
       [_n("delay", "Delay", 20, 1000, 10, 300, "ms"), _n("level", "Echo level", 0.05, 0.7, 0.05, 0.3)]),
    _c("gain", "Gain", "Makes everything louder or quieter, for example to leave room for a boost.",
       "volume=volume={gain}dB", [_n("gain", "Gain", -24, 12, 0.5, 0, "dB")]),
]
BUILTIN_IDS = tuple(c["id"] for c in BUILTIN)


def component(components: Iterable[dict], cid: str) -> Optional[dict]:
    return next((c for c in components if c["id"] == cid), None)


def default_params(comp: dict) -> dict:
    return {p["key"]: p["default"] for p in comp["params"]}


def clean_value(p: dict, value):
    """A value for the parameter `p`: a number within its range, on its step, with six
    decimals, or one of its choices; anything else gives the default."""
    if p["kind"] == "choice":
        v = _choice_value(value)
        return v if v is not None and any(_same_value(v, c["value"]) for c in p["choices"]) else p["default"]
    v = _number(value)
    if v is None:
        return p["default"]
    lo, hi, step = p["min"], p["max"], p["step"]
    v = min(max(v, lo), hi)
    if step > 0:
        v = min(max(lo + math.floor((v - lo) / step + 0.5) * step, lo), hi)
    return q6(v)


def clean_params(comp: dict, params) -> dict:
    """Every parameter of `comp` with a valid value (missing or wrong ones: the default)."""
    given = params if isinstance(params, dict) else {}
    return {p["key"]: clean_value(p, given.get(p["key"], p["default"])) for p in comp["params"]}


def new_entry(comp: dict) -> dict:
    return {"id": comp["id"], "on": True, "params": default_params(comp)}


def clean_chain(chain, components: Sequence[dict]) -> List[dict]:
    """The chain with only the components that exist, their parameters checked and
    clamped, and at most MAX_CHAIN entries."""
    out: List[dict] = []
    for e in chain if isinstance(chain, list) else []:
        if len(out) >= MAX_CHAIN:
            break
        if not isinstance(e, dict) or not isinstance(e.get("id"), str):
            continue
        comp = component(components, e["id"])
        if comp is None:
            continue
        out.append({"id": comp["id"], "on": e.get("on", True) is not False, "params": clean_params(comp, e.get("params"))})
    return out


# ------------------------------------------------------------- player state ---
def default_state() -> dict:
    return {"on": False, "chain": [], "presets": [], "vst": []}


def _loose_chain(chain) -> List[dict]:
    """A chain as player.json and chain files may hold it, without knowing the
    components: ids, switches and values of the right kinds (clean_chain() does the rest)."""
    out: List[dict] = []
    for e in chain if isinstance(chain, list) else []:
        if len(out) >= MAX_CHAIN:
            break
        if not isinstance(e, dict):
            continue
        cid = e.get("id")
        if not isinstance(cid, str) or len(cid) > MAX_ID or not _ID.match(cid):
            continue
        params = {}
        given = e.get("params")
        for key in sorted(given) if isinstance(given, dict) else []:
            if len(params) >= MAX_PARAMS:
                break
            v = _choice_value(given[key])
            if isinstance(key, str) and _KEY.match(key) and v is not None:
                params[key] = v if isinstance(v, str) else q6(v)
        out.append({"id": cid, "on": e.get("on", True) is not False, "params": params})
    return out


def clean_preset_name(name) -> str:
    return clean_text(name if isinstance(name, str) else "", MAX_PRESET_NAME)


def clean_state(data) -> dict:
    """The ``dsp`` value of player.json as it is kept: whether the chain is on, the chain,
    the chain presets (names unique in any case) and ``vst`` (a list the VST adapter
    owns, kept as it is)."""
    st = default_state()
    if not isinstance(data, dict):
        return st
    st["on"] = data.get("on") is True
    st["chain"] = _loose_chain(data.get("chain"))
    seen: Set[str] = set()
    for p in data.get("presets") if isinstance(data.get("presets"), list) else []:
        if len(st["presets"]) >= MAX_PRESETS or not isinstance(p, dict):
            continue
        name = clean_preset_name(p.get("name"))
        if not name or name.casefold() in seen:
            continue
        seen.add(name.casefold())
        st["presets"].append({"name": name, "chain": _loose_chain(p.get("chain"))})
    st["vst"] = clean_vst(data.get("vst"))
    return st


_B64 = re.compile(r"[A-Za-z0-9+/]*={0,2}\Z")


def clean_vst(data) -> List[dict]:
    """``dsp.vst`` as it is kept (11c): at most MAX_VST plugins, each
    ``{"path", "on", "params", "chunk", "name", "vendor", "stamp"}``: the path as it was
    given (an entry without one is dropped), on unless it says false, the parameter values
    clamped to 0..1 (anything else 0), the chunk as base64 text or None, the plugin's name
    and vendor, and the size and time (ns) of the file it was checked with ([] when not
    known); other keys are dropped."""
    out: List[dict] = []
    for e in data if isinstance(data, list) else []:
        if len(out) >= MAX_VST:
            break
        if not isinstance(e, dict):
            continue
        path = e.get("path")
        if not isinstance(path, str) or not path.strip() or len(path) > MAX_VST_PATH or "\0" in path:
            continue
        params = []
        for v in e.get("params") if isinstance(e.get("params"), list) else []:
            if len(params) >= MAX_VST_PARAMS:
                break
            f = _number(v)
            params.append(min(max(f, 0.0), 1.0) if f is not None and math.isfinite(f) else 0.0)
        chunk = e.get("chunk")
        if not (isinstance(chunk, str) and chunk and len(chunk) <= MAX_VST_CHUNK and len(chunk) % 4 == 0
                and _B64.match(chunk)):
            chunk = None
        st = e.get("stamp")
        stamp = [int(x) for x in st] if (isinstance(st, list) and len(st) == 2 and all(
            isinstance(x, int) and not isinstance(x, bool) and x >= 0 for x in st)) else []
        out.append({"path": path, "on": e.get("on", True) is not False, "params": params, "chunk": chunk,
                    "name": clean_text(e.get("name") if isinstance(e.get("name"), str) else "", MAX_VST_NAME),
                    "vendor": clean_text(e.get("vendor") if isinstance(e.get("vendor"), str) else "", MAX_VST_NAME),
                    "stamp": stamp})
    return out


def preset(state: dict, name: str) -> Optional[dict]:
    return next((p for p in state.get("presets", []) if p["name"] == name), None)


def check_preset_name(state: dict, name, renaming: str = "") -> str:
    """The cleaned name for a new or renamed chain preset, or ComponentError."""
    clean = clean_preset_name(name)
    if not clean:
        raise ComponentError(NO_PRESET_NAME)
    key = clean.casefold()
    if any(p["name"].casefold() == key and p["name"] != renaming for p in state.get("presets", [])):
        raise ComponentError(f"You already have a chain called “{clean}”.")
    return clean


def save_preset(state: dict, name, chain, replace: bool = False) -> str:
    """Keep `chain` under `name`; with `replace`, a preset of that name is updated."""
    clean = clean_preset_name(name)
    old = preset(state, clean)
    if old is not None and replace:
        old["chain"] = _loose_chain(chain)
        return clean
    clean = check_preset_name(state, name)
    if len(state.setdefault("presets", [])) >= MAX_PRESETS:
        raise ComponentError(TOO_MANY_PRESETS)
    state["presets"].append({"name": clean, "chain": _loose_chain(chain)})
    return clean


def delete_preset(state: dict, name: str) -> None:
    state["presets"] = [p for p in state.get("presets", []) if p["name"] != name]


def unique_name(name: str, taken: Iterable[str], limit: int = MAX_NAME) -> str:
    """`name`, or "name 2", "name 3"... when it is taken (in any case)."""
    keys = {t.casefold() for t in taken}
    out, n = name, 2
    while out.casefold() in keys:
        suffix = f" {n}"
        out = clean_text(name[:limit - len(suffix)].rstrip() + suffix, limit)
        n += 1
    return out


def unique_id(cid: str, taken: Iterable[str]) -> str:
    """`cid`, or "cid-2", "cid-3"... when another component has it."""
    have = set(taken)
    out, n = cid, 2
    while out in have:
        suffix = f"-{n}"
        out = cid[:MAX_ID - len(suffix)].rstrip("._-") + suffix
        n += 1
    return out


# ------------------------------------------------------------------- render ---
def _rendered(value: list, spec: tuple, params: dict, rate: float) -> str:
    if value[0] == "word":
        return value[1]
    v = value[1] if value[0] == "num" else params[value[1]]
    if isinstance(v, str):
        return v
    kind = spec[0]
    if kind == "int":
        v = math.floor(v + 0.5)
    elif kind == "freq" and rate > 0:
        v = min(v, q6(NYQUIST_PART * rate))
    return fmt(v) + ("dB" if value[2] else "")


def render(comp: dict, params: dict, rate: float = 0.0) -> str:
    """The FFmpeg filter text of one component with these (clean) parameter values,
    written from the parsed template: names from ALLOWED_FILTERS, numbers formatted
    here, the fixed options added.  `rate` (the sample rate the chain runs at; 0:
    unknown) limits the frequencies."""
    values = clean_params(comp, params)
    out: List[str] = []
    for f in comp["plan"]:
        if f["name"] == "pan":
            sides = []
            for i, o in enumerate(f["outputs"]):
                text = ""
                for n, (sign, gain, ch) in enumerate(o["terms"]):
                    g = _rendered(gain, _num(0, PAN_GAIN_MAX), values, rate)
                    text += ("-" if sign < 0 else "+" if n else "") + ("" if g == "1" else g + "*") + f"c{ch}"
                sides.append(f"c{i}{o['op']}{text}")
            out.append("pan=stereo|" + "|".join(sides))
            continue
        specs, fixed, ensure = ALLOWED_FILTERS[f["name"]]
        opts = [f"{key}={_rendered(value, specs[key], values, rate)}" for key, value in f["options"]]
        have = {o[0] for o in f["options"]}
        opts += [text for names, text in ensure if not have.intersection(names)]
        opts += list(fixed)
        out.append(f["name"] + ("=" + ":".join(opts) if opts else ""))
    return ",".join(out)


def unavailable(comp: dict, available: Optional[Set[str]]) -> str:
    """Why this FFmpeg cannot run a component ("" when it can, or when `available`, the
    names of its filters, is not known)."""
    if available is None:
        return ""
    missing = [n for n in filters_of(comp) if n not in available]
    if not missing:
        return ""
    return f"The FFmpeg in use has no filter “{missing[0]}”, which this component needs."


_FILTER_LINE = re.compile(r"\s*[A-Z.]{2,3}\s+([a-z0-9_]+)\s+\S+->\S+")


def parse_filters(text: str) -> Set[str]:
    """The filter names in the output of `ffmpeg -filters`."""
    return {m.group(1) for m in map(_FILTER_LINE.match, text.splitlines()) if m}


_AVAILABLE: Dict[str, Optional[Set[str]]] = {}


def ffmpeg_filters() -> Optional[Set[str]]:
    """The filters of the FFmpeg in use (`ffmpeg -filters`, asked once), or None when
    they cannot be read (every component is then taken to work).  It takes a moment, so
    the apps ask in a thread."""
    if "set" not in _AVAILABLE:
        from .probe import _no_window, tool

        found: Optional[Set[str]] = None
        try:
            out = subprocess.run([tool("ffmpeg"), "-hide_banner", "-filters"], capture_output=True, text=True,
                                 timeout=30, **_no_window()).stdout
            found = parse_filters(out) or None
        except (OSError, subprocess.SubprocessError):
            found = None
        _AVAILABLE["set"] = found
    return _AVAILABLE["set"]


def active_entries(chain, components: Sequence[dict], available: Optional[Set[str]] = None) -> List[Tuple[dict, dict]]:
    """The (component, parameters) pairs of the chain that are on and that this FFmpeg
    can run, in order."""
    out = []
    for e in clean_chain(chain, components):
        comp = component(components, e["id"])
        if e["on"] and comp is not None and not unavailable(comp, available):
            out.append((comp, e["params"]))
    return out


def ffmpeg_filter(chain, components: Sequence[dict], rate: float = 0.0,
                  available: Optional[Set[str]] = None) -> Optional[str]:
    """The FFmpeg audio filter text that runs the chain (PREFIX, then every entry that is
    on, in order), or None when the chain does nothing."""
    parts = [render(comp, params, rate) for comp, params in active_entries(chain, components, available)]
    return ",".join([PREFIX] + parts) if parts else None


class Active:
    """The chain as an engine runs it: `filter(rate)` gives the filter text for a song
    decoded at `rate`.  Two are equal when they give the same text at every rate."""

    def __init__(self, entries: List[Tuple[dict, dict]]):
        self.entries = entries

    def __len__(self) -> int:
        return len(self.entries)

    def filter(self, rate: float = 0.0) -> Optional[str]:
        parts = [render(comp, params, rate) for comp, params in self.entries]
        return ",".join([PREFIX] + parts) if parts else None

    def __eq__(self, other) -> bool:
        return isinstance(other, Active) and [(c["id"], c["filter"], p) for c, p in self.entries] == \
            [(c["id"], c["filter"], p) for c, p in other.entries]

    def __hash__(self) -> int:  # pragma: no cover - not used as a key
        return id(self)


def active(state, components: Sequence[dict], available: Optional[Set[str]] = None) -> Optional[Active]:
    """What the engine runs for this ``dsp`` state: None when the chain is off or does nothing."""
    if not isinstance(state, dict) or state.get("on") is not True:
        return None
    entries = active_entries(state.get("chain"), components, available)
    return Active(entries) if entries else None


def count_active(state, components: Sequence[dict], available: Optional[Set[str]] = None) -> int:
    chain = active(state, components, available)
    return len(chain) if chain else 0


def summary(state, components: Sequence[dict], available: Optional[Set[str]] = None) -> str:
    """The Playback info's DSP row: "Off", or "3 active"."""
    n = count_active(state, components, available)
    return f"{n} active" if n else OFF


def probe_args(filter_text: str, rate: int = 44100) -> List[str]:
    """FFmpeg's arguments (after the program) for trying a filter text on a tenth of a
    second of silence: it ends with 0 when FFmpeg accepts the text."""
    return ["-nostdin", "-hide_banner", "-v", "error", "-f", "lavfi", "-i", f"anullsrc=r={int(rate)}:cl=stereo",
            "-t", "0.1", "-af", filter_text, "-f", "null", "-"]


# -------------------------------------------------------------------- files ---
def components_folder() -> str:
    """The components folder: `$REALHIRES_COMPONENTS`, else "components" in the data folder."""
    from .store import data_dir

    return os.environ.get(COMPONENTS_ENV) or os.path.join(data_dir(), FOLDER_NAME)


def _param_json(p: dict) -> dict:
    if p["kind"] == "choice":
        return {"key": p["key"], "label": p["label"], "kind": "choice",
                "choices": [{"value": c["value"], "label": c["label"]} for c in p["choices"]], "default": p["default"]}
    return {"key": p["key"], "label": p["label"], "kind": "number", "min": p["min"], "max": p["max"],
            "step": p["step"], "default": p["default"], "unit": p["unit"]}


def component_text(comp: dict) -> str:
    """The text of a component file (checked first): the keys in the order of the format,
    two spaces of indent, UTF-8 characters as they are, a newline at the end."""
    c = check_component({k: v for k, v in comp.items() if k not in ("plan", "builtin", "file")},
                        builtin=str(comp.get("id", "")).startswith(BUILTIN_PREFIX))
    data = {"format": c["format"], "version": c["version"], "type": c["type"], "id": c["id"], "name": c["name"],
            "author": c["author"], "description": c["description"], "homepage": c["homepage"],
            "params": [_param_json(p) for p in c["params"]], "filter": c["filter"]}
    return json.dumps(data, ensure_ascii=False, indent=2) + "\n"


def parse_component(text: str) -> dict:
    """A component from the text of a file (ComponentError when it is not one)."""
    try:
        data = json.loads(text.lstrip("﻿"))
    except (ValueError, RecursionError):
        raise ComponentError(NOT_A_COMPONENT) from None
    return check_component(data)


def _read(path: str, too_large: str, not_one: str) -> str:
    try:
        if os.path.getsize(path) > MAX_FILE_BYTES:
            raise ComponentError(too_large)
        with open(path, "rb") as fh:
            raw = fh.read(MAX_FILE_BYTES + 1)
    except OSError:
        raise ComponentError(UNREADABLE) from None
    try:
        return raw.decode("utf-8")
    except UnicodeDecodeError:
        raise ComponentError(not_one) from None


def _same_file(a: str, b: str) -> bool:
    try:
        return os.path.samefile(a, b)
    except OSError:
        return False


def _write(path: str, text: str) -> None:
    folder = os.path.dirname(os.path.abspath(path))
    fd, tmp = tempfile.mkstemp(prefix=".component-", suffix=".tmp", dir=folder)
    try:
        with os.fdopen(fd, "wb") as fh:
            fh.write(text.encode("utf-8"))
        os.replace(tmp, path)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise


_RESERVED = {"con", "prn", "aux", "nul"} | {f"com{i}" for i in range(1, 10)} | {f"lpt{i}" for i in range(1, 10)}


def component_file_name(cid: str) -> str:
    """The file name a component is kept under: its id and ".json" (an id is made of
    characters every file system takes; a name Windows keeps for devices gets "_")."""
    return ("_" if cid.split(".")[0] in _RESERVED else "") + cid + ".json"


def load_components(folder: Optional[str] = None) -> Tuple[List[dict], List[Tuple[str, str]]]:
    """The built-in components, then those of the .json files in the components folder
    in file-name order, each with its "file"; an id that is taken gets "-2", "-3"..., a
    name that is taken (in any case) " 2", " 3"...  Also the files that are not
    components, as (file name, why)."""
    comps: List[dict] = [dict(c) for c in BUILTIN]
    skipped: List[Tuple[str, str]] = []
    d = folder or components_folder()
    try:
        names = sorted(n for n in os.listdir(d) if n.lower().endswith(".json") and not n.startswith("."))
    except OSError:
        return comps, skipped
    for n in names:
        p = os.path.join(d, n)
        if not os.path.isfile(p):
            continue
        try:
            c = parse_component(_read(p, TOO_LARGE, NOT_A_COMPONENT))
        except ComponentError as exc:
            skipped.append((n, str(exc)))
            continue
        c["id"] = unique_id(c["id"], [x["id"] for x in comps])
        c["name"] = unique_name(c["name"], [x["name"] for x in comps])
        c["file"] = p
        comps.append(c)
    return comps, skipped


def import_component(path: str, folder: Optional[str] = None) -> dict:
    """Copy a component file into the components folder, written again from what was
    checked (an id or a name that is taken gets "-2" or " 2"); returns the component with
    its new "file".  ComponentError when the file is not a component, or is in the
    components folder already."""
    d = folder or components_folder()
    if os.path.isdir(d) and _same_file(os.path.dirname(os.path.abspath(path)), d):
        raise ComponentError(IN_FOLDER)
    c = parse_component(_read(path, TOO_LARGE, NOT_A_COMPONENT))
    comps, _ = load_components(d)
    c["id"] = unique_id(c["id"], [x["id"] for x in comps])
    c["name"] = unique_name(c["name"], [x["name"] for x in comps])
    try:
        os.makedirs(d, exist_ok=True)
        stem = component_file_name(c["id"])[:-5]
        n = 1
        while True:
            target = os.path.join(d, stem + (f" {n}" if n > 1 else "") + ".json")
            if not os.path.exists(target):
                break
            n += 1
        _write(target, component_text(c))
    except OSError as exc:
        raise ComponentError(f"The component could not be saved: {exc}") from None
    c["file"] = target
    return c


def delete_component(comp: dict) -> bool:
    """Delete a third-party component's file; False when it was not there (or the
    component is a built-in one)."""
    if comp.get("builtin") or not comp.get("file"):
        return False
    try:
        os.remove(comp["file"])
        return True
    except OSError:
        return False


# ------------------------------------------------------------- chain presets ---
def chain_text(name: str, chain) -> str:
    """The text of a chain preset file."""
    clean = clean_preset_name(name)
    if not clean:
        raise ComponentError(NO_PRESET_NAME)
    data = {"format": CHAIN_FORMAT, "version": CHAIN_VERSION, "name": clean,
            "chain": [{"id": e["id"], "on": e["on"], "params": e["params"]} for e in _loose_chain(chain)]}
    return json.dumps(data, ensure_ascii=False, indent=2) + "\n"


def parse_chain(text: str, fallback_name: str = "Imported") -> Tuple[str, List[dict]]:
    """(name, chain) from the text of a chain preset file (ComponentError when it is
    not one); a file without a name gets `fallback_name`."""
    try:
        data = json.loads(text.lstrip("﻿"))
    except (ValueError, RecursionError):
        raise ComponentError(NOT_A_CHAIN) from None
    if not isinstance(data, dict) or data.get("format") != CHAIN_FORMAT:
        raise ComponentError(NOT_A_CHAIN)
    version = data.get("version")
    if isinstance(version, bool) or not isinstance(version, int) or version < 1:
        raise ComponentError(CHAIN_UNKNOWN_VERSION)
    if version > CHAIN_VERSION:
        raise ComponentError(CHAIN_NEWER_VERSION)
    chain = data.get("chain")
    if not isinstance(chain, list):
        raise ComponentError(CHAIN_NOT_A_LIST)
    if len(chain) > MAX_CHAIN:
        raise ComponentError(CHAIN_TOO_LONG)
    name = clean_preset_name(data.get("name")) or clean_preset_name(fallback_name) or "Imported"
    return name, _loose_chain(chain)


def export_chain(name: str, chain, path: str) -> str:
    """Write a chain preset file (to share it)."""
    text = chain_text(name, chain)
    try:
        _write(path, text)
    except OSError as exc:
        raise ComponentError(f"The chain could not be exported: {exc}") from None
    return path


def import_chain(path: str, components: Sequence[dict]) -> Tuple[str, List[dict], List[str]]:
    """(name, chain, missing) from a chain preset file: the chain with the components
    that are installed, and the ids of those that are not."""
    name, chain = parse_chain(_read(path, CHAIN_TOO_LARGE, NOT_A_CHAIN),
                              os.path.splitext(os.path.basename(path))[0])
    missing: List[str] = []
    for e in chain:
        if component(components, e["id"]) is None and e["id"] not in missing:
            missing.append(e["id"])
    return name, clean_chain(chain, components), missing


__all__ = ["ComponentError", "ALLOWED_FILTERS", "BUILTIN", "MAX_CHAIN", "PREFIX", "Active", "active", "check_component",
           "check_param", "parse_template", "render", "clean_chain", "clean_params", "clean_state", "ffmpeg_filter",
           "load_components", "import_component", "delete_component", "components_folder", "component_text",
           "parse_component", "chain_text", "parse_chain", "export_chain", "import_chain", "summary", "unavailable",
           "parse_filters", "ffmpeg_filters", "probe_args", "save_preset", "delete_preset", "check_preset_name"]
