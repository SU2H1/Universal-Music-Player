"""2.5, items 7 and 8 in the Tk player: the Playback info window's Output rows are
controls (the device, the equalizer, gapless, ReplayGain, the resampling quality, the
output format, dither and the volume) that act at once and are saved, the ones that
cannot apply are disabled and say why, ReplayGain is heard from tags and from the
player's own measurements, and the loudness job runs only while ReplayGain is on, shows
its progress and never changes a song's file.  Then the same window in Japanese.  The
window is as small as on the 1024 x 768 CI runners.  Run in a subprocess, as
test_player_gui.py's tests (skipped without Tk or a display; locally: xvfb-run -a
python -m pytest).  With AUDIO25_SHOTS set to a folder, screenshots are saved there."""

import hashlib
import json
import os
import shutil
import subprocess

import numpy as np
import pytest

from test_player_gui import _gui_available, _has_miniaudio, run_script
from realhires import replaygain as rg
from realhires import settings

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
needs_gui = pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
needs_miniaudio = pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")


def make_library(root, seconds=6):
    """An album of three songs: one with ReplayGain tags, a loud and a quiet one without."""
    music = root / "Music" / "Invented Band" / "Levels"
    music.mkdir(parents=True)
    out = {}
    for n, (title, level, tags) in enumerate((
            ("Tagged", 0.25, {"REPLAYGAIN_TRACK_GAIN": "-6.00 dB", "REPLAYGAIN_TRACK_PEAK": "0.250000",
                              "REPLAYGAIN_ALBUM_GAIN": "-3.00 dB", "REPLAYGAIN_ALBUM_PEAK": "0.250000"}),
            ("Loud", 0.25, {}), ("Quiet", 0.079, {})), start=1):
        x = np.random.default_rng(n).uniform(-level, level, (44100 * seconds, 2))
        path = music / f"{n:02d} {title}.flac"
        cmd = ["ffmpeg", "-v", "error", "-y", "-f", "f64le", "-ar", "44100", "-ac", "2", "-i", "-"]
        for k, v in dict(tags, title=title, artist="Invented Band", album="Levels", track=str(n)).items():
            cmd += ["-metadata", f"{k}={v}"]
        subprocess.run(cmd + ["-c:a", "flac", "-sample_fmt", "s16", str(path)], input=x.astype("<f8").tobytes(),
                       check=True)
        out[title] = str(path)
    return str(root / "Music"), out


def _env(tmp_path, music, **values):
    cfg = settings.Settings()
    cfg.library_folders = [music]
    cfg.theme = "Light"
    cfg.analyse_moods = False
    for k, v in values.items():
        setattr(cfg, k, v)
    settings.save(cfg, str(tmp_path / "settings.json"))
    return dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
                REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
                REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
                REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_TABS=str(tmp_path / "tabs"),
                REALHIRES_AUDIO_BACKEND="null")


HELPERS = """
import subprocess
import tkinter as tk
from realhires import audioout, eq, player_gui, playerstate, settings
from realhires import replaygain as rg
from realhires.i18n import tr
player_gui.messagebox.askyesno = lambda *a, **k: True
player_gui.messagebox.showinfo = lambda *a, **k: None
SHOTS = os.environ.get("AUDIO25_SHOTS", "")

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

def shot(name):
    if SHOTS:
        root.update()
        time.sleep(0.3)
        root.update()
        subprocess.run(["import", "-window", "root", os.path.join(SHOTS, name + ".png")], check=False)

def rows():
    # the Output section of the open Playback info window: {label: text}
    app.info_window.refresh()
    return dict(next(r for s, r in app.info_window.sections if s == tr("Output")))

def gain_row():
    return app.engine.output_info()["replaygain"]

root = tk.Tk()
root.geometry(os.environ.get("AUDIO25_GEOMETRY", "1024x740+0+0"))  # the CI runners' 1024 x 768 screens
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
"""


@needs_ffmpeg
@needs_miniaudio
@needs_gui
def test_playback_info_controls_and_replaygain_in_the_player(tmp_path):
    music, songs = make_library(tmp_path)
    before = {p: hashlib.sha256(open(p, "rb").read()).hexdigest() for p in songs.values()}
    env = _env(tmp_path, music)
    body = f"""
S = {json.dumps(songs)}
""" + HELPERS + """
status = []

def watch():  # the sidebar's status, for the job's progress
    status.append(app.sidebar.status.cget("text"))
    root.after(30, watch)

def loaded():
    # ReplayGain is off: nothing is measured
    assert app.cfg.replaygain == "Off" and not app.loudness_busy() and app.loud_last is None and not app.loudness
    assert app.measure_loudness() is False
    app.play_list([app.by_path[S["Tagged"]]], 0)
    wait(lambda: app.engine.position() > 0.2, playing, what="the tagged song playing")

def playing():
    app.open_info()
    w = app.info_window
    root.update()
    out = rows()
    print("rows", out, flush=True)
    assert list(out) == ["Device", "Output", "Output format", "Dither", "Bit-perfect", "Resampling",
                         "Resampling quality", "ReplayGain", "Volume", "Equalizer", "DSP", "Gapless"], list(out)
    assert out["DSP"] == "Off"  # 2.5 item 11a: the DSP chain's row
    assert out["Device"] == "NULL Playback Device" and out["Output"] == "44.1 kHz, 32-bit float, stereo"
    assert out["Output format"] == "32-bit float" and out["Resampling quality"] == "High"
    assert out["Dither"] == "TPDF. Only used when the output format is 16-, 24- or 32-bit."
    assert out["ReplayGain"] == "Off" and out["Gapless"] == "On" and out["Equalizer"] == "Off"
    assert out["Resampling"] == "None: the device runs at the song's rate"
    # item 7: these rows are controls
    c = w.controls
    assert set(c) == {"device", "output_format", "dither", "resampler_quality", "replaygain", "volume", "eq",
                      "dsp", "gapless"}, set(c)
    assert c["replaygain"].var.get() == "Off" and c["output_format"].var.get() == "32-bit float"
    assert [s for _, s in c["replaygain"].choices] == ["Off", "Track", "Album"]
    assert [s for _, s in c["dither"].choices] == ["Off", "TPDF", "Noise shaping"]
    assert [s for _, s in c["resampler_quality"].choices] == ["Standard", "High", "Very high"]
    assert [s for _, s in c["output_format"].choices] == ["32-bit float", "16-bit", "24-bit", "32-bit"]
    assert c["device"].choices[0] == ("", "System default") and c["device"].var.get() == "System default"
    assert ("NULL Playback Device", "NULL Playback Device") in c["device"].choices
    eq_names = [s for _, s in c["eq"].choices]
    assert eq_names[0] == "Off" and eq_names[-1] == "Open Equalizer…" and "Rock" in eq_names, eq_names
    assert c["eq"].var.get() == "Off" and c["gapless"].var.get() is True
    # a control that cannot apply is disabled and says why
    assert str(c["dither"].box.cget("state")) == "disabled" and not c["dither"].enabled
    assert c["dither"].note.cget("text") == audioout.DITHER_OFF and c["dither"].note.winfo_manager() == "pack"
    assert str(c["output_format"].box.cget("state")) == "readonly" and c["volume"].slider.enabled
    # the window fits the screen of the CI runners
    w.win.update_idletasks()
    assert w.win.winfo_reqwidth() <= 1024 and w.win.winfo_reqheight() <= 740, (w.win.winfo_reqwidth(),
                                                                                w.win.winfo_reqheight())
    shot("info-off")
    # ReplayGain from the menu: saved, heard at once, and the job starts
    watch()
    c["replaygain"].box.current(1)
    c["replaygain"].box.event_generate("<<ComboboxSelected>>")
    root.update()
    assert app.cfg.replaygain == "Track" and settings.load().replaygain == "Track"
    wait(lambda: gain_row().startswith("Track gain"), tagged_gain, what="the tags' gain heard")

def tagged_gain():
    assert gain_row() == "Track gain −6.00 dB (from the song's tags)", gain_row()
    assert rows()["ReplayGain"] == gain_row()
    c = app.info_window.controls["replaygain"]
    assert c.var.get() == "Track" and c.note.cget("text") == gain_row()
    wait(lambda: app.loud_last is not None, measured, what="the loudness job")

def measured():
    print("loudness", app.loud_last, {os.path.basename(p): m for p, m in app.loudness.items()}, flush=True)
    assert app.loud_last == (2, 1, 0), app.loud_last     # two measured, the tagged one only noted
    assert set(app.loudness) == {S["Loud"], S["Quiet"]}
    loud, quiet = app.loudness[S["Loud"]], app.loudness[S["Quiet"]]
    assert abs((loud.lufs - quiet.lufs) - 10.0) < 0.4 and loud.peak_db is not None, (loud, quiet)
    assert any(s.startswith("Measuring loudness: ") and s.endswith(" of 3 songs") for s in status), status
    assert app.sidebar.status.cget("text") == ""      # cleared when the job ends
    store = rg.LoudnessStore()
    assert store.counts() == (2, 1) and store.get(S["Loud"]) == loud
    store.close()
    assert app.measure_loudness() is True              # again: nothing is left to do
    wait(lambda: not app.loudness_busy() and app.loud_last == (0, 0, 0), play_untagged, what="the second run")

def play_untagged():
    app.play_list([app.by_path[S["Loud"]], app.by_path[S["Quiet"]]], 0)
    wait(lambda: app.engine.current == S["Loud"] and gain_row().startswith("Track gain"), untagged_gain,
         what="the measured gain heard")

def untagged_gain():
    loud = app.loudness[S["Loud"]]
    want = rg.choose("Track", rg.Known(measured=loud))
    assert gain_row() == rg.row_text("Track", want) and "(measured by the player)" in gain_row(), gain_row()
    # Album: the album's gain, from its measured songs
    c = app.info_window.controls["replaygain"]
    c.choose("Album")
    root.update()
    assert app.cfg.replaygain == "Album"
    wait(lambda: gain_row().startswith("Album gain"), album_gain, what="the album's gain heard")

def album_gain():
    album = rg.album_measured([app.loudness[S["Loud"]], app.loudness[S["Quiet"]]])
    want = rg.choose("Album", rg.Known(measured=app.loudness[S["Loud"]], album=album))
    assert gain_row() == rg.row_text("Album", want), (gain_row(), want)
    assert rows()["ReplayGain"] == gain_row()
    shot("info-album")
    c = app.info_window.controls
    # Gapless: a switch
    c["gapless"].check.invoke()
    root.update()
    assert app.cfg.gapless is False and settings.load().gapless is False and app.engine.gapless is False
    assert rows()["Gapless"] == "Off" and app.info_window.controls["gapless"].check.cget("text") == "Off"
    app.info_window.controls["gapless"].check.invoke()
    assert app.cfg.gapless is True and app.engine.gapless is True
    # the equalizer: Off, the presets, and Open Equalizer…
    c = app.info_window.controls
    names = [v for v, _ in c["eq"].choices]
    c["eq"].box.current(names.index("builtin:Rock"))
    c["eq"].box.event_generate("<<ComboboxSelected>>")
    root.update()
    st = app.state.eq
    assert st["enabled"] and st["graphic"]["preset"] == "Rock" and app.bar.eq.on
    assert playerstate.load().eq["graphic"]["preset"] == "Rock" and playerstate.load().eq["enabled"]
    assert rows()["Equalizer"].startswith("Graphic: Rock"), rows()["Equalizer"]
    c = app.info_window.controls
    assert c["eq"].var.get() == "Rock" and c["eq"].note.cget("text").startswith("Graphic: Rock")
    c["eq"].choose("open")
    root.update()
    assert app.eq_window is not None and app.eq_window.win.winfo_exists()
    app.info_window.controls["eq"].choose("builtin:Jazz")      # the open Equalizer window follows
    root.update()
    assert app.eq_window.state["graphic"]["preset"] == "Jazz" and app.state.eq["graphic"]["preset"] == "Jazz"
    app.eq_window.close()
    app.info_window.controls["eq"].choose("off")
    root.update()
    assert not app.state.eq["enabled"] and not playerstate.load().eq["enabled"] and rows()["Equalizer"] == "Off"
    assert app.info_window.controls["eq"].var.get() == "Off"
    # the device
    c = app.info_window.controls
    c["device"].choose("NULL Playback Device")
    root.update()
    assert app.cfg.output_device == "NULL Playback Device" and settings.load().output_device == "NULL Playback Device"
    assert app.engine.device == "NULL Playback Device"
    assert app.info_window.controls["device"].var.get() == "NULL Playback Device"
    app.info_window.controls["device"].choose("")
    root.update()
    assert app.cfg.output_device == "" and app.info_window.controls["device"].var.get() == "System default"
    # the volume
    app.info_window.controls["volume"].choose(0.5)
    root.update()
    assert app.state.volume == 0.5 and abs(app.bar.volume.value - 0.5) < 1e-9 and abs(app.engine.gain - 0.25) < 1e-9
    assert rows()["Volume"] == "−12.0 dB", rows()["Volume"]
    assert playerstate.load().volume == 0.5
    # the output format and dither
    app.info_window.controls["output_format"].choose("16-bit")
    root.update()
    assert app.cfg.output_format == "16-bit" and settings.load().output_format == "16-bit"
    wait(lambda: app.engine.output_info()["sample_format"] == "i16" and app.engine.position() > 0, integers,
         what="the device opened with 16-bit integers")

def integers():
    out = rows()
    assert out["Output"] == "44.1 kHz, 16-bit integer, stereo" and out["Output format"] == "16-bit", out
    assert out["Dither"] == "TPDF"
    c = app.info_window.controls
    assert c["dither"].enabled and str(c["dither"].box.cget("state")) == "readonly"
    assert c["dither"].note.winfo_manager() == ""       # nothing to say: the note is gone
    c["dither"].choose("Noise shaping")
    root.update()
    assert app.cfg.dither == "Noise shaping" and app.engine._dither_mode == "Noise shaping"
    assert settings.load().dither == "Noise shaping" and rows()["Dither"] == "Noise shaping"
    app.info_window.controls["resampler_quality"].choose("Very high")
    root.update()
    assert app.cfg.resampler_quality == "Very high" and app.engine._quality == "Very high"
    assert rows()["Resampling quality"] == "Very high"
    shot("info-integers")
    # bit-perfect playback: the volume and the output format cannot apply, and say why
    app.set_setting("bit_perfect", True)
    app.play_list([app.by_path[S["Tagged"]]], 0)
    wait(lambda: app.engine.current == S["Tagged"] and app.engine.output_info()["bit_perfect"].startswith("No: "),
         bit_perfect, what="bit-perfect playback with ReplayGain")

def bit_perfect():
    out = rows()
    print("bit-perfect rows", out, flush=True)
    assert out["Bit-perfect"] == ("No: ReplayGain is on, so the samples are changed. The device still runs at "
                                  "44.1 kHz."), out["Bit-perfect"]
    assert out["Volume"] == "0.0 dB. " + audioout.VOLUME_OFF and out["Output format"] == "16-bit. " + audioout.FORMAT_OFF
    assert out["ReplayGain"] == "Album gain −3.00 dB (from the song's tags)"
    c = app.info_window.controls
    assert not c["volume"].slider.enabled and c["volume"].note.cget("text") == audioout.VOLUME_OFF
    assert str(c["output_format"].box.cget("state")) == "disabled"
    assert c["output_format"].note.cget("text") == audioout.FORMAT_OFF
    assert c["dither"].enabled      # bit-perfect playback with processing on converts to integers itself
    c["volume"].choose(0.9)         # a disabled control does nothing
    assert app.state.volume == 0.5
    w = app.info_window.win
    w.update_idletasks()
    assert w.winfo_reqwidth() <= 1024 and w.winfo_reqheight() <= 740, (w.winfo_reqwidth(), w.winfo_reqheight())
    shot("info-bit-perfect")
    # Copy holds the rows as they read
    text = app.info_window.text()
    assert "  ReplayGain: Album gain −3.00 dB (from the song's tags)" in text and "  Dither: Noise shaping" in text
    # ReplayGain off again: the song plays as it is, bit-perfect
    c["replaygain"].choose("Off")
    root.update()
    assert app.cfg.replaygain == "Off" and app.loud_stop.is_set()
    wait(lambda: app.engine.output_info()["bit_perfect"].startswith("Yes: "), settings_page, what="bit-perfect again")

def settings_page():
    assert rows()["ReplayGain"] == "Off"
    app.info_window.close()
    # the Settings page has the same settings, after Bit-perfect playback
    app.show_page("settings", group="Playback")
    root.update()
    page = app.pages["settings"]
    for name in ("replaygain", "resampler_quality", "resample_to", "output_format", "dither"):
        assert name in page.boxes, (name, list(page.boxes))
    assert page.boxes["dither"].get() == "Noise shaping" and page.boxes["output_format"].get() == "16-bit"
    assert page.boxes["resample_to"].get() == "Only when the device needs it"
    for name in ("replaygain_preamp_db", "replaygain_prevent_clipping"):
        assert name in page.help_labels, name
    shot("settings-playback")
    # a fixed rate from the Settings page: the song is resampled, and Playback info says why
    page._set("resample_to", "96 kHz")
    page._set("bit_perfect", False)
    root.update()
    assert app.cfg.resample_to == "96 kHz" and app.engine._resample_to == "96 kHz"
    wait(lambda: app.engine.output_info()["rate"] == 96000 and app.engine.position() > 0, fixed_rate,
         what="the fixed rate")

def fixed_rate():
    app.open_info()
    out = rows()
    assert out["Resampling"].startswith("From 44.1 kHz to 96 kHz (") and out["Resampling"].endswith(
        "Very high quality). This rate is chosen in Settings."), out["Resampling"]
    assert out["Output"] == "96 kHz, 16-bit integer, stereo"
    app.info_window.close()
    app.quit()
    print("OK", flush=True)

wait(lambda: len(app.tracks) == 3 and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    log = run_script(tmp_path, body, env)
    assert "rows" in log
    assert before == {p: hashlib.sha256(open(p, "rb").read()).hexdigest() for p in songs.values()}, \
        "a song's file was changed"
    saved = settings.load(str(tmp_path / "settings.json"))
    assert (saved.replaygain, saved.dither, saved.output_format, saved.resampler_quality, saved.resample_to) == (
        "Off", "Noise shaping", "16-bit", "Very high", "96 kHz")
    # what the player measured is kept for the next start
    store = rg.LoudnessStore(str(tmp_path / "library.sqlite"))
    assert store.counts() == (2, 1)
    store.close()


@needs_ffmpeg
@needs_miniaudio
@needs_gui
def test_playback_info_controls_in_japanese(tmp_path):
    music, songs = make_library(tmp_path, seconds=4)
    env = _env(tmp_path, music, language="日本語", replaygain="Track", output_format="24-bit")
    body = f"""
S = {json.dumps(songs)}
""" + HELPERS + """
def loaded():
    app.play_list([app.by_path[S["Tagged"]]], 0)
    wait(lambda: app.engine.position() > 0.2 and gain_row().startswith("Track gain"), playing, what="playing")

def playing():
    app.open_info()
    root.update()
    out = rows()
    print("rows", out, flush=True)
    assert list(out) == ["デバイス", "出力", "出力形式", "ディザ", "ビットパーフェクト", "リサンプリング",
                         "リサンプリング品質", "リプレイゲイン", "音量", "イコライザ", "DSP", "ギャップレス"], list(out)
    assert out["リプレイゲイン"] == "トラックゲイン −6.00 dB（曲のタグから）", out["リプレイゲイン"]
    assert out["出力形式"] == "24ビット" and out["ディザ"] == "TPDF" and out["リサンプリング品質"] == "高"
    assert out["出力"] == "44.1 kHz、24ビット整数、ステレオ", out["出力"]
    c = app.info_window.controls
    assert [s for _, s in c["replaygain"].choices] == ["オフ", "トラック", "アルバム"]
    assert [s for _, s in c["dither"].choices] == ["オフ", "TPDF", "ノイズシェーピング"]
    assert c["replaygain"].var.get() == "トラック" and c["eq"].choices[-1][1] == "イコライザを開く…"
    assert c["gapless"].check.cget("text") == "オン" and c["device"].var.get() == "システムの既定"
    # the stored values stay English
    c["dither"].choose("Noise shaping")
    c["replaygain"].choose("Album")
    root.update()
    assert app.cfg.dither == "Noise shaping" and app.cfg.replaygain == "Album"
    assert settings.load().replaygain == "Album"
    wait(lambda: gain_row().startswith("Album gain"), album, what="the album gain")

def album():
    out = rows()
    assert out["リプレイゲイン"] == "アルバムゲイン −3.00 dB（曲のタグから）", out["リプレイゲイン"]
    assert out["ディザ"] == "ノイズシェーピング"
    app.set_setting("bit_perfect", True)
    wait(lambda: app.engine.output_info()["bit_perfect"].startswith("No: "), bit_perfect, what="bit-perfect")

def bit_perfect():
    out = rows()
    print("bit-perfect rows", out, flush=True)
    for text in out.values():
        assert not any(w in text for w in ("ReplayGain is", "Not used", "chooses", "samples")), text
    assert out["ビットパーフェクト"].startswith("いいえ：リプレイゲインがオンのため、サンプルが変更されます。"), out
    assert "ビットパーフェクト再生では使いません" in out["音量"], out["音量"]
    c = app.info_window.controls
    assert "ビットパーフェクト再生" in c["output_format"].note.cget("text")
    w = app.info_window.win
    w.update_idletasks()
    assert w.winfo_reqwidth() <= 1024 and w.winfo_reqheight() <= 740, (w.winfo_reqwidth(), w.winfo_reqheight())
    shot("info-ja")
    app.info_window.close()
    app.show_page("settings", group="Playback")
    root.update()
    shot("settings-ja")
    app.quit()
    print("OK", flush=True)

wait(lambda: len(app.tracks) == 3 and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)


@needs_ffmpeg
@needs_miniaudio
@needs_gui
def test_dither_follows_the_device_and_replaygain_never_reads_tags_in_the_window(tmp_path):
    """Review of 2.5 in the Tk player: with the default "32-bit float" on a device that has
    only 16-bit integers, the Dither control is enabled (the app dithers for that device)
    and the Output format row says why; the note says what the device was opened with
    whenever it is open; turning ReplayGain on reads the song's tags in a thread, never in
    the window's; albums' measured loudness follows a library change; and the moods job's
    progress in the sidebar replaces the loudness job's, which comes back after it."""
    music, songs = make_library(tmp_path)
    env = _env(tmp_path, music)
    body = f"""
S = {json.dumps(songs)}
""" + HELPERS + """
import threading
from realhires import player as player_mod
read_on = []
real_read = player_mod.rg_mod.read_tags

def recording_read(path):
    read_on.append(threading.current_thread().name)
    return real_read(path)

player_mod.rg_mod.read_tags = recording_read
rg.read_tags = recording_read

def loaded():
    # the sidebar's status: the moods job's progress replaces the loudness job's (as in Rust),
    # the loudness job's comes back after it, and neither replaces another text
    st = app.sidebar.status
    assert st.cget("text") == ""
    app._set_loudness_status("Measuring loudness: 1 of 3 songs")
    assert st.cget("text") == "Measuring loudness: 1 of 3 songs"
    app._set_mood_status("Analysing moods: 1 of 3 songs")
    assert st.cget("text") == "Analysing moods: 1 of 3 songs"
    app._set_loudness_status("Measuring loudness: 2 of 3 songs")
    assert st.cget("text") == "Analysing moods: 1 of 3 songs"
    app._set_mood_status("")
    assert st.cget("text") == "Measuring loudness: 2 of 3 songs"
    app._set_loudness_status("")
    assert st.cget("text") == ""
    app.sidebar.set_status("Updating the library: 1 of 3 songs")
    app._set_loudness_status("Measuring loudness: 1 of 3 songs")
    app._set_mood_status("Analysing moods: 1 of 3 songs")
    assert st.cget("text") == "Updating the library: 1 of 3 songs"
    app.sidebar.set_status("")
    app._set_loudness_status("")
    assert st.cget("text") == ""
    # a device that has only 16-bit integers (a PulseAudio sink in s16le)
    app.engine.output.normal_formats = lambda device: ["i16"]
    app.play_list([app.by_path[S["Tagged"]]], 0)
    wait(lambda: app.engine.output_info()["sample_format"] == "i16" and app.engine.position() > 0.2, playing,
         what="the song playing on the 16-bit device")

def playing():
    assert app.cfg.output_format == "32-bit float" and not read_on, read_on
    app.open_info()
    root.update()
    out = rows()
    print("rows", out, flush=True)
    assert out["Output"] == "44.1 kHz, 16-bit integer, stereo", out["Output"]
    assert out["Output format"] == "32-bit float. The device has no 32-bit float format, so 16-bit is used."
    assert out["Dither"] == "TPDF", out["Dither"]
    c = app.info_window.controls
    assert c["dither"].enabled and str(c["dither"].box.cget("state")) == "readonly"
    assert c["dither"].note.winfo_manager() == ""
    # the note says what the device was opened with, also while the window shows another song
    other = dict(app.audio_output_rows(app.engine.output_info(), False, 0))
    assert other["Output format"] == out["Output format"], other
    # ReplayGain on from the window: the tags are read in a thread, the song goes on with the gain
    c["replaygain"].choose("Album")
    root.update()
    assert app.cfg.replaygain == "Album"
    assert "MainThread" not in read_on, read_on
    wait(lambda: gain_row().startswith("Album gain") and app.loud_last is not None, measured,
         what="the album's gain heard and the loudness job done")

def measured():
    assert gain_row() == "Album gain −3.00 dB (from the song's tags)", gain_row()
    assert read_on and "MainThread" not in read_on, read_on
    # albums' measured loudness follows the library: without Quiet, the album is Loud alone
    loud, quiet = app.loudness[S["Loud"]], app.loudness[S["Quiet"]]
    assert app.loudness_of(S["Loud"]) == (loud, rg.album_measured([loud, quiet]))
    everything = list(app.tracks)
    app.set_tracks([t for t in everything if t.path != S["Quiet"]])
    assert app.loudness_of(S["Loud"]) == (loud, rg.album_measured([loud])), app.loudness_of(S["Loud"])
    app.set_tracks(everything)
    assert app.loudness_of(S["Loud"]) == (loud, rg.album_measured([loud, quiet]))
    app.info_window.close()
    app.quit()
    print("OK", flush=True)

wait(lambda: len(app.tracks) == 3 and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)
