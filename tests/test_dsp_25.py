"""2.5 (docs/player-spec.md, "2.5" items 11a and 11b): DSP components and the DSP chain.

The core (realhires/dspchain.py): the built-in components, the checks that keep a
third-party component file from doing anything but process samples (with tests that try
to break them), the filter text, the files and the chain presets, each built-in and
example run through the real FFmpeg and measured (level, length, timing); the engine
(realhires/player.py): the chain in the song's decode, heard at once, refused chains;
and that the Rust vectors (rust/crates/core/tests/python_dspchain.json) still hold
Python's answers.  The DSP Manager window runs in a subprocess, as the other GUI tests
do (skipped without Tk or a display; locally: xvfb-run -a python -m pytest)."""

import copy
import itertools
import json
import math
import os
import re
import shutil
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import pytest

from realhires import bitperfect as bp
from realhires import dspchain as d
from realhires import eq, player, playerstate
from realhires.player import ManualOutput, Player
from test_playback import decoded, int_song, ints, pull_all, rock, song, wait_for
from test_player_gui import _gui_available, _has_miniaudio, run_script

ROOT = Path(__file__).resolve().parents[1]
VECTORS = ROOT / "rust" / "crates" / "core" / "tests" / "python_dspchain.json"
EXAMPLES = ROOT / "docs" / "components"
needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
needs_gui = pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
needs_miniaudio = pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
RATE = 44100


def N(key, lo=0.0, hi=1.0, step=0.1, default=0.5, label="", unit=""):
    return {"key": key, "label": label or key.title(), "kind": "number", "min": lo, "max": hi, "step": step,
            "default": default, "unit": unit}


def C(key, values, default=None, label=""):
    return {"key": key, "label": label or key.title(), "kind": "choice",
            "choices": [{"value": v, "label": str(v).title()} for v in values],
            "default": values[0] if default is None else default}


def comp(filter_text="volume=volume=1", params=(), cid="ann.test", name="Test", **more):
    data = {"format": d.COMPONENT_FORMAT, "version": 1, "type": "dsp", "id": cid, "name": name,
            "author": "Ann", "description": "A test.", "params": list(params), "filter": filter_text}
    data.update(more)
    return data


def refused(data) -> str:
    with pytest.raises(d.ComponentError) as exc:
        d.check_component(data)
    return str(exc.value)


def examples():
    return [d.parse_component(p.read_text(encoding="utf-8")) for p in sorted(EXAMPLES.glob("*.json"))]


def ffmpeg_filters():
    out = subprocess.run(["ffmpeg", "-hide_banner", "-filters"], capture_output=True, text=True).stdout
    return d.parse_filters(out)


# ------------------------------------------------------------------ the core ---
def test_builtin_components_are_components_like_any_other():
    names = [c["name"] for c in d.BUILTIN]
    assert names == ["Crossfeed for headphones", "Stereo width", "Bass boost", "Treble", "Compressor", "Limiter",
                     "Volume leveller", "Mono", "Swap left and right", "Balance", "Subsonic filter", "Echo", "Gain"]
    assert len({c["id"] for c in d.BUILTIN}) == len(d.BUILTIN) and all(c["id"].startswith("builtin.") for c in d.BUILTIN)
    used = {n for c in d.BUILTIN for n in d.filters_of(c)}
    assert used == {"crossfeed", "extrastereo", "bass", "treble", "acompressor", "alimiter", "dynaudnorm", "pan",
                    "stereotools", "highpass", "aecho", "volume"}
    for c in d.BUILTIN:
        assert c["builtin"] and c["description"].endswith(".")
        again = d.check_component(json.loads(d.component_text(c)), builtin=True)  # the file format round-trips
        assert again == c
        for p in c["params"]:
            if p["kind"] == "number":  # every default sits on its own step
                assert d.clean_value(p, p["default"]) == p["default"], (c["id"], p["key"])
    by_id = {c["id"]: c for c in d.BUILTIN}
    text = lambda cid, **params: d.render(by_id["builtin." + cid], params, RATE)  # noqa: E731
    assert text("bass") == "bass=g=4:f=100:w=0.5"
    assert text("mono") == "pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1"
    assert text("swap") == "pan=stereo|c0=c1|c1=c0"
    assert text("gain", gain=-6.5) == "volume=volume=-6.5dB:precision=double"
    # the limiter never raises the level again and gives its look-ahead back; the leveller's largest boost is set
    assert text("limiter") == "alimiter=level_in=0dB:limit=-1dB:attack=5:release=50:level=0:latency=1"
    assert text("leveller", speed=101) == "dynaudnorm=framelen=500:gausssize=101:peak=-1dB:maxgain=9dB"
    assert text("compressor") == "acompressor=threshold=-18dB:ratio=3:attack=20:release=250:makeup=0dB"


def test_examples_are_valid_components_that_are_not_built_in():
    found = examples()
    assert len(found) >= 4
    assert {c["name"] for c in found} >= {"Tube warmth", "Vocal presence", "Night mode", "Vinyl-style tilt"}
    for c in found:
        assert not c["builtin"] and c["id"].startswith("examples.") and c["author"] and c["description"]
        assert c["id"] not in d.BUILTIN_IDS and c["name"] not in {b["name"] for b in d.BUILTIN}
        assert d.render(c, d.default_params(c), RATE)


def test_a_component_is_checked_field_by_field():
    good = comp("bass=g={gain}:f=100", [N("gain", 0, 12, 0.5, 3, unit="dB")], homepage="https://example.org/x")
    c = d.check_component(good)
    assert (c["id"], c["name"], c["author"], c["homepage"]) == ("ann.test", "Test", "Ann", "https://example.org/x")
    assert c["params"] == [{"key": "gain", "label": "Gain", "kind": "number", "min": 0.0, "max": 12.0, "step": 0.5,
                            "default": 3.0, "unit": "dB"}]
    assert c["plan"] == [{"name": "bass", "options": [["g", ["param", "gain", False]], ["f", ["num", 100.0, False]]]}]
    assert d.check_component(dict(good, name="  A   name\n with  spaces "))["name"] == "A name with spaces"
    assert refused({"format": "something-else"}) == d.NOT_A_COMPONENT and refused([1, 2]) == d.NOT_A_COMPONENT
    assert refused(dict(good, version=2)) == d.NEWER_VERSION
    for v in (0, "1", 1.0, True, None):
        assert refused(dict(good, version=v)) == d.UNKNOWN_VERSION
    assert refused(dict(good, type="visualisation")) == d.BAD_TYPE
    for cid in ("", "Ann.Test", "ann test", "ann..test", ".ann", "ann.", "a" * 65, 7, None, "ann/test", "ann\\x",
                "../x"):
        assert refused(dict(good, id=cid)) == d.BAD_ID, cid
    assert refused(dict(good, id="builtin.bass")) == d.RESERVED_ID
    assert refused(dict(good, name="   ")) == d.NO_NAME and refused(dict(good, name=5)) == d.NO_NAME
    assert refused(dict(good, author=5)) == "The author of a component must be a text."
    assert refused(dict(good, description=["x"])) == "The description of a component must be a text."
    for page in ("example.org", "ftp://example.org", "javascript:alert(1)", "file:///etc/passwd", "https://"):
        assert refused(dict(good, homepage=page)) == d.BAD_HOMEPAGE
    assert refused(dict(good, params={})) == d.PARAMS_NOT_A_LIST
    assert refused(comp("volume=volume=1", [N(f"p{i}") for i in range(17)])) == d.TOO_MANY_PARAMS
    # parameters
    bad = lambda p: refused(comp("bass=g={gain}", [p]))  # noqa: E731
    assert bad("gain") == "Parameter 1 is not a parameter: a parameter has a key, a label and a kind."
    assert bad(N("Gain")).startswith("Parameter 1 needs a key")
    assert bad(dict(N("gain"), kind="text")) == "The parameter “gain” must be of the kind “number” or “choice”."
    assert bad(dict(N("gain"), min="0")) == "The parameter “gain” needs a smallest and a largest value (min and max)."
    assert bad(N("gain", 5, 5, 0, 5)) == "The largest value of the parameter “gain” must be above its smallest value."
    assert "must lie between" in bad(N("gain", 0, 6, 1, 7))
    assert bad(dict(N("gain"), default=None)) == "The parameter “gain” needs a default value."
    assert "The step of the parameter “gain”" in bad(N("gain", 0, 6, -1, 3))
    assert "The step of the parameter “gain”" in bad(N("gain", 0, 6, 7, 3))
    assert bad(dict(N("gain"), unit=3)) == "The unit of the parameter “gain” must be a text."
    assert bad(dict(N("gain"), label=3)) == "The label of the parameter “gain” must be a text."
    assert refused(comp("bass=g={a}:f={a}", [N("a", 20, 30, 1, 25), N("a", 20, 30, 1, 25)])) == \
        "Two parameters have the key “a”."
    assert refused(comp("bass=g=3", [N("gain")])) == "The parameter “gain” is not used by the filter."
    assert bad(dict(C("gain", [1, 2]), choices=[])) == "The parameter “gain” needs a list of choices."
    assert bad(C("gain", list(range(33)))) == "The parameter “gain” can have at most 32 choices."
    assert bad(C("gain", [1, 1])) == "Two choices of the parameter “gain” have the same value."
    assert bad(C("gain", [1, 2], default=3)) == "The default of the parameter “gain” must be one of its choices."
    assert bad(dict(C("gain", [1]), choices=[{"label": "x"}])) == "Every choice of the parameter “gain” needs a value."
    assert "neither a number nor a word" in bad(C("gain", ["Loud!"]))
    # a choice without a label shows its value; a parameter without a label its key
    c = d.check_component(comp("bass=g={gain}", [{"key": "gain", "kind": "choice", "choices": [{"value": 3}, {"value": 6}]}]))
    assert c["params"][0]["label"] == "gain" and [x["label"] for x in c["params"][0]["choices"]] == ["3", "6"]
    assert c["params"][0]["default"] == 3.0


def test_a_component_can_do_nothing_but_process_samples():
    """The attempts a stranger's file could make: every one is refused with a sentence."""
    # filters that read a file, load a library, open a device or the network, run a command,
    # or change the length or the timing of a song
    for name in ("amovie", "movie", "ladspa", "lv2", "afir", "asendcmd", "sendcmd", "azmq", "zmq", "arnndn", "afftdn",
                 "aselect", "sofalizer", "aeval", "aevalsrc", "anullsrc", "abuffer", "ametadata", "aresample",
                 "asetrate", "atempo", "rubberband", "chorus", "adelay", "apad", "atrim", "areverse", "aloop",
                 "silenceremove", "loudnorm", "biquad", "aiir", "firequalizer", "anequalizer", "acrossfade",
                 "amix", "amerge", "asplit", "channelmap", "afade", "aformat", "showwaves", "nosuchfilter"):
        text = refused(comp(f"{name}=x=1"))
        assert text.startswith(f"The FFmpeg filter “{name}” cannot be used in a component"), (name, text)
        assert name not in d.ALLOWED_FILTERS
    # options that name a file or anything else the table does not list
    for flt in ("bass=file=1", "volume=volume=1:filename=x", "acompressor=model=1", "alimiter=plugin=x",
                "volume=volume=1:eval=frame", "volume=volume=1:replaygain=track", "bass=g=3:channels=1",
                "bass=g=3:transform=svf", "bass=g=3:t=h", "alimiter=latency=0", "alimiter=level=1",
                "aemphasis=mode=production", "dynaudnorm=curve=1", "highpass=f=20:csg=1", "stereotools=delay=20",
                "acompressor=level_sc=4", "acompressor=mode=upward"):
        text = refused(comp(flt))
        assert "has no option" in text and "that a component may use" in text, (flt, text)
    # characters: nothing of FFmpeg's filter-graph syntax beyond a comma-separated chain can be written
    for ch in ";[]'\"\\%\n\r\t $@#&()/!?^~`":
        text = refused(comp(f"volume=volume=1{ch}amovie=x"))
        assert text.startswith("The filter may only contain lowercase letters"), (ch, text)
    assert "it contains a space" in refused(comp("volume=volume=1, bass=g=3"))
    assert "it contains a line break" in refused(comp("volume=volume=1\nbass=g=3"))
    assert "it contains “;”" in refused(comp("volume=volume=1;amovie=x"))
    assert "it contains “V”" in refused(comp("Volume=volume=1"))
    assert "it contains “é”" in refused(comp("volume=volumé=1"))
    # a placeholder must be a declared parameter and the whole value of an option
    assert refused(comp("bass=g={gain}")) == \
        "The filter uses the placeholder {gain}, but the component has no parameter of that key."
    p = [N("x", 0, 1, 0.1, 0.5)]
    for flt in ("{x}=g=3", "bass={x}=3", "bass=g=1{x}", "bass=g={x}{x}", "bass=g={x", "bass=g=x}", "bass={x}",
                "bass=g={x}:{x}", "{x}", "bass=g={{x}}", "bass=g={x}.5", "bass=g=-{x}", "pan=stereo|c0={x}|c1=c1",
                "pan=stereo|c0=c0*{x}|c1=c1", "pan={x}|c0=c0|c1=c1"):
        text = refused(comp(flt, p))
        assert text in (d.BAD_PLACEHOLDER, d.BAD_PAN), (flt, text)
    # a second filter cannot be injected through a choice: a choice is a word or a number, never more
    for value in ("tanh,amovie=x", "tanh:file=x", "a b", "x;y", "{x}", "", "x" * 25, "tanh\n", "TANH", ["tanh"], None,
                  True, float("nan"), float("inf"), 1e10):
        text = refused(comp("asoftclip=type={curve}", [dict(C("curve", ["tanh"]), choices=[{"value": value}])]))
        assert "neither a number nor a word" in text, (value, text)
    # ... and a word must be one the option knows, a number within what the option takes
    assert refused(comp("asoftclip=type={curve}", [C("curve", ["tanh", "amovie"])])) == (
        "The option “type” of the filter “asoftclip” cannot be “amovie”, a choice of the parameter “curve”: it is "
        "one of hard, tanh, atan, cubic, exp, alg, quintic, sin, erf.")
    assert refused(comp("asoftclip=type=loud")).startswith("The option “type” of the filter “asoftclip” cannot be “loud”")
    assert refused(comp("asoftclip=type={x}", p)) == (
        "The option “type” of the filter “asoftclip” takes one of hard, tanh, atan, cubic, exp, alg, quintic, sin, "
        "erf, so the parameter “x” must be a choice.")
    assert refused(comp("bass=g=tanh")) == "The option “g” of the filter “bass” takes a number, not “tanh”."
    assert refused(comp("bass=g={c}", [C("c", ["tanh"])])) == \
        "The option “g” of the filter “bass” takes a number, not “tanh”, a choice of the parameter “c”."
    # numbers: no gain above +12 dB, no huge numbers, no NaN, nothing written in another notation
    assert refused(comp("bass=g=13")) == \
        "The option “g” of the filter “bass” takes values from -30 to 12, but the value 13 is outside it."
    assert refused(comp("bass=g={x}", [N("x", 0, 40, 1, 3)])) == (
        "The option “g” of the filter “bass” takes values from -30 to 12, but the largest value of the parameter “x” "
        "is outside it.")
    assert "the smallest value of the parameter “x”" in refused(comp("bass=g={x}", [N("x", -99, 6, 1, 3)]))
    assert "the choice 99 of the parameter “c”" in refused(comp("bass=g={c}", [C("c", [3, 99])]))
    assert refused(comp("volume=volume=13dB")).startswith("The option “volume” of the filter “volume” takes a level")
    assert refused(comp("volume=volume=4.1")).endswith("but the value 4.1 is outside it.")
    assert "takes a level from" in refused(comp("volume=volume={x}dB", [N("x", -20, 20, 1, 0)]))
    assert refused(comp("bass=g=3dB")) == \
        "The option “g” of the filter “bass” is not a level, so its value cannot be written in dB."
    for number in ("1e9", "0x10", "1e-3", "nan", "inf", "+3", "3.", ".5", "1.0000001", "12345678901", "--3", "3-", "1_0"):
        text = refused(comp(f"bass=g={number}"))
        assert "takes a number, not" in text or "neither a number, a word nor a placeholder" in text, (number, text)
    for value in (float("nan"), float("inf"), -float("inf"), 1e10, 10 ** 400, True, "3", None):
        assert "needs a smallest and a largest value" in refused(comp("bass=g={x}", [dict(N("x"), max=value)])), value
        assert "needs a default value" in refused(comp("bass=g={x}", [dict(N("x"), default=value)])), value
    assert refused(comp("highpass=f=20:p=1.5")) == \
        "The option “p” of the filter “highpass” takes whole numbers, but the value 1.5 is not one."
    assert "must be whole numbers" in refused(comp("highpass=f=20:p={x}", [N("x", 1, 2, 0.5, 1)]))
    assert refused(comp("highpass=f=30000")).endswith("but the value 30000 is outside it.")
    # the shape of the template
    assert refused(comp("")) == d.NO_FILTER and refused(comp(None)) == d.NO_FILTER and refused(comp(7)) == d.NO_FILTER
    assert refused(comp("volume=volume=1," * 9 + "volume=volume=1")) == d.TOO_MANY_FILTERS
    assert refused(comp("bass=g=3," + ",".join(["volume=volume=1"] * 200))) == d.FILTER_TOO_LONG
    assert refused(comp("bass=g=3,,treble=g=3")) == d.EMPTY_FILTER and refused(comp("bass=g=3,")) == d.EMPTY_FILTER
    assert refused(comp("bass=")) == "The filter “bass” has an “=” but no options after it."
    assert "must be written as name=value" in refused(comp("bass=3")) and "name=value" in refused(comp("bass=g=3:"))
    assert refused(comp("bass=g=3:g=4")) == "The filter “bass” sets its option “g” twice."
    assert refused(comp("9bass=g=3")) == "“9bass” is not the name of a filter."
    # pan: stereo out, each side a sum or difference of the two inputs with gains from 0 to 4
    for flt in ("pan=mono|c0=c0", "pan=5.1|c0=c0|c1=c1", "pan=stereo|c0=c0", "pan=stereo|c1=c1|c0=c0",
                "pan=stereo|c0=c2|c1=c1", "pan=stereo|c0=c0+c0|c1=c1", "pan=stereo|c0=-c0|c1=c1",
                "pan=stereo|c0=9*c0|c1=c1", "pan=stereo|c0=c0|c1=c1|c2=c0", "pan=stereo|c0=fl|c1=fr", "pan",
                "pan=stereo|c0=0.5dB*c0|c1=c1", "pan=stereo|c0=tanh*c0|c1=c1", "pan=stereo|c0=*c0|c1=c1",
                "pan=stereo|c0=c0+|c1=c1", "pan=stereo|c0|c1"):
        text = refused(comp(flt))
        assert text == d.BAD_PAN or "of the filter “pan”" in text, (flt, text)
    assert "largest value of the parameter “x”" in refused(comp("pan=stereo|c0={x}*c0|c1=c1", [N("x", 0, 9, 1, 1)]))
    ok = d.check_component(comp("pan=stereo|c0<c0+{x}*c1|c1=0.25*c1-c0", [N("x", 0, 2, 0.1, 1)]))
    assert d.render(ok, {"x": 0.5}) == "pan=stereo|c0<c0+0.5*c1|c1=0.25*c1-c0"
    assert d.render(ok, {"x": 1}) == "pan=stereo|c0<c0+c1|c1=0.25*c1-c0"


def test_values_are_always_checked_numbers_or_listed_choices():
    c = d.check_component(comp("bass=g={gain}:f={freq}:p={poles},asoftclip=type={curve}",
                               [N("gain", -6, 12, 0.5, 3), N("freq", 20, 20000, 0, 100, unit="Hz"),
                                N("poles", 1, 2, 1, 2), C("curve", ["tanh", "atan"])]))
    clean = lambda **p: d.clean_params(c, p)  # noqa: E731
    assert clean() == {"gain": 3.0, "freq": 100.0, "poles": 2.0, "curve": "tanh"} == d.default_params(c)
    assert clean(gain=99, freq=-5, poles=7, curve="atan") == {"gain": 12.0, "freq": 20.0, "poles": 2.0, "curve": "atan"}
    assert clean(gain=3.26)["gain"] == 3.5 and clean(gain=3.24)["gain"] == 3.0 and clean(gain=-5.9)["gain"] == -6.0
    assert clean(freq=1234.56789012)["freq"] == 1234.56789  # no step: any value, six decimals
    for bad in (float("nan"), float("inf"), -float("inf"), 1e300, 10 ** 400, "12", "3,amovie=x", None, True, [3], {}):
        assert clean(gain=bad, freq=bad, poles=bad) == clean(), bad
    for bad in ("amovie", "tanh,amovie=x", "TANH", "", 1, None, ["atan"], float("nan")):
        assert clean(curve=bad)["curve"] == "tanh", bad
    assert d.clean_params(c, "nope") == clean() and d.clean_params(c, None) == clean()
    # the text FFmpeg gets is written by this module: the names from its tables, the numbers formatted here
    assert d.render(c, {"gain": 1e8, "curve": "x;amovie"}) == "bass=g=12:f=100:p=2,asoftclip=type=tanh"
    assert d.render(c, {"gain": 1e300, "poles": "2:file=x"}) == "bass=g=3:f=100:p=2,asoftclip=type=tanh"
    assert d.render(c, {"gain": -0.0001, "freq": 12345.678}) == "bass=g=0:f=12345.678:p=2,asoftclip=type=tanh"
    assert d.fmt(3.0) == "3" and d.fmt(-0.0) == "0" and d.fmt(0.1 + 0.2) == "0.3" and d.fmt(-1.5) == "-1.5"
    assert d.fmt(1e-9) == "0" and d.fmt(123456789.123456) == "123456789.123456" and d.fmt(0.7071) == "0.7071"
    # a frequency is never above 45 % of the playing sample rate, where a filter would become unstable
    assert d.render(c, {"freq": 20000}, 44100) == "bass=g=3:f=19845:p=2,asoftclip=type=tanh"
    assert d.render(c, {"freq": 20000}, 22050) == "bass=g=3:f=9922.5:p=2,asoftclip=type=tanh"
    assert d.render(c, {"freq": 20000}, 192000) == d.render(c, {"freq": 20000}) == \
        "bass=g=3:f=20000:p=2,asoftclip=type=tanh"
    lit = d.check_component(comp("highpass=f=15000,volume=volume=-6dB,dynaudnorm=p=0.9,alimiter=limit=0.5"))
    assert d.render(lit, {}, 8000) == ("highpass=f=3600,volume=volume=-6dB:precision=double,"
                                       "dynaudnorm=p=0.9:maxgain=4,alimiter=limit=0.5:level=0:latency=1")
    # a choice can also give a number to an option that takes numbers
    num = d.check_component(comp("dynaudnorm=g={speed}:m={boost}dB", [C("speed", [11, 31]), C("boost", [0, 6, 12])]))
    assert d.render(num, {"speed": 31, "boost": 6}) == "dynaudnorm=g=31:m=6dB"
    assert d.render(num, {"speed": 31.0, "boost": "6"}) == "dynaudnorm=g=31:m=0dB"


def test_the_chain_its_state_and_its_filter_text(tmp_path):
    comps, skipped = d.load_components(str(tmp_path / "none"))
    assert comps == d.BUILTIN and skipped == []
    chain = [{"id": "builtin.bass", "on": True, "params": {"gain": 6}},
             {"id": "builtin.width", "on": False, "params": {"width": 2}},
             {"id": "nobody.gone", "on": True, "params": {}},
             {"id": "builtin.gain", "params": {"gain": -3, "extra": 1}}, "junk", {"id": 5}]
    clean = d.clean_chain(chain, comps)
    assert clean == [{"id": "builtin.bass", "on": True, "params": {"gain": 6.0, "freq": 100.0}},
                     {"id": "builtin.width", "on": False, "params": {"width": 2.0}},
                     {"id": "builtin.gain", "on": True, "params": {"gain": -3.0}}]
    assert d.ffmpeg_filter(chain, comps, RATE) == d.PREFIX + ",bass=g=6:f=100:w=0.5,volume=volume=-3dB:precision=double"
    assert d.PREFIX == "aformat=sample_fmts=dbl:channel_layouts=stereo"
    assert d.ffmpeg_filter([], comps) is None and d.ffmpeg_filter(clean[1:2], comps) is None
    assert d.ffmpeg_filter("junk", comps) is None and d.clean_chain(None, comps) == []
    assert len(d.clean_chain([{"id": "builtin.mono"}] * 40, comps)) == d.MAX_CHAIN == 16
    # the same component twice is two entries
    twice = d.ffmpeg_filter([d.new_entry(comps[2]), d.new_entry(comps[2])], comps)
    assert twice == d.PREFIX + ",bass=g=4:f=100:w=0.5,bass=g=4:f=100:w=0.5"
    # a filter this FFmpeg does not have: the component is unavailable, and never passed to FFmpeg
    have = {"bass", "volume"}
    assert d.unavailable(comps[0], have) == "The FFmpeg in use has no filter “crossfeed”, which this component needs."
    assert d.unavailable(comps[2], have) == "" and d.unavailable(comps[0], None) == ""
    both = [d.new_entry(comps[0]), d.new_entry(comps[2])]
    assert d.ffmpeg_filter(both, comps, RATE, have) == d.PREFIX + ",bass=g=4:f=100:w=0.5"
    assert d.ffmpeg_filter(both[:1], comps, RATE, have) is None
    assert d.parse_filters(" T.. acompressor       A->A       Audio compressor.\n .S. bass  A->A  x\n"
                           " ... amovie  |->N  Read audio.\n Filters:\n  T.. = Timeline support\n") == \
        {"acompressor", "bass", "amovie"}
    # the state of player.json
    state = d.clean_state({"on": True, "chain": chain, "vst": [{"path": "/p.so", "on": True}], "junk": 1,
                           "presets": [{"name": "  Night  ", "chain": chain[:1]}, {"name": "night", "chain": []},
                                       {"name": ""}, 5, {"name": "Day", "chain": "x"}]})
    assert state["on"] is True and state["vst"] == [{"path": "/p.so", "on": True, "params": [], "chunk": None,
                                                    "name": "", "vendor": "", "stamp": []}]   # (11c: clean_vst())
    assert [e["id"] for e in state["chain"]] == ["builtin.bass", "builtin.width", "nobody.gone", "builtin.gain"]
    assert state["chain"][3] == {"id": "builtin.gain", "on": True, "params": {"extra": 1.0, "gain": -3.0}}
    assert [p["name"] for p in state["presets"]] == ["Night", "Day"] and state["presets"][1]["chain"] == []
    assert d.clean_state(None) == d.clean_state({"on": "yes", "chain": {}, "vst": {}}) == d.default_state() == \
        {"on": False, "chain": [], "presets": [], "vst": []}
    assert d.clean_state(state) == state
    # what the engine runs, and the Playback info's row
    assert d.summary(state, comps) == "2 active" and d.count_active(state, comps) == 2
    assert d.summary(dict(state, on=False), comps) == "Off" == d.summary(d.default_state(), comps)
    assert d.summary(state, comps, {"bass"}) == "1 active" and d.summary(state, comps, set()) == "Off"
    act = d.active(state, comps)
    assert act is not None and len(act) == 2 and act.filter(RATE) == d.ffmpeg_filter(chain, comps, RATE)
    assert d.active(dict(state, on=False), comps) is None and d.active(state, comps, set()) is None
    assert act == d.active(copy.deepcopy(state), comps) and act != d.active(dict(state, chain=chain[:1]), comps)
    # the player state keeps it
    ps = playerstate.PlayerState.from_json({"dsp": state})
    assert ps.dsp == state and playerstate.PlayerState.from_json(ps.to_json()).to_json() == ps.to_json()
    assert playerstate.PlayerState().to_json()["dsp"] == d.default_state()
    path = str(tmp_path / "player.json")
    playerstate.save(ps, path)
    assert playerstate.load(path).dsp == state


def test_chain_presets_and_their_files(tmp_path):
    comps = d.BUILTIN
    state = d.default_state()
    chain = [d.new_entry(comps[2]), dict(d.new_entry(comps[5]), on=False)]
    assert d.save_preset(state, "  Evening   listening ", chain) == "Evening listening"
    assert d.preset(state, "Evening listening")["chain"] == chain
    with pytest.raises(d.ComponentError, match="You already have a chain called “evening LISTENING”."):
        d.save_preset(state, "evening LISTENING", [])
    with pytest.raises(d.ComponentError) as exc:
        d.save_preset(state, "   ", chain)
    assert str(exc.value) == d.NO_PRESET_NAME
    assert d.save_preset(state, "Evening listening", chain[:1], replace=True) == "Evening listening"
    assert len(state["presets"]) == 1 and state["presets"][0]["chain"] == chain[:1]
    assert d.check_preset_name(state, "evening listening", renaming="Evening listening") == "evening listening"
    d.delete_preset(state, "Evening listening")
    assert state["presets"] == []
    for i in range(d.MAX_PRESETS):
        d.save_preset(state, f"P{i}", [])
    with pytest.raises(d.ComponentError) as exc:
        d.save_preset(state, "One more", [])
    assert str(exc.value) == d.TOO_MANY_PRESETS
    # the file
    text = d.chain_text("Für Elise ♪", chain)
    assert text.endswith("}\n") and "♪" in text
    assert json.loads(text) == {"format": "universal-music-player-dsp-chain", "version": 1, "name": "Für Elise ♪",
                                "chain": chain}
    assert d.parse_chain(text) == ("Für Elise ♪", chain) and d.parse_chain("\ufeff" + text)[1] == chain
    out = str(tmp_path / "chain.json")
    assert d.export_chain("Mine", chain + [{"id": "ann.gone", "on": True, "params": {"x": 1}}], out) == out
    name, got, missing = d.import_chain(out, comps)
    assert (name, got, missing) == ("Mine", chain, ["ann.gone"])
    for bad, why in (("nope", d.NOT_A_CHAIN), ("[1]", d.NOT_A_CHAIN), (json.dumps({"format": d.COMPONENT_FORMAT}),
                                                                       d.NOT_A_CHAIN),
                     (json.dumps({"format": d.CHAIN_FORMAT, "version": 2, "chain": []}), d.CHAIN_NEWER_VERSION),
                     (json.dumps({"format": d.CHAIN_FORMAT, "version": 0, "chain": []}), d.CHAIN_UNKNOWN_VERSION),
                     (json.dumps({"format": d.CHAIN_FORMAT, "version": 1, "chain": {}}), d.CHAIN_NOT_A_LIST),
                     (json.dumps({"format": d.CHAIN_FORMAT, "version": 1, "chain": [{"id": "a.b"}] * 17}),
                      d.CHAIN_TOO_LONG)):
        with pytest.raises(d.ComponentError) as exc:
            d.parse_chain(bad)
        assert str(exc.value) == why
    nameless = tmp_path / "From a friend.json"
    nameless.write_text(json.dumps({"format": d.CHAIN_FORMAT, "version": 1, "chain": chain}), encoding="utf-8")
    assert d.import_chain(str(nameless), comps)[0] == "From a friend"
    with pytest.raises(d.ComponentError) as exc:
        d.import_chain(str(tmp_path / "missing.json"), comps)
    assert str(exc.value) == d.UNREADABLE
    with pytest.raises(d.ComponentError, match="The chain could not be exported: "):
        d.export_chain("Mine", chain, str(tmp_path / "no" / "such" / "folder" / "c.json"))


def test_component_files_load_import_and_delete(tmp_path, monkeypatch):
    folder = tmp_path / "components"
    monkeypatch.setenv(d.COMPONENTS_ENV, str(folder))
    assert d.components_folder() == str(folder)
    assert d.load_components() == (d.BUILTIN, [])  # no folder yet
    src = tmp_path / "downloads"
    src.mkdir()
    for p in EXAMPLES.glob("*.json"):
        shutil.copy(p, src / p.name)
    first = d.import_component(str(src / "vocal-presence.json"))
    assert first["id"] == "examples.vocal-presence" and first["name"] == "Vocal presence"
    assert first["file"] == str(folder / "examples.vocal-presence.json") and not first["builtin"]
    # the file is written again from what was checked, never copied
    (src / "extra.json").write_text(json.dumps(dict(json.loads((src / "tube-warmth.json").read_text()),
                                                    evil="rm -rf", params=json.loads(
                                                        (src / "tube-warmth.json").read_text())["params"])),
                                    encoding="utf-8")
    extra = d.import_component(str(src / "extra.json"))
    assert "evil" not in Path(extra["file"]).read_text(encoding="utf-8")
    assert Path(extra["file"]).read_text(encoding="utf-8") == d.component_text(extra)
    # a taken id gets "-2", a taken name " 2" (in any case), as tabs do
    again = d.import_component(str(src / "vocal-presence.json"))
    assert (again["id"], again["name"]) == ("examples.vocal-presence-2", "Vocal presence 2")
    assert again["file"] == str(folder / "examples.vocal-presence-2.json")
    renamed = dict(json.loads((src / "night-mode.json").read_text()), name="BASS BOOST", id="ann.bass")
    (src / "renamed.json").write_text(json.dumps(renamed), encoding="utf-8")
    assert d.import_component(str(src / "renamed.json"))["name"] == "BASS BOOST 2"  # a built-in's name is taken too
    with pytest.raises(d.ComponentError) as exc:
        d.import_component(first["file"])
    assert str(exc.value) == d.IN_FOLDER
    # files put into the folder by hand: read in file-name order, bad ones skipped with the reason
    (folder / "a-broken.json").write_text("{nope", encoding="utf-8")
    (folder / "b-not.json").write_text(json.dumps({"format": "universal-music-player-tab"}), encoding="utf-8")
    (folder / "c-evil.json").write_text(json.dumps(comp("amovie=x=1")), encoding="utf-8")
    (folder / "d-latin1.json").write_bytes("{\"name\": \"caf\xe9\"}".encode("latin-1"))
    (folder / "e-big.json").write_bytes(b" " * (d.MAX_FILE_BYTES + 1))
    (folder / "z-dup.json").write_text((src / "vocal-presence.json").read_text(), encoding="utf-8")
    (folder / ".hidden.json").write_text("x", encoding="utf-8")
    (folder / "notes.txt").write_text("x", encoding="utf-8")
    (folder / "folder.json").mkdir()
    comps, skipped = d.load_components()
    assert comps[:len(d.BUILTIN)] == d.BUILTIN
    assert [(c["id"], c["name"], os.path.basename(c["file"])) for c in comps[len(d.BUILTIN):]] == [
        ("ann.bass", "BASS BOOST 2", "ann.bass.json"),
        ("examples.tube-warmth", "Tube warmth", "examples.tube-warmth.json"),
        ("examples.vocal-presence-2", "Vocal presence 2", "examples.vocal-presence-2.json"),
        ("examples.vocal-presence", "Vocal presence", "examples.vocal-presence.json"),
        ("examples.vocal-presence-3", "Vocal presence 3", "z-dup.json")]
    assert dict(skipped) == {"a-broken.json": d.NOT_A_COMPONENT, "b-not.json": d.NOT_A_COMPONENT,
                             "d-latin1.json": d.NOT_A_COMPONENT, "e-big.json": d.TOO_LARGE,
                             "c-evil.json": refused(comp("amovie=x=1"))}
    assert [n for n, _ in skipped] == sorted(n for n, _ in skipped)
    # delete: the file goes; a built-in component has none
    assert d.delete_component(comps[-1]) and not (folder / "z-dup.json").exists()
    assert not d.delete_component(comps[-1]) and not d.delete_component(d.BUILTIN[0])
    assert d.component_file_name("con.x") == "_con.x.json" and d.component_file_name("ann.eq") == "ann.eq.json"
    assert d.unique_id("a.b", ["a.b", "a.b-2"]) == "a.b-3" and d.unique_id("x" * 64, ["x" * 64]) == "x" * 62 + "-2"
    assert d.unique_name("N" * 60, ["n" * 60]) == "N" * 58 + " 2"
    with pytest.raises(d.ComponentError) as exc:
        d.import_component(str(src / "nope.json"))
    assert str(exc.value) == d.UNREADABLE


def test_the_documentation_names_every_allowed_filter_and_the_open_formats():
    doc = (ROOT / "docs" / "components.md").read_text(encoding="utf-8")
    for name, (options, fixed, ensure) in d.ALLOWED_FILTERS.items():
        assert f"`{name}`" in doc, f"docs/components.md does not name the filter {name}"
        for opt in options:
            assert f"`{opt}`" in doc, f"docs/components.md does not name the option {opt} of {name}"
    for word in (d.COMPONENT_FORMAT, d.CHAIN_FORMAT, "universal-music-player-tab", "universal-music-player-layout",
                 d.COMPONENTS_ENV, "VST", "themes", "builtin."):
        assert word in doc, word
    for p in EXAMPLES.glob("*.json"):
        assert p.name in doc, f"docs/components.md does not mention the example {p.name}"
    # the examples in the text itself: a component that loads and that FFmpeg accepts, and a chain file
    blocks = re.findall(r"```json\n(.*?)```", doc, re.S)
    assert len(blocks) == 2, len(blocks)
    c = d.parse_component(blocks[0])
    assert (c["id"], [p["key"] for p in c["params"]]) == ("ann.presence", ["gain", "width"])
    if shutil.which("ffmpeg"):
        text = d.ffmpeg_filter([d.new_entry(c)], [c], 44100)
        assert subprocess.run(["ffmpeg"] + d.probe_args(text), capture_output=True).returncode == 0, text
    name, chain = d.parse_chain(blocks[1])
    assert name == "Evening" and [e["id"] for e in d.clean_chain(chain, d.BUILTIN + [c])] == ["builtin.bass", "ann.presence"]
    # every built-in component is named, and the count is right
    assert "thirteen built-in components" in doc and len(d.BUILTIN) == 13
    for b in d.BUILTIN:
        assert b["name"] in doc, b["name"]


_NUM = re.compile(r"(?<![A-Za-z0-9_.])-?\d+(?:\.\d+)?(?:e[-+]?\d+)?")


def _same(a, b, where="") -> None:
    """`a` equals `b`, numbers (also those inside texts, such as a filter's coefficients)
    to 12 digits: the maths library of another system can differ in the last digit (the
    equalizer's pre-amp came out as -5.268723022700579 dB on the Windows runner)."""
    if isinstance(a, dict) and isinstance(b, dict):
        assert a.keys() == b.keys(), f"{where}: keys {sorted(a)} != {sorted(b)}"
        for k in a:
            _same(a[k], b[k], f"{where}.{k}")
    elif isinstance(a, list) and isinstance(b, list):
        assert len(a) == len(b), f"{where}: {len(a)} items != {len(b)}"
        for i, (x, y) in enumerate(zip(a, b)):
            _same(x, y, f"{where}[{i}]")
    elif isinstance(a, float) or isinstance(b, float):
        assert (math.isnan(a) and math.isnan(b)) or math.isclose(a, b, rel_tol=1e-12, abs_tol=1e-12), \
            f"{where}: {a} != {b}"
    elif isinstance(a, str) and isinstance(b, str) and a != b:
        assert _NUM.sub("#", a) == _NUM.sub("#", b), f"{where}: {a!r} != {b!r}"
        for x, y in zip(_NUM.findall(a), _NUM.findall(b)):
            assert math.isclose(float(x), float(y), rel_tol=1e-12, abs_tol=1e-12), f"{where}: {x} != {y} in {a!r}"
    else:
        assert a == b, f"{where}: {a!r} != {b!r}"


def test_rust_vectors_hold_pythons_answers(tmp_path):
    out = tmp_path / "python_dspchain.json"
    subprocess.run([os.sys.executable, str(ROOT / "rust" / "tools" / "gen_dspchain_vectors.py"), str(out)], check=True)
    try:
        _same(json.loads(out.read_text(encoding="utf-8")), json.loads(VECTORS.read_text(encoding="utf-8")))
    except AssertionError as exc:
        raise AssertionError(f"run rust/tools/gen_dspchain_vectors.py: {exc}") from None
    assert _NUM.findall("volume=-5.268723022700578dB,b0=1e-05:a1=2") == ["-5.268723022700578", "1e-05", "2"]
    _same({"f": "volume=-5.268723022700578dB"}, {"f": "volume=-5.268723022700579dB"})
    with pytest.raises(AssertionError):
        _same({"f": "volume=-5.2687dB"}, {"f": "volume=-5.2688dB"})



@needs_ffmpeg
def test_a_song_started_after_a_change_is_not_restarted_again(tmp_path):
    """A change of the chain (or the equalizer) restarts the song at its position a moment
    later; a song or a position started in that moment already has the change, so the
    restart is dropped and no sample is heard twice (the macOS arm64 runner played 0.05 s
    twice when the restart came after the new song had started)."""
    path = int_song(tmp_path / "s.flac", 1.0, 44100, 16)
    out = ManualOutput()
    p = Player(out)
    p.play(path)
    out.pull(4410)
    p.set_dsp(_chain({"id": "builtin.gain", "on": True, "params": {"gain": -6.0}}))
    assert p._eq_timer is not None, "the change waits to be heard"
    p.play(path)
    assert p._eq_timer is None, "the new song has the change already"
    time.sleep(player.EQ_RESTART_DELAY_S * 4)  # where the restart would have come
    got, events = pull_all(p, out, block=999)
    assert events[-1] == ("finished", path) and got.shape == (44100, 2), got.shape
    # the equalizer's restart likewise
    p.play(path)
    out.pull(4410)
    p.set_eq(dict(eq.default_state(), enabled=True, graphic=dict(eq.default_state()["graphic"], enabled=True,
                                                                     gains=[6.0] + [0.0] * 9)))
    assert p._eq_timer is not None
    p.seek(0.0)
    assert p._eq_timer is None
    time.sleep(player.EQ_RESTART_DELAY_S * 4)
    got, _ = pull_all(p, out, block=999)
    assert got.shape == (44100, 2), got.shape

# ------------------------------------------------------- through real FFmpeg ---
def _signals(rate=RATE, seconds=0.75):
    n = int(rate * seconds)
    t = np.arange(n) / rate
    out = {}
    for f in (40, 1000, 8000):
        x = 0.25 * np.sin(2 * np.pi * f * t)
        out[f"sine{f}"] = np.stack([x, x], 1)
    x = 0.25 * np.sin(2 * np.pi * 1000 * t)
    out["left"] = np.stack([x, 0 * x], 1)
    out["anti"] = np.stack([x, -x], 1)
    out["quiet"] = np.stack([x, x], 1) * 0.02      # -46 dBFS: what a leveller would raise
    impulse = np.zeros((n, 2))
    impulse[n // 2] = 0.25
    out["impulse"] = impulse
    return out


def _through(af, x, rate=RATE):
    p = subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-f", "f32le", "-ar", str(rate), "-ac", "2", "-i",
                        "pipe:0", "-af", af, "-f", "f32le", "-ac", "2", "pipe:1"], input=x.astype("<f4").tobytes(),
                       capture_output=True)
    assert p.returncode == 0, (af, p.stderr.decode("utf-8", "replace")[-400:])
    return np.frombuffer(p.stdout, "<f4").reshape(-1, 2)


def _db(a):
    return 20 * math.log10(max(float(a), 1e-12))


def _settings(c):
    """The parameter sets a component is measured at: its defaults, everything at its
    smallest, everything at its largest, and each parameter alone at each end."""
    ends = [([p["min"], p["max"]] if p["kind"] == "number" else [x["value"] for x in p["choices"]])
            for p in c["params"]]
    keys = [p["key"] for p in c["params"]]
    default = d.default_params(c)
    sets = [default]
    if keys:
        sets += [dict(zip(keys, [e[0] for e in ends])), dict(zip(keys, [e[-1] for e in ends]))]
        for k, e in zip(keys, ends):
            sets += [dict(default, **{k: v}) for v in e]
    seen, out = set(), []
    for s in sets:
        key = json.dumps(s, sort_keys=True)
        if key not in seen:
            seen.add(key)
            out.append(s)
    return out


def _measure(c):
    """(worst gain in dB over the tones, gain of the 1 kHz tone at the defaults) of a
    component, after checking that it keeps every signal's length and timing."""
    signals = _signals()
    jobs = [(params, name) for params in _settings(c) for name in signals]

    def one(job):
        params, name = job
        af = d.ffmpeg_filter([{"id": c["id"], "on": True, "params": params}], [c], RATE)
        return _through(af, signals[name])

    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(one, jobs))
    worst, at_default = -999.0, None
    for (params, name), y in zip(jobs, results):
        x = signals[name]
        # an echo (aecho) adds its tail after the last sample, as long as its delay; nothing else adds a sample
        delay = re.search(r"aecho=[^,]*delays=([0-9.]+)", d.render(c, params, RATE))
        tail = round(float(delay.group(1)) * RATE / 1000) if delay else 0
        assert tail <= d.ECHO_MAX_MS * RATE / 1000
        assert len(y) == len(x) + tail, f"{c['name']} {params}: {len(x)} frames became {len(y)}"
        y = y[:len(x)]
        assert np.isfinite(y).all(), f"{c['name']} {params}: not a number in the output"
        if name == "impulse":
            if np.abs(y).max() > 1e-4:  # (a mono mix of nothing, a removed centre: nothing left to find)
                assert int(np.abs(y).sum(1).argmax()) == len(x) // 2, f"{c['name']} {params}: the timing moved"
            continue
        half = len(x) // 2  # the settled part
        gain = _db(np.sqrt((y[half:] ** 2).mean())) - _db(np.sqrt((x[half:] ** 2).mean()))
        worst = max(worst, gain)
        if name == "sine1000" and params == d.default_params(c):
            at_default = gain
    return worst, at_default


@needs_ffmpeg
def test_every_builtin_is_safe_for_the_ears_and_keeps_length_and_timing():
    """Each built-in component through the real FFmpeg, at its defaults and at its extremes:
    no tone comes out more than 12 dB louder, nothing is silenced by mistake, and not a
    sample is added, lost or moved (the seek bar and gapless playback count samples)."""
    have = ffmpeg_filters()
    measured = 0
    for c in d.BUILTIN:
        if d.unavailable(c, have):
            continue  # this FFmpeg build lacks the filter: the apps show the component as unavailable
        worst, at_default = _measure(c)
        assert worst <= 12.05, f"{c['name']} can raise the level by {worst:.2f} dB"
        assert at_default is not None and -12.0 <= at_default <= 12.0, f"{c['name']}: {at_default} dB at its defaults"
        measured += 1
    assert measured >= 8, "this FFmpeg build lacks most of the filters the built-in components use"


@needs_ffmpeg
def test_every_example_keeps_length_and_timing():
    have = ffmpeg_filters()
    for c in examples():
        if d.unavailable(c, have):
            continue
        worst, _ = _measure(c)
        assert worst <= 12.05, f"{c['name']} can raise the level by {worst:.2f} dB"


@needs_ffmpeg
def test_real_ffmpeg_accepts_every_builtin_and_example_and_each_allowed_option(tmp_path):
    """`ffmpeg -f lavfi -i anullsrc -af <filter> -t 0.1 -f null -` for each component (at
    its defaults and extremes, at 44.1 and 8 kHz) and for each option of ALLOWED_FILTERS at
    both ends of what a component may give it; a filter this build lacks is skipped."""
    have = ffmpeg_filters()
    texts = []
    for c in d.BUILTIN + examples():
        if d.unavailable(c, have):
            continue
        for params in _settings(c):
            for rate in (44100, 8000):
                texts.append((d.ffmpeg_filter([{"id": c["id"], "on": True, "params": params}], [c], rate), rate))
    for name, (options, fixed, ensure) in d.ALLOWED_FILTERS.items():
        if name == "pan" or name not in have:
            continue
        for key, spec in options.items():
            values = list(spec[1:]) if spec[0] == "word" else [d.fmt(spec[1]), d.fmt(spec[2])]
            for v in values:
                c = d.check_component(comp(f"{name}={key}={v}"))
                texts.append((d.ffmpeg_filter([d.new_entry(c)], [c], 48000), 48000))

    def accepted(job):
        text, rate = job
        p = subprocess.run(["ffmpeg"] + d.probe_args(text, rate), capture_output=True)
        return p.returncode, p.stderr.decode("utf-8", "replace")[-300:]

    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(accepted, texts))
    bad = [(t, err) for (t, _), (rc, err) in zip(texts, results) if rc != 0]
    assert not bad, bad[:5]
    assert len(texts) > 150
    # ... and FFmpeg does refuse what the checks refuse to write (the probe is a real test)
    assert subprocess.run(["ffmpeg"] + d.probe_args("nosuchfilter=1"), capture_output=True).returncode != 0


@needs_ffmpeg
def test_levels_written_in_db_mean_what_they_say():
    x = _signals()["sine1000"]
    c = d.check_component(comp("volume=volume={g}dB", [N("g", -24, 12, 0.5, 0)]))
    for db_value in (-6.0, 6.0, 12.0, -24.0):
        y = _through(d.ffmpeg_filter([{"id": c["id"], "on": True, "params": {"g": db_value}}], [c], RATE), x)
        assert abs(_db(np.abs(y).max()) - _db(np.abs(x).max()) - db_value) < 0.01
    half = d.check_component(comp("volume=volume=0.5"))
    y = _through(d.ffmpeg_filter([d.new_entry(half)], [half], RATE), x)
    assert np.allclose(y, x * 0.5, atol=1e-6)


# ---------------------------------------------------------------- the engine ---
def _chain(*entries):
    return d.active({"on": True, "chain": list(entries)}, d.BUILTIN)


def _bass(gain=6.0):
    return {"id": "builtin.bass", "on": True, "params": {"gain": gain}}


class _Refused(d.Active):
    """A chain whose filter text FFmpeg refuses (the checks never let one through, so the
    test makes it by hand: an FFmpeg older than the option a component uses does this)."""

    def filter(self, rate=0.0):
        return d.PREFIX + ",bass=g=3:nosuchoption=1"


@needs_ffmpeg
def test_engine_runs_the_chain_after_the_equalizer_and_leaves_the_samples_alone_without_it(tmp_path):
    a = song(tmp_path / "a.flac", 1.0)
    ref = decoded(a)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    # off, empty, or only switched-off entries: exactly the decoded samples, and no chain in the filters
    for state in ({"on": False, "chain": [_bass()]}, {"on": True, "chain": []},
                  {"on": True, "chain": [dict(_bass(), on=False)]}):
        p.set_dsp(d.active(state, d.BUILTIN))
        info = player.SongInfo(a, RATE, 2, 1.0, 16)
        assert player.filter_chain(info, RATE, p._eq_used(), dsp=p._dsp_used()) is None
        p.play(a)
        got, events = pull_all(p, out)
        assert events[-1] == ("finished", a) and np.array_equal(got, ref), state
    # on: what FFmpeg gives with the equalizer's filters and then the chain's
    act = _chain(_bass(6.0), {"id": "builtin.swap", "on": True, "params": {}})
    state = rock()
    p.set_eq(state)
    p.set_dsp(act)
    chain = player.filter_chain(player.SongInfo(a, RATE, 2, 1.0, 16), RATE, p._eq_used(), dsp=p._dsp_used())
    eq_text = eq.ffmpeg_filter(state, RATE)
    assert chain == f"aformat=sample_fmts=dbl,{eq_text},{d.PREFIX},bass=g=6:f=100:w=0.5,pan=stereo|c0=c1|c1=c0"
    p.play(a)
    got, events = pull_all(p, out)
    want = decoded(a, extra=("-af", chain))
    assert events[-1] == ("finished", a) and len(got) == len(ref), "the chain changed the song's length"
    assert np.array_equal(got, want) and not np.allclose(got, ref, atol=1e-3)
    assert p.dsp_error == "" and p.output_info()["dsp_error"] == ""
    p.close()


@needs_ffmpeg
def test_a_change_of_the_chain_is_heard_at_once_and_gapless_songs_stay_gapless(tmp_path):
    a = song(tmp_path / "a.flac", 1.5, seed=1)
    b = song(tmp_path / "b.flac", 0.7, seed=2)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.play(a)
    first = out.pull(4410)
    assert np.array_equal(first, decoded(a)[:4410])
    gen = p._gen
    act = _chain({"id": "builtin.gain", "on": True, "params": {"gain": -6.0}})
    p.set_dsp(act)
    assert wait_for(lambda: p._eq_timer is None and p._gen > gen), "the decoder did not restart"
    assert p.position() == pytest.approx(0.1, abs=1e-3)  # at the position, not from the start
    pos = int(round(p.position() * RATE))
    after = out.pull(2000)
    want = decoded(a, extra=("-af", act.filter(RATE)))
    assert np.allclose(after, want[pos:pos + 2000], atol=1e-6)
    # the same chain again: nothing restarts
    gen = p._gen
    p.set_dsp(_chain({"id": "builtin.gain", "on": True, "params": {"gain": -6.0}}))
    assert p._eq_timer is None and p._gen == gen
    # two songs with the chain on: one stream, not a sample more or less than the two songs have
    p.play(a)
    p.set_next(b)
    got, events = pull_all(p, out, block=777)
    ref = np.concatenate([decoded(x, extra=("-af", act.filter(RATE))) for x in (a, b)])
    assert events == [("advanced", b), ("finished", b)]
    assert len(got) == len(decoded(a)) + len(decoded(b)) == len(ref) and np.array_equal(got, ref)
    # off again while playing: the samples are the file's again
    p.play(a)
    out.pull(1000)
    gen = p._gen
    p.set_dsp(None)
    assert wait_for(lambda: p._eq_timer is None and p._gen > gen)
    pos = int(round(p.position() * RATE))
    assert np.allclose(out.pull(1000), decoded(a)[pos:pos + 1000], atol=1e-6)
    p.close()


@needs_ffmpeg
def test_a_chain_ffmpeg_refuses_never_silences_the_player(tmp_path):
    a = song(tmp_path / "a.flac", 0.8, seed=1)
    b = song(tmp_path / "b.flac", 0.5, seed=2)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.set_dsp(_Refused(_chain(_bass()).entries))
    p.play(a)
    p.set_next(b)
    got, events = pull_all(p, out)
    # both songs played, without the chain, and the engine says why
    assert events == [("advanced", b), ("finished", b)], events
    assert np.array_equal(got, np.concatenate([decoded(a), decoded(b)]))
    assert "nosuchoption" in p.dsp_error.lower() or "option" in p.dsp_error.lower(), p.dsp_error
    assert p.output_info()["dsp_error"] == p.dsp_error
    # another chain is tried again, and works
    good = _chain(_bass(3.0))
    p.set_dsp(good)
    assert p.dsp_error == ""
    p.play(a)
    got, events = pull_all(p, out)
    assert events[-1] == ("finished", a) and np.array_equal(got, decoded(a, extra=("-af", good.filter(RATE))))
    # a file that cannot be played at all is not the chain's fault
    broken = tmp_path / "broken.flac"
    broken.write_bytes(b"fLaC" + b"\x00" * 64)
    p.play(str(broken), info=player.SongInfo(str(broken), RATE, 2, 1.0, 16))
    _, events = pull_all(p, out)
    assert events[-1][0] == "error" and p.dsp_error == ""
    p.close()


@needs_ffmpeg
@pytest.mark.parametrize("bits,rate,fmt", [(16, 44100, "i16"), (24, 96000, "i32")])
def test_bit_perfect_playback_follows_the_equalizers_rule(tmp_path, bits, rate, fmt):
    """An active chain is applied (with dither for an integer device) and the Bit-perfect
    line says so; with the chain off or empty the device gets the file's own integers."""
    path = int_song(tmp_path / f"d{bits}.flac", 1.0, rate, bits)
    out = ManualOutput()
    p = Player(out)
    p.set_bit_perfect(True)
    want = ints(path, bits).reshape(-1, 2)
    for state in ({"on": False, "chain": [_bass()]}, {"on": True, "chain": []}):
        p.set_dsp(d.active(state, d.BUILTIN))
        p.play(path)
        got, events = pull_all(p, out, block=999)
        assert events[-1] == ("finished", path) and np.array_equal(got.astype(np.int64), want), state
    p.play(path)
    out.pull(1000)
    assert p.output_info()["bit_perfect"].startswith("Yes: ")
    act = _chain({"id": "builtin.gain", "on": True, "params": {"gain": -6.0}})
    p.set_dsp(act)
    p.play(path)
    got, events = pull_all(p, out, block=999)
    assert events[-1] == ("finished", path) and out.opened[-1] == rate and out.opened_formats[-1] == fmt
    assert got.shape == want.shape and not np.array_equal(got.astype(np.int64), want)
    top = float(1 << (15 if fmt == "i16" else 31))
    ref = decoded(path, extra=("-af", act.filter(rate))).astype(np.float64) * top
    assert np.max(np.abs(got.astype(np.float64) - ref)) < 1.5, "more than the dither and rounding"
    if fmt == "i16":
        assert 0.2 < np.mean(got != np.rint(ref)) < 0.7, "the changed samples were not dithered"
    p.play(path)
    out.pull(1000)
    khz = player.fmt_khz(rate)
    assert p.output_info()["bit_perfect"] == \
        f"No: The DSP chain is on, so the samples are changed. The device still runs at {khz}."
    p.set_eq(rock())
    assert p.output_info()["bit_perfect"] == (
        "No: The equalizer is on, so the samples are changed. The DSP chain is on, so the samples are changed. "
        f"The device still runs at {khz}.")
    p.close()


@needs_ffmpeg
def test_order_matters_and_each_entry_is_heard_in_the_engine(tmp_path):
    """The chain runs in the order of its entries (balance, then mono makes both sides alike;
    mono, then balance does not), and an entry switched off is left out."""
    a = song(tmp_path / "a.flac", 0.5, seed=3)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    balance = {"id": "builtin.balance", "on": True, "params": {"balance": -0.8}}
    mono = {"id": "builtin.mono", "on": True, "params": {}}
    got = {}
    for name, chain in (("balance first", [balance, mono]), ("mono first", [mono, balance]),
                        ("mono off", [dict(mono, on=False), balance])):
        p.set_dsp(_chain(*chain))
        p.play(a)
        got[name], events = pull_all(p, out)
        assert events[-1] == ("finished", a)
    assert np.array_equal(got["balance first"][:, 0], got["balance first"][:, 1])
    assert not np.array_equal(got["mono first"][:, 0], got["mono first"][:, 1])
    only_balance = decoded(a, extra=("-af", _chain(balance).filter(RATE)))
    assert np.array_equal(got["mono off"], only_balance)
    p.close()


# ------------------------------------------------------------ the DSP Manager ---
def _gui_env(tmp_path, language="English", theme="Light"):
    from test_audio_gui_25 import _env, make_library

    music, songs = make_library(tmp_path, seconds=4)
    comps = tmp_path / "components"
    comps.mkdir()
    shutil.copy(EXAMPLES / "vocal-presence.json", comps / "vocal-presence.json")
    (comps / "broken.json").write_text("{not json", encoding="utf-8")
    env = _env(tmp_path, music, language=language, theme=theme)
    env["REALHIRES_COMPONENTS"] = str(comps)
    return env, songs


GUI_HELPERS = """
import tkinter as tk
from realhires import dspchain as d, player_gui, player_dsp, playerstate
from realhires.i18n import tr, tr_text
player_gui.messagebox.askyesno = lambda *a, **k: True
player_dsp.messagebox.askyesno = lambda *a, **k: True

def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)

def wait(cond, then, timeout=120.0, what="", start=None):
    start = start or time.monotonic()
    if cond():
        return root.after(50, then)
    assert time.monotonic() - start < timeout, "timed out: " + what
    root.after(100, lambda: wait(cond, then, timeout, what, start))

def chain_ids():
    return [e["id"] for e in app.state.dsp["chain"]]

def saved():
    return playerstate.load().dsp

def click(widget, x, y, release=True):
    widget.event_generate("<ButtonPress-1>", x=x, y=y)
    if release:
        widget.event_generate("<ButtonRelease-1>", x=x, y=y)

def press_button(parent, text):
    # the PillButton showing `text` among the children of `parent`
    found = []
    def walk(w):
        for c in w.winfo_children():
            if isinstance(c, player_dsp.PillButton) and c.text == text:
                found.append(c)
            walk(c)
    walk(parent)
    assert found, text
    b = found[0]
    b.event_generate("<ButtonRelease-1>", x=5, y=5)
    return b

root = tk.Tk()
root.geometry(os.environ.get("DSP_GEOMETRY", "1024x740+0+0"))  # the CI runners' 1024 x 768 screens
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
"""


@needs_ffmpeg
@needs_miniaudio
@needs_gui
def test_dsp_manager_in_the_player(tmp_path):
    env, songs = _gui_env(tmp_path)
    exported = tmp_path / "evening.json"
    other = tmp_path / "downloads"
    other.mkdir()
    shutil.copy(EXAMPLES / "night-mode.json", other / "night.json")
    (other / "evil.json").write_text(json.dumps(comp("amovie=x=1", cid="ann.evil", name="Evil")), encoding="utf-8")
    (other / "friend.json").write_text(json.dumps(
        {"format": d.CHAIN_FORMAT, "version": 1, "name": "From a friend",
         "chain": [{"id": "builtin.treble", "on": True, "params": {"gain": 6}}, {"id": "nobody.gone"}]}),
        encoding="utf-8")
    body = f"""
S = {json.dumps(songs)}
EXPORTED, OTHER = {str(exported)!r}, {str(other)!r}
""" + GUI_HELPERS + """
def loaded():
    assert app.components[-1]["id"] == "examples.vocal-presence", [c["id"] for c in app.components]
    assert [n for n, _ in app.component_problems] == ["broken.json"]
    app.play_list([app.by_path[S["Loud"]]], 0)
    wait(lambda: app.engine.position() > 0.2 and app.dsp_filters is not None, playing, what="playing")

def playing():
    # a right click on the equalizer button opens the DSP Manager
    app.bar.eq.event_generate("<Button-3>", x=5, y=5)
    root.update()
    w = app.dsp_window
    assert w is not None and w.win.winfo_exists() and w.win.title() == "DSP Manager"
    sw, sh = w.win.winfo_screenwidth(), w.win.winfo_screenheight()
    assert w.win.winfo_width() <= sw and w.win.winfo_height() <= sh - 60, (w.win.winfo_width(), w.win.winfo_height())
    assert not app.state.dsp["on"] and app.engine._dsp is None and w.status.cget("text") == "Off"
    # Available: the built-in components, then the installed ones; the broken file says why
    builtin = w.avail.get_children("g:builtin")
    assert [i[2:] for i in builtin] == [c["id"] for c in d.BUILTIN]
    assert w.avail.get_children("g:installed") == ("c:examples.vocal-presence",)
    assert w.problems.cget("text") == "broken.json: " + d.NOT_A_COMPONENT
    # add Bass boost (choose and Add) and Swap (Return): the chain is on and heard at once
    w.avail.selection_set("c:builtin.bass"); root.update()
    assert "Raises the low frequencies." in w.desc.cget("text")
    press_button(w.win, "Add")
    w.avail.selection_set("c:builtin.swap"); w.avail.focus_set(); root.update()
    w.avail.event_generate("<Return>")
    root.update()
    assert chain_ids() == ["builtin.bass", "builtin.swap"] and app.state.dsp["on"]
    assert app.engine._dsp == app.dsp_active() and len(app.engine._dsp) == 2
    assert saved()["chain"] == app.state.dsp["chain"]
    assert w.status.cget("text") == "2 active"
    wait(lambda: app.engine._eq_timer is None, reorder, what="the restart")

def reorder():
    w = app.dsp_window
    t = w.active
    # drag Swap above Bass boost
    x0, y0, _, h0 = t.bbox("e0")
    x1, y1, _, h1 = t.bbox("e1")
    t.event_generate("<ButtonPress-1>", x=x1 + 80, y=y1 + h1 // 2)
    t.event_generate("<B1-Motion>", x=x0 + 80, y=y0 + h0 // 2)
    t.event_generate("<ButtonRelease-1>", x=x0 + 80, y=y0 + h0 // 2)
    root.update()
    assert chain_ids() == ["builtin.swap", "builtin.bass"], chain_ids()
    assert [e["id"] for e in saved()["chain"]] == chain_ids()
    assert app.engine._dsp.filter(44100).endswith("pan=stereo|c0=c1|c1=c0,bass=g=4:f=100:w=0.5")
    # a click on the On column switches an entry off and on
    x, y, _, h = t.bbox("e0")
    click(t, x + 10, y + h // 2)
    root.update()
    assert app.state.dsp["chain"][0]["on"] is False and t.set("e0", "on") == "Off"
    assert len(app.engine._dsp) == 1 and w.status.cget("text") == "1 active"
    click(t, x + 10, y + h // 2)
    root.update()
    assert app.state.dsp["chain"][0]["on"] is True
    # Up and Down
    t.selection_set("e1"); root.update()
    press_button(w.win, "Up")
    root.update()
    assert chain_ids() == ["builtin.bass", "builtin.swap"] and w.selected == 0
    # the parameters of the selected entry: a slider snaps to its step, Reset gives the defaults
    rows = w.p_rows
    assert set(rows) == {"gain", "freq"} and w.p_title.cget("text") == "Bass boost"
    slider, value = rows["gain"]
    slider.command(9.3, True)
    root.update()
    assert app.state.dsp["chain"][0]["params"]["gain"] == 9.5 and value.cget("text") == "9.5 dB"
    assert "bass=g=9.5:f=100" in app.engine._dsp.filter(44100)
    press_button(w.win, "Reset")
    root.update()
    assert app.state.dsp["chain"][0]["params"] == {"gain": 4.0, "freq": 100.0}
    # a choice is a menu (the leveller's Response)
    w.avail.selection_set("c:builtin.leveller"); root.update()
    w.add_selected(); root.update()
    box, _ = w.p_rows["speed"]
    assert box.get() == "Normal" and list(box.cget("values")) == ["Fast", "Normal", "Slow"]
    box.current(2); box.event_generate("<<ComboboxSelected>>"); root.update()
    assert app.state.dsp["chain"][2]["params"]["speed"] == 101.0
    presets()

def presets():
    w = app.dsp_window
    assert w.save_preset("Evening") == "Evening" and w.v_preset.get() == "Evening"
    assert [p["name"] for p in saved()["presets"]] == ["Evening"]
    assert w.export_chain(EXPORTED) == EXPORTED
    text = open(EXPORTED, encoding="utf-8").read()
    assert d.parse_chain(text)[0] == "Evening" and len(d.parse_chain(text)[1]) == 3
    # another chain, then the preset again
    w.remove_entry(); w.remove_entry(); root.update()
    assert len(chain_ids()) == 1
    w.load_preset("Evening"); root.update()
    assert chain_ids() == ["builtin.bass", "builtin.swap", "builtin.leveller"]
    # importing a chain file: kept as a preset (a taken name gets " 2"), loaded; what is missing is said
    assert w.import_chain(EXPORTED) == "Evening 2"
    assert w.import_chain(os.path.join(OTHER, "friend.json")) == "From a friend"
    assert chain_ids() == ["builtin.treble"] and "nobody.gone" in w.note.cget("text")
    w.v_preset.set("Evening 2"); w.delete_preset(confirm=False)
    assert [p["name"] for p in saved()["presets"]] == ["Evening", "From a friend"]
    components()

def components():
    w = app.dsp_window
    # importing a component file copies it into the components folder
    c = w.import_component(os.path.join(OTHER, "night.json"))
    assert c is not None and os.path.dirname(c["file"]) == os.environ["REALHIRES_COMPONENTS"]
    # (in file-name order: the copy is called after its id, "examples.night-mode.json")
    assert w.avail.get_children("g:installed") == ("c:examples.night-mode", "c:examples.vocal-presence")
    assert w.import_component(os.path.join(OTHER, "evil.json")) is None
    assert w.note.cget("text").startswith("The FFmpeg filter “amovie” cannot be used")
    # a component in the chain, then removed: its file is deleted and it leaves the chain
    w.avail.selection_set("c:examples.night-mode"); root.update()
    w.add_selected(); root.update()
    assert chain_ids() == ["builtin.treble", "examples.night-mode"]
    assert w.remove_component(confirm=False)
    assert not os.path.exists(c["file"]) and chain_ids() == ["builtin.treble"]
    opened = []
    assert w.open_folder(opener=opened.append) == os.environ["REALHIRES_COMPONENTS"] and opened
    # a component of the chain that is not installed any more is shown, and can be removed
    app.state.dsp["chain"].append({"id": "nobody.gone", "on": True, "params": {}})
    w.refresh(); root.update()
    assert w.active.set("e1", "name") == "nobody.gone (not installed)"
    w.active.selection_set("e1"); root.update()
    w.remove_entry(); root.update()
    # FFmpeg refused the chain: the status line and Playback info's row say so
    app.engine._dsp_error = "Option not found"
    w._show_status()
    assert d.REFUSED in w.status.cget("text")
    app.engine._dsp_error = ""
    info()

def info():
    # Playback info's DSP row: the summary, and DSP Manager… brings the same window
    app.open_info(); root.update()
    rows = dict(next(r for s, r in app.info_window.sections if s == tr("Output")))
    assert rows["DSP"] == "1 active", rows
    row = app.info_window.controls["dsp"]
    assert row.shown.cget("text") == "1 active"
    before = app.dsp_window
    press_button(row.frame, "DSP Manager…")
    root.update()
    assert app.dsp_window is before
    app.info_window.close()
    # DSP off: nothing runs, the chain is kept
    w = app.dsp_window
    w.v_on.set(False); w._toggle_on(); root.update()
    assert app.engine._dsp is None and saved()["on"] is False and chain_ids() == ["builtin.treble"]
    # Esc closes it; Settings → Playback opens it again
    w.win.event_generate("<<Close>>"); root.update()
    assert app.dsp_window is None
    app.show_page("settings", group="Playback"); root.update()
    press_button(app.pages["settings"], "DSP Manager…")
    root.update()
    assert app.dsp_window is not None and app.dsp_window.win.winfo_exists()
    app.dsp_window.close()
    print("OK", flush=True)
    app.quit()

wait(lambda: len(app.tracks) == 3, loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)


@needs_ffmpeg
@needs_miniaudio
@needs_gui
def test_dsp_manager_in_japanese(tmp_path):
    env, songs = _gui_env(tmp_path, language="日本語", theme="Dark")
    body = GUI_HELPERS + """
def loaded():
    w = app.open_dsp()
    root.update()
    assert w.win.title() == tr("DSP Manager") != "DSP Manager"
    sw, sh = w.win.winfo_screenwidth(), w.win.winfo_screenheight()
    assert w.win.winfo_width() <= sw and w.win.winfo_height() <= sh - 60
    # the built-in components are translated, the others shown as their authors wrote them
    names = [w.avail.item(i, "text") for i in w.avail.get_children("g:builtin")]
    assert names[0] == tr("Crossfeed for headphones") != "Crossfeed for headphones", names
    assert w.avail.item("c:examples.vocal-presence", "text") == "Vocal presence"
    w.avail.selection_set("c:builtin.compressor"); root.update()
    w.add_selected(); root.update()
    assert w.p_title.cget("text") == tr("Compressor")
    assert w.status.cget("text") == tr_text("1 active") != "1 active"
    assert w.problems.cget("text").startswith("broken.json")
    assert tr_text(d.NOT_A_COMPONENT) in w.problems.cget("text") and d.NOT_A_COMPONENT not in w.problems.cget("text")
    w.close()
    print("OK", flush=True)
    app.quit()

wait(lambda: len(app.tracks) == 3, loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)
