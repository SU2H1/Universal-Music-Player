#!/usr/bin/env python3
"""Write rust/crates/core/tests/python_dspchain.json: the Python answers of
realhires/dspchain.py (2.5: DSP components and the DSP chain) for the Rust port to
match (dspchain_vectors.rs), and `eq.ffmpeg_filter()`, which the Rust engine uses while
the chain is on.

Run it after changing realhires/dspchain.py or the examples in docs/components/
(tests/test_dsp_25.py checks that the file is current; it passes another output path).
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)

from realhires import bitperfect, eq  # noqa: E402
from realhires import dspchain as d  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "rust", "crates", "core", "tests",
                                                         "python_dspchain.json")


def N(key, lo=0.0, hi=1.0, step=0.1, default=0.5, label="", unit=""):
    return {"key": key, "label": label or key.title(), "kind": "number", "min": lo, "max": hi, "step": step,
            "default": default, "unit": unit}


def C(key, values, default=None):
    return {"key": key, "label": key.title(), "kind": "choice",
            "choices": [{"value": v, "label": str(v).title()} for v in values],
            "default": values[0] if default is None else default}


def comp(filter_text="volume=volume=1", params=(), cid="ann.test", name="Test", **more):
    data = {"format": d.COMPONENT_FORMAT, "version": 1, "type": "dsp", "id": cid, "name": name,
            "author": "Ann", "description": "A test.", "params": list(params), "filter": filter_text}
    data.update(more)
    return data


def public(c):
    """A checked component as the vectors hold it."""
    return {k: c[k] for k in ("id", "name", "author", "description", "homepage", "params", "filter", "plan", "builtin")}


def checked(data, builtin=False):
    try:
        c = d.check_component(data, builtin=builtin)
    except d.ComponentError as exc:
        return {"data": data, "error": str(exc)}
    return {"data": data, "ok": public(c), "text": d.component_text(c), "filters": d.filters_of(c)}


# ---- the tables -------------------------------------------------------------
allowed = {name: {"options": {k: list(v) for k, v in options.items()}, "fixed": list(fixed),
                  "ensure": [[list(names), text] for names, text in ensure]}
           for name, (options, fixed, ensure) in d.ALLOWED_FILTERS.items()}
constants = {k: getattr(d, k) for k in (
    "COMPONENTS_ENV", "FOLDER_NAME", "COMPONENT_FORMAT", "COMPONENT_VERSION", "COMPONENT_TYPE", "CHAIN_FORMAT",
    "CHAIN_VERSION", "BUILTIN_PREFIX", "MAX_CHAIN", "MAX_PRESETS", "MAX_FILE_BYTES", "MAX_ID", "MAX_NAME",
    "MAX_PRESET_NAME", "MAX_AUTHOR", "MAX_DESCRIPTION", "MAX_HOMEPAGE", "MAX_LABEL", "MAX_UNIT", "MAX_PARAMS",
    "MAX_CHOICES", "MAX_FILTERS", "MAX_FILTER_CHARS", "MAX_WORD", "MAX_NUMBER", "NYQUIST_PART", "GAIN_MAX",
    "PAN_GAIN_MAX", "PREFIX", "TEMPLATE_CHARS")}
messages = {k: getattr(d, k) for k in (
    "NOT_A_COMPONENT", "UNKNOWN_VERSION", "NEWER_VERSION", "BAD_TYPE", "BAD_ID", "RESERVED_ID", "NO_NAME",
    "BAD_HOMEPAGE", "PARAMS_NOT_A_LIST", "TOO_MANY_PARAMS", "NO_FILTER", "FILTER_TOO_LONG", "TOO_MANY_FILTERS",
    "EMPTY_FILTER", "BAD_PLACEHOLDER", "BAD_PAN", "TOO_LARGE", "UNREADABLE", "IN_FOLDER", "NOT_A_CHAIN",
    "CHAIN_UNKNOWN_VERSION", "CHAIN_NEWER_VERSION", "CHAIN_NOT_A_LIST", "CHAIN_TOO_LONG", "NO_PRESET_NAME",
    "TOO_MANY_PRESETS", "CHAIN_TOO_LARGE", "DSP_ON", "DSP_NOTE", "REFUSED", "OFF")}
builtin = [{"component": public(c), "text": d.component_text(c),
            "render": {str(r): d.render(c, d.default_params(c), r) for r in (0, 8000, 44100, 192000)}}
           for c in d.BUILTIN]

# ---- check_component(): good and bad files ---------------------------------
good = comp("bass=g={gain}:f=100", [N("gain", 0, 12, 0.5, 3, unit="dB")], homepage="https://example.org/x")
P = [N("x", 0, 1, 0.1, 0.5)]
checks = [checked(x) for x in [
    good, dict(good, name="  A   name\n with  spaces "), dict(good, name="N" * 70, author="a" * 90,
                                                               description="word " * 100),
    {"format": "something-else"}, [1, 2], "text", None, dict(good, version=2), dict(good, version=0),
    dict(good, version="1"), dict(good, version=1.0), dict(good, version=True), dict(good, version=None),
    dict(good, type="visualisation"), {k: v for k, v in good.items() if k != "type"},
    dict(good, id=""), dict(good, id="Ann.Test"), dict(good, id="ann test"), dict(good, id="ann..test"),
    dict(good, id=".ann"), dict(good, id="ann."), dict(good, id="a" * 65), dict(good, id="a" * 64), dict(good, id=7),
    dict(good, id="ann/test"), dict(good, id="a-b_c.d9"), dict(good, id="builtin.bass"), dict(good, name="   "),
    dict(good, name=5), dict(good, author=5), dict(good, description=["x"]), dict(good, homepage=3),
    dict(good, homepage="example.org"), dict(good, homepage="ftp://example.org"), dict(good, homepage="https://"),
    dict(good, homepage="http://example.org/a b"), dict(good, homepage="  http://example.org/ok  "),
    dict(good, params={}), comp("volume=volume=1", [N(f"p{i}") for i in range(17)]),
    # parameters
    comp("bass=g={gain}", ["gain"]), comp("bass=g={gain}", [N("Gain")]), comp("bass=g={gain}", [N("g" * 25)]),
    comp("bass=g={gain}", [dict(N("gain"), kind="text")]), comp("bass=g={gain}", [dict(N("gain"), min="0")]),
    comp("bass=g={gain}", [N("gain", 5, 5, 0, 5)]), comp("bass=g={gain}", [N("gain", 0, 6, 1, 7)]),
    comp("bass=g={gain}", [dict(N("gain"), default=None)]), comp("bass=g={gain}", [N("gain", 0, 6, -1, 3)]),
    comp("bass=g={gain}", [N("gain", 0, 6, 7, 3)]), comp("bass=g={gain}", [dict(N("gain"), unit=3)]),
    comp("bass=g={gain}", [dict(N("gain"), label=3)]), comp("bass=g={gain}", [dict(N("gain"), label="  ")]),
    comp("bass=g={gain}", [dict(N("gain"), unit="decibels!")]),
    comp("bass=g={gain}", [{"key": "gain", "kind": "number", "min": 1, "max": 2, "default": 1}]),
    comp("bass=g={a}:f={a}", [N("a", 20, 30, 1, 25), N("a", 20, 30, 1, 25)]), comp("bass=g=3", [N("gain")]),
    comp("bass=g={gain}", [dict(C("gain", [1, 2]), choices=[])]), comp("bass=g={gain}", [C("gain", list(range(33)))]),
    comp("bass=g={gain}", [C("gain", [1, 1])]), comp("bass=g={gain}", [C("gain", [1, 2], default=3)]),
    comp("bass=g={gain}", [dict(C("gain", [1]), choices=[{"label": "x"}])]),
    comp("bass=g={gain}", [dict(C("gain", [1]), choices=[{"value": 1, "label": 5}])]),
    comp("bass=g={gain}", [C("gain", ["Loud!"])]),
    comp("bass=g={gain}", [{"key": "gain", "kind": "choice", "choices": [{"value": 3}, {"value": 6}]}]),
    comp("bass=g={gain}", [dict(N("gain"), max=float("nan"))]), comp("bass=g={gain}", [dict(N("gain"), max=1e10)]),
    comp("bass=g={gain}", [dict(N("gain"), default=float("inf"))]), comp("bass=g={gain}", [dict(N("gain"), min=True)]),
    # filters a component may not use
    *[comp(f"{name}=x=1") for name in ("amovie", "ladspa", "lv2", "afir", "asendcmd", "azmq", "arnndn", "aselect",
                                        "aecho", "atempo", "aresample", "biquad", "nosuchfilter")],
    comp("x" * 70 + "=a=1"),
    *[comp(f) for f in ("bass=file=1", "volume=volume=1:filename=x", "acompressor=model=1", "alimiter=plugin=x",
                        "volume=volume=1:eval=frame", "bass=g=3:t=h", "alimiter=latency=0", "alimiter=level=1",
                        "aemphasis=mode=production", "acompressor=mode=upward", "bass=" + "o" * 70 + "=1")],
    *[comp(f"volume=volume=1{ch}amovie=x") for ch in ";[]'\"\\% \n\t$Vé\u0007"],
    comp("bass=g={gain}"),
    *[comp(f, P) for f in ("{x}=g=3", "bass={x}=3", "bass=g=1{x}", "bass=g={x}{x}", "bass=g={x", "bass=g=x}",
                           "bass={x}", "bass=g={x}:{x}", "{x}", "bass=g={{x}}", "bass=g={x}.5", "bass=g=-{x}",
                           "pan=stereo|c0={x}|c1=c1", "pan=stereo|c0=c0*{x}|c1=c1", "pan={x}|c0=c0|c1=c1",
                           "bass=g={x}dB", "volume=volume={x}dB", "volume=volume={x}", "bass=g={x}", "tremolo=d={x}",
                           "highpass=f={x}", "highpass=f=20:p={x}")],
    *[comp("asoftclip=type={curve}", [dict(C("curve", ["tanh"]), choices=[{"value": v}])])
      for v in ("tanh,amovie=x", "tanh:file=x", "a b", "", "x" * 25, "x" * 24, "TANH", ["tanh"], None, True,
                float("nan"), float("inf"), 1e10)],
    comp("asoftclip=type={curve}", [C("curve", ["tanh", "amovie"])]), comp("asoftclip=type=loud"),
    comp("asoftclip=type={x}", P), comp("asoftclip=type=3"), comp("bass=g=tanh"), comp("bass=g={c}", [C("c", ["tanh"])]),
    comp("asoftclip=type={c}", [C("c", ["tanh", 3])]), comp("asoftclip=type={c}", [C("c", ["tanh", "erf"], "erf")]),
    comp("bass=g=13"), comp("bass=g=12"), comp("bass=g=-30"), comp("bass=g={x}", [N("x", 0, 40, 1, 3)]),
    comp("bass=g={x}", [N("x", -99, 6, 1, 3)]), comp("bass=g={c}", [C("c", [3, 99])]), comp("volume=volume=13dB"),
    comp("volume=volume=12dB"), comp("volume=volume=4.1"), comp("volume=volume=4"), comp("volume=volume=0"),
    comp("volume=volume={x}dB", [N("x", -20, 20, 1, 0)]), comp("volume=volume={x}dB", [N("x", -60, 12, 1, 0)]),
    comp("volume=volume={c}dB", [C("c", [-6, 0, 6])]), comp("volume=volume={c}dB", [C("c", [-6, 0, 20])]),
    comp("bass=g=3dB"), comp("acompressor=threshold=-18dB:makeup=6dB:knee=2"), comp("acompressor=makeup=-1dB"),
    *[comp(f"bass=g={n}") for n in ("1e9", "0x10", "1e-3", "nan", "inf", "+3", "3.", ".5", "1.0000001",
                                    "12345678901", "--3", "3-", "1_0", "-0", "007", "3.500000")],
    comp("highpass=f=20:p=1.5"), comp("highpass=f=20:p={x}", [N("x", 1, 2, 0.5, 1)]),
    comp("highpass=f=20:p={x}", [N("x", 1, 2, 1, 2)]), comp("highpass=f=20:p={x}", [N("x", 1, 2, 0, 2)]),
    comp("highpass=f=20:p={c}", [C("c", [1, 2])]), comp("highpass=f=20:p={c}", [C("c", [1, 1.5])]),
    comp("highpass=f=30000"), comp("highpass=f=9.99"),
    comp(""), comp("   "), comp(None), comp(7), comp("volume=volume=1," * 8 + "volume=volume=1"),
    comp("volume=volume=1," * 7 + "volume=volume=1"), comp("bass=g=3," + ",".join(["volume=volume=1"] * 200)),
    comp("bass=g=3,,treble=g=3"), comp("bass=g=3,"), comp(",bass=g=3"), comp("bass="), comp("bass=3"),
    comp("bass=g=3:"), comp("bass=:g=3"), comp("bass=g="), comp("bass==3"), comp("bass=g=3:g=4"),
    comp("bass=g=3:gain=4"), comp("9bass=g=3"), comp("bass"), comp("dynaudnorm"), comp("alimiter"),
    comp("dynaudnorm=m=2"), comp("dynaudnorm=maxgain=3dB:f=100:g=7"),
    # pan
    *[comp(f) for f in ("pan=mono|c0=c0", "pan=5.1|c0=c0|c1=c1", "pan=stereo|c0=c0", "pan=stereo|c1=c1|c0=c0",
                        "pan=stereo|c0=c2|c1=c1", "pan=stereo|c0=c0+c0|c1=c1", "pan=stereo|c0=-c0|c1=c1",
                        "pan=stereo|c0=9*c0|c1=c1", "pan=stereo|c0=c0|c1=c1|c2=c0", "pan=stereo|c0=fl|c1=fr", "pan",
                        "pan=", "pan=stereo|c0=0.5dB*c0|c1=c1", "pan=stereo|c0=tanh*c0|c1=c1",
                        "pan=stereo|c0=*c0|c1=c1", "pan=stereo|c0=c0+|c1=c1", "pan=stereo|c0|c1",
                        "pan=stereo|c0=c0|c1=c1", "pan=stereo|c0<0.5*c0+0.5*c1|c1=c1-c0", "pan=stereo|c0=4*c0|c1=0*c1",
                        "pan=stereo|c0=1*c0|c1=1.0*c1", "pan=stereo|c0=0.5*c0*c1|c1=c1")],
    comp("pan=stereo|c0={x}*c0|c1=c1", [N("x", 0, 9, 1, 1)]), comp("pan=stereo|c0={x}*c0|c1=c1", [N("x", -1, 1, 1, 0)]),
    comp("pan=stereo|c0<c0+{x}*c1|c1=0.25*c1-c0", [N("x", 0, 2, 0.1, 1)]),
    comp("pan=stereo|c0={c}*c0|c1=c1", [C("c", [0.5, 1])]), comp("pan=stereo|c0={c}*c0|c1=c1", [C("c", ["half"])]),
    comp("bass=g={gain}:f={freq}:p={poles},asoftclip=type={curve}",
         [N("gain", -6, 12, 0.5, 3), N("freq", 20, 20000, 0, 100, unit="Hz"), N("poles", 1, 2, 1, 2),
          C("curve", ["tanh", "atan"])]),
]]
# every option of every filter at both ends of what it takes, and just outside
for name, (options, fixed, ensure) in d.ALLOWED_FILTERS.items():
    for key, spec in options.items():
        if spec[0] == "word":
            checks += [checked(comp(f"{name}={key}={w}")) for w in spec[1:]] + [checked(comp(f"{name}={key}=zzz"))]
        else:
            checks += [checked(comp(f"{name}={key}={d.fmt(v)}")) for v in (spec[1], spec[2], spec[2] + 1)]
examples = []
for file in sorted(os.listdir(os.path.join(ROOT, "docs", "components"))):
    if file.endswith(".json"):
        with open(os.path.join(ROOT, "docs", "components", file), encoding="utf-8") as fh:
            text = fh.read()
        c = d.parse_component(text)
        examples.append({"file": file, "text": text, "component": public(c),
                         "render": {str(r): d.render(c, d.default_params(c), r) for r in (0, 8000, 44100)}})

# ---- values -----------------------------------------------------------------
vc = d.check_component(checks[-1 - sum(1 for _ in ())]["data"]) if False else d.check_component(
    comp("bass=g={gain}:f={freq}:p={poles},asoftclip=type={curve},dynaudnorm=g={speed}:m={boost}dB,"
         "highpass=f={cut},pan=stereo|c0={mix}*c0+c1|c1=c1",
         [N("gain", -6, 12, 0.5, 3), N("freq", 20, 20000, 0, 100, unit="Hz"), N("poles", 1, 2, 1, 2),
          C("curve", ["tanh", "atan"]), C("speed", [11, 31]), C("boost", [0, 6, 12], 6), N("cut", 10, 15000, 5, 20),
          N("mix", 0, 2, 0.25, 1)]))
value_cases = []
for params in ({}, {"gain": 99, "freq": -5, "poles": 7, "curve": "atan"}, {"gain": 3.26}, {"gain": 3.24},
               {"gain": -5.9}, {"gain": 3.25}, {"gain": 3.75}, {"gain": -0.0001}, {"freq": 1234.56789012},
               {"freq": 12345.678}, {"freq": 20000, "cut": 15000}, {"gain": float("nan")}, {"gain": float("inf")},
               {"gain": 1e300}, {"gain": 1e8}, {"gain": "12"}, {"gain": "3,amovie=x"}, {"gain": None}, {"gain": True},
               {"gain": [3]}, {"curve": "amovie"}, {"curve": "tanh,amovie=x"}, {"curve": "TANH"}, {"curve": 1},
               {"curve": None}, {"speed": 31}, {"speed": 31.0, "boost": "6"}, {"speed": 12}, {"boost": 12, "mix": 0.3},
               {"mix": 0}, {"mix": 2}, {"mix": 0.125}, {"mix": 0.374999}, {"cut": 12.5}, {"cut": 17.5},
               {"poles": 1.4}, {"poles": 1.5}, {"poles": 1.6}, {"unknown": 3, "gain": 6}):
    value_cases.append({"params": params, "clean": d.clean_params(vc, params),
                        "render": {str(r): d.render(vc, params, r) for r in (0, 8000, 22050, 44100, 192000)}})
values = {"component": {k: vc[k] for k in ("format", "version", "type", "id", "name", "author", "description",
                                           "params", "filter")},
          "defaults": d.default_params(vc), "cases": value_cases, "not_a_dict": d.clean_params(vc, "nope")}
numbers = [{"value": v, "fmt": d.fmt(v), "q6": d.q6(v)} for v in (
    3.0, -0.0, 0.0, 0.1 + 0.2, -1.5, 1e-9, -1e-9, 123456789.123456, 0.7071, 0.0000005, 0.0000015, 2.5e-7, 19845.0,
    9922.5, 1e9, -1e9, 0.999999949, 0.9999995, 100.0, 1234.5678915, 0.045, 3600.0, 86400.000001)]

# ---- chains and states --------------------------------------------------------
comps = [dict(c) for c in d.BUILTIN] + [d.check_component(comp("tiltshelf=g={g}", [N("g", -6, 6, 1, 2)],
                                                               cid="ann.tilt", name="Tilt"))]
chain = [{"id": "builtin.bass", "on": True, "params": {"gain": 6}},
         {"id": "builtin.width", "on": False, "params": {"width": 2}},
         {"id": "nobody.gone", "on": True, "params": {}},
         {"id": "builtin.gain", "params": {"gain": -3, "extra": 1}}, "junk", {"id": 5},
         {"id": "ann.tilt", "on": 0, "params": {"g": 9}}, {"id": "builtin.leveller", "on": None,
                                                           "params": {"speed": 101, "boost": 3.3}}]
chain_cases = []
for ch in (chain, [], "junk", None, [{"id": "builtin.mono"}] * 40, chain[1:2], [{"id": "builtin.bass"}] * 2,
           [{"id": "builtin.crossfeed"}, {"id": "builtin.bass", "on": "yes"}], [{"id": "ann.tilt"}],
           [{"id": "builtin.treble", "params": {"freq": 10000}}, {"id": "builtin.subsonic", "params": {"freq": 80}}],
           [{"id": c["id"]} for c in comps]):
    for available in (None, ["bass", "volume", "dynaudnorm"], [], sorted(d.ALLOWED_FILTERS)):
        have = None if available is None else set(available)
        for on in (True, False):
            state = {"on": on, "chain": ch}
            act = d.active(state, comps, have)
            chain_cases.append({
                "chain": ch, "available": available, "on": on, "clean": d.clean_chain(ch, comps),
                "loose": d.clean_state(state)["chain"],
                "filter": {str(r): d.ffmpeg_filter(ch, comps, r, have) for r in (0, 8000, 44100)},
                "active": None if act is None else {str(r): act.filter(r) for r in (0, 8000, 44100)},
                "count": d.count_active(state, comps, have), "summary": d.summary(state, comps, have)})
unavailable = [{"id": c["id"], "available": av, "why": d.unavailable(c, None if av is None else set(av))}
               for c in comps for av in (None, [], ["bass", "volume"], sorted(d.ALLOWED_FILTERS))]
state_cases = []
for raw in (None, 5, {}, {"on": "yes", "chain": {}, "vst": {}}, {"on": True}, {"on": 1},
            {"on": True, "chain": chain, "vst": [{"path": "/p.so", "on": True, "params": [0.5, 1], "chunk": None}],
             "junk": 1, "presets": [{"name": "  Night  ", "chain": chain[:1]}, {"name": "night", "chain": []},
                                    {"name": ""}, 5, {"name": "Day", "chain": "x"}, {"name": "N" * 100},
                                    {"name": "Straße"}, {"name": "STRASSE"}]},
            {"chain": [{"id": "a.b", "params": {"Bad": 1, "ok": float("nan"), "w": "tanh", "x": "No!", "y": 1e12,
                                                "z": True, "n": -0.00000049, "m": 3}},
                       {"id": "A.B"}, {"id": "a" * 65}, {"id": "a.b", "on": False, "params": [1]},
                       {"id": "c.d", "params": {f"k{i:02d}": i for i in range(20)}}]},
            {"chain": [{"id": "a.b"}] * 20, "presets": [{"name": f"P{i}", "chain": []} for i in range(105)]}):
    state_cases.append({"raw": raw, "clean": d.clean_state(raw)})

st = d.default_state()
preset_log = []


def op(what, *args, **kw):
    try:
        out = getattr(d, what)(st, *args, **kw)
    except d.ComponentError as exc:
        out = {"error": str(exc)}
    preset_log.append({"op": what, "args": list(args), "kw": kw, "out": out, "names": [p["name"] for p in st["presets"]]})


pc = d.clean_chain(chain, comps)
op("save_preset", "  Evening   listening ", pc)
op("save_preset", "evening LISTENING", [])
op("save_preset", "   ", pc)
op("save_preset", "Evening listening", pc[:1], replace=True)
op("save_preset", "Other", [], replace=True)
op("check_preset_name", "evening listening", renaming="Evening listening")
op("check_preset_name", "other")
op("check_preset_name", "N" * 100)
op("delete_preset", "Evening listening")
op("delete_preset", "Nobody")
presets = {"chain": pc, "log": preset_log, "state": json.loads(json.dumps(st))}

chain_files = []
for name, ch in (("Für Elise ♪", pc), ("  Two  words ", []), ("", pc), ("N" * 100, chain)):
    try:
        chain_files.append({"name": name, "chain": ch, "text": d.chain_text(name, ch)})
    except d.ComponentError as exc:
        chain_files.append({"name": name, "chain": ch, "error": str(exc)})
chain_parses = []
for text in (d.chain_text("Mine", pc), "﻿" + d.chain_text("Mine", pc), "nope", "[1]", "",
             json.dumps({"format": d.COMPONENT_FORMAT}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": 2, "chain": []}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": 0, "chain": []}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": "1", "chain": []}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": 1, "chain": {}}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": 1}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": 1, "chain": [{"id": "a.b"}] * 17}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": 1, "chain": [{"id": "a.b"}] * 16}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": 1, "chain": chain}),
             json.dumps({"format": d.CHAIN_FORMAT, "version": 1, "name": 5, "chain": []})):
    for fallback in ("From a friend", ""):
        try:
            name, ch = d.parse_chain(text, fallback)
            missing = [e["id"] for e in ch if d.component(comps, e["id"]) is None]
            chain_parses.append({"text": text, "fallback": fallback, "name": name, "chain": ch,
                                 "installed": d.clean_chain(ch, comps), "missing": list(dict.fromkeys(missing))})
        except d.ComponentError as exc:
            chain_parses.append({"text": text, "fallback": fallback, "error": str(exc)})

# ---- the components folder ------------------------------------------------------
vocal = examples[[e["file"] for e in examples].index("vocal-presence.json")]["text"]
night = examples[[e["file"] for e in examples].index("night-mode.json")]["text"]
folder = {
    "examples.vocal-presence.json": vocal, "z-dup.json": vocal, "A-upper.JSON": night,
    "ann.bass.json": json.dumps(dict(json.loads(night), name="BASS BOOST", id="ann.bass")),
    "a-broken.json": "{nope", "b-not.json": json.dumps({"format": "universal-music-player-tab"}),
    "c-evil.json": json.dumps(comp("amovie=x=1")), "d-bom.json": "﻿" + json.dumps(comp("bass=g=3", cid="ann.bom",
                                                                                         name="Bom")),
    "e-array.json": "[1, 2]", ".hidden.json": vocal, "notes.txt": vocal,
    "f-long.json": json.dumps(comp("bass=g=3", cid="x" * 64, name="N" * 60)),
    "g-long.json": json.dumps(comp("bass=g=3", cid="x" * 64, name="n" * 60)),
}
import shutil  # noqa: E402
import tempfile  # noqa: E402

tmp = tempfile.mkdtemp(prefix="dspvec-")
try:
    comp_dir = os.path.join(tmp, "components")
    os.makedirs(comp_dir)
    for name, text in folder.items():
        with open(os.path.join(comp_dir, name), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(text)
    loaded, skipped = d.load_components(comp_dir)
    listing = {"files": folder,
               "loaded": [{"id": c["id"], "name": c["name"], "file": os.path.basename(c.get("file", "")),
                           "builtin": c["builtin"]} for c in loaded],
               "skipped": [[n, why] for n, why in skipped]}
    # importing: a new file, the same one again, a built-in's name, a file of the folder, something else
    src = os.path.join(tmp, "downloads")
    os.makedirs(src)
    sources = {"tube.json": examples[[e["file"] for e in examples].index("tube-warmth.json")]["text"],
               "vocal.json": vocal, "treble.json": json.dumps(comp("treble=g=2", cid="ann.treble", name="treble")),
               "con.json": json.dumps(comp("treble=g=2", cid="con.fig", name="Device")),
               "evil.json": json.dumps(dict(json.loads(vocal), evil="rm -rf", id="ann.evil")),
               "bad.json": json.dumps(comp("amovie=x=1")), "text.json": "hello"}
    imports = []
    for name, text in sources.items():
        with open(os.path.join(src, name), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(text)
    for name in ("tube.json", "vocal.json", "vocal.json", "treble.json", "con.json", "evil.json", "bad.json",
                 "text.json", "missing.json"):
        try:
            c = d.import_component(os.path.join(src, name), comp_dir)
            with open(c["file"], encoding="utf-8") as fh:
                written = fh.read()
            imports.append({"source": name, "id": c["id"], "name": c["name"], "file": os.path.basename(c["file"]),
                            "written": written})
        except d.ComponentError as exc:
            imports.append({"source": name, "error": str(exc)})
    try:
        d.import_component(os.path.join(comp_dir, "z-dup.json"), comp_dir)
        in_folder = ""
    except d.ComponentError as exc:
        in_folder = str(exc)
    after = [os.path.basename(c.get("file", "")) for c in d.load_components(comp_dir)[0] if not c["builtin"]]
finally:
    shutil.rmtree(tmp, ignore_errors=True)
files = {"listing": listing, "sources": sources, "imports": imports, "in_folder": in_folder, "after": after,
         "file_names": [[cid, d.component_file_name(cid)] for cid in ("ann.eq", "con.x", "con", "nul.a.b", "lpt1",
                                                                      "console", "com0.x", "a-b_c")],
         "unique_ids": [[cid, taken, d.unique_id(cid, taken)] for cid, taken in (
             ("a.b", []), ("a.b", ["a.b"]), ("a.b", ["a.b", "a.b-2"]), ("x" * 64, ["x" * 64]),
             ("x" * 62 + ".y", ["x" * 62 + ".y"]), ("a.b", ["A.B"]))],
         "unique_names": [[name, taken, d.unique_name(name, taken)] for name, taken in (
             ("Bass", []), ("Bass", ["bass"]), ("Bass", ["BASS", "bass 2"]), ("N" * 60, ["n" * 60]),
             ("Straße", ["STRASSE"]), ("A" * 59 + " b", ["a" * 59 + " B"]))]}

# ---- FFmpeg's filters, the Bit-perfect line, the equalizer's filter --------------
FILTERS_TEXT = """Filters:
  T.. = Timeline support
  .S. = Slice threading
  ..C = Command support
  A = Audio input/output
  V = Video input/output
  N = Dynamic number and/or type of input/output
  | = Source or sink filter
 ... abench            A->A       Benchmark part of a filtergraph.
 ..C acompressor       A->A       Audio compressor.
 T.C bass              A->A       Boost or cut lower frequencies.
 TSC extrastereo       A->A       Increase difference between stereo audio channels.
 ... amovie            |->N       Read audio from a movie source.
 ... anullsink         A->|       Do absolutely nothing with the input audio.
 .. volume A->A Change input volume.
 T. 2pass V->V  A made-up two-flag line of an old FFmpeg.
not a filter line
"""
line = "No: The equalizer is on, so the samples are changed. The device still runs at 96 kHz."
status = [{"status": s, "eq_on": e, "dsp_on": x, "out": d.bit_perfect_status(s, e, x, bitperfect.EQ_ON)}
          for s in (line, "Yes: 24-bit, 96 kHz, Test output", "No: " + bitperfect.EQ_ON, "Off")
          for e in (True, False) for x in (True, False)]

rock = eq.apply_preset(eq.default_state(), "Rock")
rock["enabled"] = True
mixed = eq.apply_preset(eq.default_state(), "Vocal")
mixed["enabled"] = True
mixed["prevent_clipping"] = False
mixed["parametric"] = {"enabled": True, "preamp": -1.5, "bands": [
    {"type": "low_shelf", "freq": 80.0, "gain": 3.0, "q": 0.707, "on": True},
    {"type": "notch", "freq": 60.0, "gain": 0.0, "q": 8.0, "on": True},
    {"type": "high_pass", "freq": 30.0, "gain": 0.0, "q": 0.5, "on": True},
    {"type": "peak", "freq": 2500.0, "gain": -2.0, "q": 2.0, "on": False}]}
pre = eq.default_state()
pre["enabled"] = True
pre["prevent_clipping"] = False
pre["graphic"]["preamp"] = -4.5
off = dict(rock, enabled=False)
eq_filters = [{"state": s, "rate": r, "filter": eq.ffmpeg_filter(s, r)}
              for s in (eq.default_state(), rock, mixed, pre, off) for r in (44100.0, 48000.0, 96000.0, 22050.0)]

with open(OUT, "w", encoding="utf-8", newline="\n") as fh:
    json.dump({"allowed": allowed, "constants": constants, "messages": messages, "builtin": builtin,
               "examples": examples, "checks": checks, "values": values, "numbers": numbers, "components": [
                   {k: c[k] for k in ("format", "version", "type", "id", "name", "author", "description", "params",
                                      "filter")} for c in comps[len(d.BUILTIN):]],
               "chains": chain_cases, "unavailable": unavailable, "states": state_cases, "presets": presets,
               "chain_files": chain_files, "chain_parses": chain_parses, "files": files,
               "filters_text": FILTERS_TEXT, "filters": sorted(d.parse_filters(FILTERS_TEXT)), "status": status,
               "eq_filters": eq_filters, "probe_args": d.probe_args("bass=g=3", 48000)},
              fh, indent=0, ensure_ascii=False)
    fh.write("\n")
print(f"{OUT}: {len(checks)} checks, {len(chain_cases)} chains")
