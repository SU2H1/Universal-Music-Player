"""2.5 (docs/player-spec.md, item 11c): the VST adapter.

The host (realhires/vsthost.py) against small VST 2.4 plugins built from tests/vst/gain.c
with the C compiler on the PATH (skipped without one): the check in a process of its own
(a good plugin, an instrument, a mono plugin, one without processReplacing, one that is not
a plugin, one that crashes and one that hangs, missing files and wrong files), the host's
answers, processing sample for sample, rate changes, the state in player.json, a plugin
checked again when its file changed, the load guard; the engine (realhires/player.py): the
plugins after FFmpeg's chain, kept across seeks and gapless songs, with bit-perfect
playback; the DSP Manager in the Tk player (in a subprocess, as the other GUI tests); and
that the Rust vectors (rust/crates/core/tests/python_vsthost.json) still hold Python's
answers."""

import json
import os
import shutil
import struct
import subprocess
import sys
from pathlib import Path

import numpy as np
import pytest

import vst_plugins
from realhires import dspchain as d
from realhires import player, playerstate, vsthost as v
from realhires.player import ManualOutput, Player
from test_playback import decoded, int_song, ints, pull_all, song, wait_for
from test_player_gui import _gui_available, _has_miniaudio, run_script

ROOT = Path(__file__).resolve().parents[1]
VECTORS = ROOT / "rust" / "crates" / "core" / "tests" / "python_vsthost.json"
needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
needs_cc = pytest.mark.skipif(vst_plugins.compiler() is None, reason=vst_plugins.NO_COMPILER)
needs_gui = pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
needs_miniaudio = pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
RATE = 44100


@pytest.fixture(scope="module")
def plugins(tmp_path_factory):
    if vst_plugins.compiler() is None:
        pytest.skip(vst_plugins.NO_COMPILER)
    return vst_plugins.build_all(tmp_path_factory.mktemp("vst"))


def gain_of(value: float) -> np.float32:
    """The factor the test plugin multiplies by for a Gain value (−24..+12 dB)."""
    return np.float32(10.0 ** ((-24.0 + 36.0 * float(np.float32(value))) / 20.0))


def host_info(plugin: v.Plugin) -> dict:
    """What the test plugin was told by the host (it writes it as its program name)."""
    import ctypes

    buf = ctypes.create_string_buffer(512)
    plugin.dispatch(5, 0, 0, buf)
    out = {}
    for part in buf.value.decode().split(" "):
        if "=" in part:
            k, _, val = part.partition("=")
            out[k] = val
        else:
            out[list(out)[-1]] += " " + part
    return out


# ------------------------------------------------------------------ the check ---
# NO_CRASH_ON_MACOS: on the macOS runner image of 2026-11-30, once the crashing plugin's
# check process had crashed (on purpose), every later tkinter.Tk() of the test run hung
# (this file's GUI tests and test_web_search timed out; turning off the crash dialog with
# `defaults write com.apple.CrashReporter DialogType none` did not help). The image of
# 2026-11-23 had no such trouble. So macOS skips the crashing plugin; Linux and Windows
# still check that a crash is refused with CRASHED.
@needs_cc
def test_the_check_runs_in_a_process_of_its_own_and_refuses_with_a_reason(plugins, tmp_path):
    info = v.probe(plugins["gain"])
    assert info["ok"] and info["name"] == "Test Gain" and info["vendor"] == "Universal Music Player tests"
    assert (info["inputs"], info["outputs"], info["chunk"], info["editor"]) == (2, 2, True, False)
    assert info["params"] == [
        {"name": "Gain", "label": "dB", "display": "0.0", "value": float(np.float32(2 / 3))},
        {"name": "Polarity", "label": "", "display": "Normal", "value": 0.0}]
    refused = {
        "synth": v.INSTRUMENT,
        "mono": v.CHANNELS.format(inputs=1, outputs=1),
        "noreplacing": v.NO_REPLACING,
        "noentry": v.NO_ENTRY,
        "badmagic": v.BAD_MAGIC,
        "nan": v.BAD_SAMPLES,
    }
    if sys.platform != "darwin":   # see NO_CRASH_ON_MACOS
        refused["crash"] = v.CRASHED
    for kind, why in refused.items():
        with pytest.raises(v.VstError) as exc:
            v.probe(plugins[kind])
        assert str(exc.value) == why, kind
    with pytest.raises(v.VstError) as exc:
        v.probe(plugins["hang"], timeout=2)
    assert str(exc.value) == v.HUNG.format(seconds=2)
    # files that are not plugins never reach the check's process
    with pytest.raises(v.VstError, match="could not be found"):
        v.probe(str(tmp_path / ("gone" + vst_plugins.suffix())))
    text = tmp_path / ("notes" + vst_plugins.suffix())
    text.write_text("not a library", encoding="utf-8")
    with pytest.raises(v.VstError) as exc:
        v.probe(str(text))
    assert str(exc.value) == v.NOT_A_LIBRARY.format(system=v.SYSTEM_NAMES[v.app_system()])
    wrong = tmp_path / "plugin.txt"
    wrong.write_text("x", encoding="utf-8")
    with pytest.raises(v.VstError) as exc:
        v.probe(str(wrong))
    assert str(exc.value) == v.WRONG_FILE[v.app_system()]
    vst3 = tmp_path / "Reverb.vst3"
    vst3.mkdir()
    with pytest.raises(v.VstError) as exc:
        v.probe(str(vst3))
    assert str(exc.value) == v.VST3
    # the check's process is this module (the frozen app: the app with --vst-probe)
    cmd = v.probe_command("/p" + vst_plugins.suffix(), "/a.json")
    assert cmd[1:] == ["-m", "realhires.vsthost", "/p" + vst_plugins.suffix(), "/a.json"]


def test_the_file_kind_and_processor_are_read_from_its_first_bytes():
    def pe(machine):
        head = bytearray(512)
        head[:2] = b"MZ"
        struct.pack_into("<I", head, 0x3C, 0x80)
        head[0x80:0x84] = b"PE\0\0"
        struct.pack_into("<H", head, 0x84, machine)
        return bytes(head)

    def elf(machine, cls=2):
        return b"\x7fELF" + bytes([cls, 1, 1]) + bytes(11) + struct.pack("<H", machine) + bytes(40)

    def macho(cpu):
        return struct.pack("<II", 0xFEEDFACF, cpu) + bytes(40)

    def fat(*cpus):
        return b"\xca\xfe\xba\xbe" + struct.pack(">I", len(cpus)) + b"".join(
            struct.pack(">iiIII", c, 0, 0, 0, 0) for c in cpus)

    assert v.binary_kind(pe(0x8664)) == ("windows", ["x86_64"])
    assert v.binary_kind(elf(183)) == ("linux", ["arm64"])
    assert v.binary_kind(fat(0x01000007, 0x0100000C)) == ("macos", ["x86_64", "arm64"])
    assert v.binary_kind(b"hello") == (None, [])
    assert v.check_binary(pe(0x8664), "windows", "x86_64") == ""
    assert v.check_binary(pe(0x14C), "windows", "x86_64") == \
        "This plugin is made for 32-bit x86, but the player runs on 64-bit x86 (x64): it needs a plugin made for " \
        "64-bit x86 (x64)."
    assert v.check_binary(elf(62), "windows", "x86_64") == \
        "This file is not a program library for Windows, so it cannot be a VST plugin."
    assert v.check_binary(macho(0x0100000C), "macos", "x86_64").startswith("This plugin is made for 64-bit ARM")
    assert v.check_binary(fat(0x01000007, 0x0100000C), "macos", "arm64") == ""
    assert v.check_name("C:/VST/Reverb.dll", "windows") == "" and v.check_name("/x/Reverb.vst/", "macos") == ""
    assert v.check_name("/x/Reverb.so", "macos") == v.WRONG_FILE["macos"]
    assert v.check_name("/x/Reverb.vst3", "linux") == v.VST3


@needs_cc
def test_a_vst_bundle_names_its_program(plugins, tmp_path):
    bundle = vst_plugins.build_bundle("gain", tmp_path)
    assert v.bundle_binary(bundle) == os.path.join(bundle, "Contents", "MacOS", "Gain")
    os.remove(os.path.join(bundle, "Contents", "Info.plist"))  # without Info.plist: the program there
    assert v.bundle_binary(bundle) == os.path.join(bundle, "Contents", "MacOS", "Gain")
    os.remove(os.path.join(bundle, "Contents", "MacOS", "Gain"))
    with pytest.raises(v.VstError, match="holds no plugin program"):
        v.bundle_binary(bundle)
    if sys.platform == "darwin":  # (only macOS loads a .vst bundle)
        assert v.probe(vst_plugins.build_bundle("gain", tmp_path / "again"))["name"] == "Test Gain"


# ----------------------------------------------------------- the host and processing ---
@needs_cc
def test_the_host_answers_and_processes_sample_for_sample(plugins):
    p = v.Plugin(plugins["gain"], 48000)
    try:
        told = host_info(p)
        assert told["version"] == "2400" and told["rate"] == "48000" and told["block"] == str(v.BLOCK_FRAMES)
        assert told["level"] == "1" and told["vendor"] == "SU2H1" and told["product"] == "Universal Music Player"
        assert told["vendor_version"] == str(v.vendor_version()) and told["language"] == "1"
        assert (told["set_rate"], told["set_block"], told["mains"]) == ("48000", "512", "0")
        rng = np.random.default_rng(3)
        x = rng.uniform(-0.5, 0.5, (1300, 2)).astype(np.float32)   # (more than two of its blocks)
        for value, polarity in ((0.5, 0.0), (0.9, 1.0)):
            p.set_param(0, value)
            p.set_param(1, polarity)
            y = p.process(x)
            want = x * (gain_of(value) * np.float32(-1.0 if polarity >= 0.5 else 1.0))
            assert np.array_equal(y, want), value
        assert p.param(0) == {"name": "Gain", "label": "dB", "display": "8.4", "value": float(np.float32(0.9))}
        told = host_info(p)
        assert told["process_level"] == "2" and told["mains"] == "1"   # resumed, and asked while processing
        # a new rate: suspended, told the rate and the block size, resumed
        p.set_rate(96000)
        told = host_info(p)
        assert (told["set_rate"], told["rate"], told["mains"]) == ("96000", "96000", "1")
        assert p.get_chunk() == b"GNC1" + struct.pack("<ff", 0.9, 1.0)
    finally:
        p.close()


def _set_aside(path: str) -> None:
    """Move a plugin file out of the way: a library that is loaded cannot be deleted on Windows
    (WinError 5), but it can be renamed, and the code that runs stays as it was."""
    n = 1
    while os.path.exists(f"{path}.old{n}"):
        n += 1
    os.replace(path, f"{path}.old{n}")


@needs_cc
def test_the_rack_keeps_params_and_chunks_and_checks_changed_files_again(plugins, tmp_path):
    path = str(shutil.copy(plugins["gain"], tmp_path / ("gain" + vst_plugins.suffix())))
    asked = []

    def probe(p):
        asked.append(p)
        return v.probe(p)

    rack = v.Rack(probe)
    slot = rack.add(path, v.probe(path))
    assert slot.plugin is not None and slot.on and asked == []   # (checked before it was added)
    assert rack.set_param(0, 0, 0.25)["display"] == "-15.0"
    rack.set_param(0, 1, 1.0)
    entries = rack.entries()
    assert entries == d.clean_vst(entries) and entries[0]["params"] == [0.25, 1.0]
    assert entries[0]["stamp"] == v.stamp(path) and entries[0]["name"] == "Test Gain"
    assert v.decode_chunk(entries[0]["chunk"]) == b"GNC1" + struct.pack("<ff", 0.25, 1.0)
    rack.close()
    # a restart: the same values (the chunk alone restores them too)
    again = v.Rack(probe)
    again.load(json.loads(json.dumps(entries)))
    assert again.slots[0].plugin.params() == [0.25, 1.0] and asked == []
    only_chunk = [dict(entries[0], params=[])]
    again.load(only_chunk)
    assert again.slots[0].plugin.params() == [0.25, 1.0]
    assert again.slots[0].defaults == [float(np.float32(2 / 3)), 0.0]
    again.reset(0)
    assert again.slots[0].plugin.params() == again.slots[0].defaults
    # the file changed since it was checked: checked again first; a file that fails stays out
    again.load([dict(entries[0], stamp=[1, 2])])
    assert asked == [path] and again.slots[0].plugin is not None and again.slots[0].entry["stamp"] == v.stamp(path)
    _set_aside(path)   # (a new file: writing over a library that is loaded changes the code that runs)
    shutil.copy(plugins["synth"], path)
    again.load(entries)
    assert again.slots[0].plugin is None and again.slots[0].error == v.INSTRUMENT
    _set_aside(path)
    again.load(entries)
    assert again.slots[0].plugin is None and again.slots[0].missing and "could not be found" in again.slots[0].error
    # after a start that crashed loading them, none is loaded until it is switched on
    shutil.copy(plugins["gain"], path)
    again.load(entries, load=False)
    assert again.slots[0].waiting and again.slots[0].plugin is None and not again.active()
    again.set_on(0, True)
    assert again.slots[0].plugin is not None and again.active()
    guard = v.LoadGuard(str(tmp_path))
    with guard:
        assert guard.crashed_before()
    assert not guard.crashed_before()
    again.close()


def test_the_state_in_player_json_is_cleaned():
    raw = [{"path": "/a.so", "on": False, "params": [0.5, 2, -1, "x", True, float("nan"), 1e99], "chunk": "R05DMQ==",
            "name": "  Gain  Plus ", "vendor": 5, "stamp": [10, 20], "junk": 1},
           {"path": ""}, {"on": True}, "nope", {"path": "/b.so", "chunk": "not base64!", "stamp": [1, -2]}]
    assert d.clean_vst(raw) == [
        {"path": "/a.so", "on": False, "params": [0.5, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0], "chunk": "R05DMQ==",
         "name": "Gain Plus", "vendor": "", "stamp": [10, 20]},
        {"path": "/b.so", "on": True, "params": [], "chunk": None, "name": "", "vendor": "", "stamp": []}]
    assert len(d.clean_vst([{"path": f"/{i}.so"} for i in range(40)])) == d.MAX_VST == 16
    assert d.clean_state({"on": True, "vst": raw})["vst"] == d.clean_vst(raw)
    assert d.clean_vst({"path": "/a.so"}) == [] and d.clean_vst(None) == []


# ----------------------------------------------------------------- the engine ---
def _gain_rack(path, value=0.5):
    rack = v.Rack()
    rack.add(path, v.probe(path))
    rack.set_param(0, 0, value)
    return rack


@needs_ffmpeg
@needs_cc
def test_the_engine_runs_the_plugins_after_ffmpegs_chain(plugins, tmp_path):
    a = song(tmp_path / "a.flac", 1.0, seed=4)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    rack = _gain_rack(plugins["gain"], 0.9)          # +8.4 dB: after the limiter, so its peaks pass it
    chain = d.active({"on": True, "chain": [{"id": "builtin.limiter", "on": True, "params": {"limit": -12.0}}]},
                     d.BUILTIN)
    p.set_dsp(chain)
    p.set_vst(rack)
    p.play(a)
    got, events = pull_all(p, out, block=777)
    want = decoded(a, extra=("-af", chain.filter(RATE))) * gain_of(0.9)
    assert events[-1] == ("finished", a) and got.shape == want.shape
    assert np.array_equal(got, want), np.max(np.abs(got - want))
    assert np.max(np.abs(got)) > 10 ** (-12 / 20) * 1.5, "the plugin ran before the limiter"
    # off (the rack no longer given): the chain's samples alone
    p.set_vst(None)
    p.play(a)
    got, _ = pull_all(p, out)
    assert np.array_equal(got, decoded(a, extra=("-af", chain.filter(RATE))))
    p.close()
    rack.close()


@needs_ffmpeg
@needs_cc
def test_plugins_stay_loaded_across_seeks_songs_and_rates(plugins, tmp_path):
    a = song(tmp_path / "a.flac", 1.5, seed=1)
    b = song(tmp_path / "b.flac", 0.7, seed=2)
    c = song(tmp_path / "c.flac", 0.6, rate=48000, seed=3)
    out = ManualOutput(rates=[44100, 48000])
    p = Player(out)
    p.set_volume(1.0)
    rack = _gain_rack(plugins["gain"], 0.5)
    plugin = rack.slots[0].plugin
    p.set_vst(rack)
    p.play(a)
    p.set_next(b)
    got, events = pull_all(p, out, block=999)
    assert events == [("advanced", b), ("finished", b)]
    assert np.array_equal(got, np.concatenate([decoded(a), decoded(b)]) * gain_of(0.5))
    # a change is heard at once: the song restarts at its position
    p.play(a)
    out.pull(4410)
    gen = p._gen
    rack.set_param(0, 0, 2 / 3)
    p.set_vst(rack)
    assert wait_for(lambda: p._eq_timer is None and p._gen > gen), "the decoder did not restart"
    pos = int(round(p.position() * RATE))
    assert np.allclose(out.pull(2000), decoded(a)[pos:pos + 2000], atol=1e-6)    # (0 dB now)
    # a song at another rate: the same plugin, told the new rate
    p.play(c)
    got, events = pull_all(p, out)
    assert events[-1] == ("finished", c) and np.allclose(got, decoded(c), atol=1e-6)
    assert rack.slots[0].plugin is plugin and plugin.rate == 48000.0 and host_info(plugin)["set_rate"] == "48000"
    p.close()
    rack.close()


@needs_ffmpeg
@needs_cc
@pytest.mark.parametrize("bits,rate,fmt", [(16, 44100, "i16"), (24, 96000, "i32")])
def test_bit_perfect_playback_applies_the_plugins_with_dither_and_names_them(plugins, tmp_path, bits, rate, fmt):
    path = int_song(tmp_path / f"d{bits}.flac", 1.0, rate, bits)
    out = ManualOutput()
    p = Player(out)
    p.set_bit_perfect(True)
    want = ints(path, bits).reshape(-1, 2)
    rack = _gain_rack(plugins["gain"], 2 / 3)        # 0 dB, but a plugin is on: the samples count as changed
    rack.set_on(0, False)
    p.set_vst(rack)
    p.play(path)
    got, events = pull_all(p, out, block=999)
    assert events[-1] == ("finished", path) and np.array_equal(got.astype(np.int64), want)
    rack.set_on(0, True)
    rack.set_param(0, 0, 0.5)
    p.set_vst(rack)
    p.play(path)
    got, events = pull_all(p, out, block=999)
    assert events[-1] == ("finished", path) and out.opened[-1] == rate and out.opened_formats[-1] == fmt
    top = float(1 << (15 if fmt == "i16" else 31))
    ref = (decoded(path) * gain_of(0.5)).astype(np.float64) * top     # (the plugin's float32 product)
    assert got.shape == ref.shape and np.max(np.abs(got.astype(np.float64) - ref)) < 1.5, "more than the dither"
    if fmt == "i16":
        assert 0.2 < np.mean(got != np.rint(ref)) < 0.7, "the changed samples were not dithered"
    p.play(path)
    out.pull(1000)
    khz = player.fmt_khz(rate)
    assert p.output_info()["bit_perfect"] == \
        f"No: VST plugins are on (Test Gain), so the samples are changed. The device still runs at {khz}."
    p.close()
    rack.close()


# ------------------------------------------------------------- the vectors ---
@needs_cc
def test_rust_vectors_hold_pythons_answers(tmp_path):
    out = tmp_path / "python_vsthost.json"
    subprocess.run([sys.executable, str(ROOT / "rust" / "tools" / "gen_vst_vectors.py"), str(out)], check=True)
    new, old = json.loads(out.read_text(encoding="utf-8")), json.loads(VECTORS.read_text(encoding="utf-8"))
    for key in ("check_binary", "check_name", "clean", "texts", "probes", "params"):
        assert new[key] == old[key], key
    for a, b in zip(new["process"], old["process"]):   # (another libm may differ in the last digits)
        assert a["value"] == b["value"] and np.allclose(a["output"], b["output"], rtol=1e-6, atol=1e-7)


# ------------------------------------------------------------ the DSP Manager ---
def _gui_env(tmp_path, plugins, language="English", theme="Light"):
    from test_audio_gui_25 import _env, make_library

    music, songs = make_library(tmp_path, seconds=4)
    env = _env(tmp_path, music, language=language, theme=theme)
    env["REALHIRES_COMPONENTS"] = str(tmp_path / "components")
    env["VST_PLUGINS"] = json.dumps(plugins)
    return env, songs


GUI_HELPERS = """
import tkinter as tk
from realhires import dspchain as d, player_gui, player_dsp, playerstate, vsthost
from realhires.i18n import tr, tr_text
PLUGINS = json.loads(os.environ["VST_PLUGINS"])
ASKED = []
player_dsp.messagebox.askokcancel = lambda *a, **k: ASKED.append(a) or True
player_dsp.messagebox.askyesno = lambda *a, **k: True
player_dsp.filedialog.askopenfilename = lambda **k: CHOSEN.pop(0)
CHOSEN = []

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

def saved():
    return playerstate.load().dsp

def press_button(parent, text):
    found = []
    def walk(w):
        for c in w.winfo_children():
            if isinstance(c, player_dsp.PillButton) and c.text == text:
                found.append(c)
            walk(c)
    walk(parent)
    assert found, text
    found[0].event_generate("<ButtonRelease-1>", x=5, y=5)

root = tk.Tk()
root.geometry(os.environ.get("DSP_GEOMETRY", "1024x740+0+0"))
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
"""


@needs_ffmpeg
@needs_miniaudio
@needs_gui
@needs_cc
def test_vst_plugins_in_the_dsp_manager(plugins, tmp_path):
    env, songs = _gui_env(tmp_path, plugins)
    body = f"""
S = {json.dumps(songs)}
""" + GUI_HELPERS + """
def loaded():
    assert app.vst_loaded and app.vst_rack.slots == []
    app.play_list([app.by_path[S["Loud"]]], 0)
    wait(lambda: app.engine.position() > 0.2, playing, what="playing")

def playing():
    w = app.open_dsp()
    root.update()
    # Available's VST group: the note, and Add opens the file dialog, asks, and checks in another process
    w.avail.selection_set("vst:add"); root.update()
    assert w.desc.cget("text") == vsthost.NOTE and "VST3" in w.desc.cget("text")
    CHOSEN.append(PLUGINS["synth"])
    w.add_selected()
    assert ASKED and ASKED[-1][1].startswith(vsthost.QUESTION)
    wait(lambda: not app.vst_checking, refused, what="the check of the instrument")

def refused():
    w = app.dsp_window
    assert w.note.cget("text") == vsthost.INSTRUMENT and app.vst_rack.slots == [] and saved()["vst"] == []
    import sys
    if sys.platform == "darwin":   # no deliberate crash on macOS (NO_CRASH_ON_MACOS in test_vst_25.py)
        w.add_vst_plugin(PLUGINS["gain"], confirm=False)
        wait(lambda: not app.vst_checking and app.vst_rack.slots, added, what="the check of the gain plugin")
        return
    CHOSEN.append(PLUGINS["crash"])
    press_button(w.win, "Add VST plugin…")
    assert "Checking" in w.status.cget("text")
    wait(lambda: not app.vst_checking, crashed, what="the check of the crashing plugin")

def crashed():
    w = app.dsp_window
    assert w.note.cget("text") == vsthost.CRASHED and app.vst_rack.slots == []
    assert not w.add_vst_plugin(PLUGINS["gain"], confirm=False) or True
    wait(lambda: not app.vst_checking and app.vst_rack.slots, added, what="the check of the gain plugin")

def added():
    w = app.dsp_window
    assert w.note.cget("text") == "Test Gain was added after the chain."
    assert app.state.dsp["on"] and app.engine._vst is app.vst_rack and w.vst_sel == 0
    assert w.active.set("v0", "name") == "Test Gain (VST)" and w.active.set("v0", "on") == "On"
    assert saved()["vst"][0]["path"] == PLUGINS["gain"] and saved()["vst"][0]["name"] == "Test Gain"
    assert w.status.cget("text") == "1 active"
    # its parameters: the plugin's own names and value texts
    assert set(w.p_rows) == {"vst:0", "vst:1"} and w.p_title.cget("text") == "Test Gain (VST)"
    slider, value = w.p_rows["vst:0"]
    assert value.cget("text") == "0.0 dB"
    slider.command(0.5, True)
    root.update()
    assert value.cget("text") == "-6.0 dB" and saved()["vst"][0]["params"][0] == 0.5
    assert vsthost.decode_chunk(saved()["vst"][0]["chunk"])[:4] == b"GNC1"
    # a chain entry and a second plugin; plugins move among themselves, after the chain
    w.avail.selection_set("c:builtin.bass"); root.update()
    w.add_selected(); root.update()
    assert w.active.get_children() == ("e0", "v0")
    w.add_vst_plugin(PLUGINS["gain"], confirm=False)
    wait(lambda: not app.vst_checking and len(app.vst_rack.slots) == 2, two, what="the second plugin")

def two():
    w = app.dsp_window
    assert w.active.get_children() == ("e0", "v0", "v1") and w.vst_sel == 1
    w.p_rows["vst:1"][0].command(1.0, True)     # the second one inverted
    w.move(-1); root.update()
    assert w.vst_sel == 0 and [s.plugin.params()[1] for s in app.vst_rack.slots] == [1.0, 0.0]
    assert saved()["vst"][0]["params"][1] == 1.0
    # the On column switches a plugin off; "DSP on" off: nothing runs
    x, y, _, h = w.active.bbox("v0")
    w.active.event_generate("<ButtonPress-1>", x=x + 10, y=y + h // 2)
    w.active.event_generate("<ButtonRelease-1>", x=x + 10, y=y + h // 2)
    root.update()
    assert w.active.set("v0", "on") == "Off" and saved()["vst"][0]["on"] is False
    assert app.vst_names() == ["Test Gain"] and w.status.cget("text") == "2 active"
    w.v_on.set(False); w._toggle_on(); root.update()
    assert app.engine._vst is None and w.status.cget("text") == "Off"
    w.v_on.set(True); w._toggle_on(); root.update()
    assert app.engine._vst is app.vst_rack
    # Playback info's DSP row counts the plugins; the Bit-perfect line is the engine's (tested there)
    app.open_info(); root.update()
    assert app.info_window.controls["dsp"].shown.cget("text") == "2 active"
    app.info_window.close()
    # a plugin whose file is gone is shown so, and can be removed
    gone = dict(saved()["vst"][1], path=os.path.join(os.path.dirname(PLUGINS["gain"]), "gone.so"), name="Old")
    app.vst_rack.load(saved()["vst"][:1] + [gone])
    w.refresh(); root.update()
    assert w.active.set("v1", "name") == "Old (not found)"
    w.active.selection_set("v1"); root.update()
    assert "could not be found" in " ".join(c.cget("text") for c in w.params.winfo_children() if hasattr(c, "cget"))
    w.remove_entry(); root.update()
    assert [e["name"] for e in saved()["vst"]] == ["Test Gain"] and w.note.cget("text") == "Old was removed."
    w.close()
    print("OK", flush=True)
    app.quit()

wait(lambda: len(app.tracks) == 3 and app.vst_loaded, loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)
    # a start with the plugin: loaded again with its values; a start after a crash while loading: off
    state = playerstate.load(str(tmp_path / "player.json"))
    assert state.dsp["vst"][0]["params"] == [float(np.float32(2 / 3)), 1.0]    # (the second one, moved up)
    (tmp_path / "vst-loading").write_text("x", encoding="utf-8")
    body = GUI_HELPERS + """
def loaded():
    assert not app.vst_rack.slots[0].on and app.vst_rack.slots[0].waiting
    assert app.vst_note == vsthost.GUARD_OFF and app.engine._vst is None
    w = app.open_dsp(); root.update()
    assert vsthost.GUARD_OFF in w.status.cget("text")
    w.set_vst_on(0, True); root.update()
    assert app.vst_rack.slots[0].plugin.params()[1] == 1.0 and app.engine._vst is app.vst_rack
    assert not os.path.exists(os.path.join(os.path.dirname(os.environ["REALHIRES_PLAYER"]), "vst-loading"))
    w.close()
    print("OK", flush=True)
    app.quit()

wait(lambda: app.vst_loaded, loaded, what="the plugins")
root.mainloop()
"""
    run_script(tmp_path, body, env)


@needs_ffmpeg
@needs_miniaudio
@needs_gui
@needs_cc
def test_vst_plugins_in_the_dsp_manager_in_japanese(plugins, tmp_path):
    env, songs = _gui_env(tmp_path, plugins, language="日本語", theme="Dark")
    body = GUI_HELPERS + """
def loaded():
    w = app.open_dsp()
    root.update()
    w.avail.selection_set("vst:add"); root.update()
    assert w.avail.item("g:vst", "text") == tr("VST plugins") and w.desc.cget("text") == tr_text(vsthost.NOTE)
    assert w.desc.cget("text") != vsthost.NOTE
    CHOSEN.append(PLUGINS["mono"])
    w.add_selected()
    assert ASKED[-1][1].startswith(tr_text(vsthost.QUESTION)) and tr_text(vsthost.QUESTION) != vsthost.QUESTION
    wait(lambda: not app.vst_checking, refused, what="the check")

def refused():
    w = app.dsp_window
    text = w.note.cget("text")
    assert text == tr_text(vsthost.CHANNELS.format(inputs=1, outputs=1)) and "1" in text and "stereo" not in text
    w.add_vst_plugin(PLUGINS["gain"], confirm=False)
    wait(lambda: not app.vst_checking and app.vst_rack.slots, added, what="the gain plugin")

def added():
    w = app.dsp_window
    assert w.active.set("v0", "name") == tr("{name} (VST)", name="Test Gain")
    assert w.p_rows["vst:0"][1].cget("text") == "0.0 dB"    # (the plugin's own texts are never translated)
    sw, sh = w.win.winfo_screenwidth(), w.win.winfo_screenheight()
    assert w.win.winfo_width() <= sw and w.win.winfo_height() <= sh - 60
    w.close()
    print("OK", flush=True)
    app.quit()

wait(lambda: len(app.tracks) == 3 and app.vst_loaded, loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)


@needs_miniaudio
@needs_gui
def test_about_names_the_vst_trademark(tmp_path):
    from test_audio_gui_25 import _env, make_library

    music, _ = make_library(tmp_path, seconds=2)
    env = _env(tmp_path, music)
    body = """
import tkinter as tk
from realhires import player_gui, vsthost
shown = []
player_gui.messagebox.showinfo = lambda title, text, **k: shown.append(text)
root = tk.Tk()
app = player_gui.PlayerApp(root)
app.about()
assert vsthost.TRADEMARK in shown[0], shown
print("OK", flush=True)
app.quit()
"""
    run_script(tmp_path, body, env)
