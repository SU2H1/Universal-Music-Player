"""2.5 (docs/player-spec.md, "2.5" item 6): Previous, Play/Pause and Next on the Windows
taskbar (realhires/taskbar.py).  The pure part (the buttons for the player's state, decoding
a WM_COMMAND, the icons' pixels, THUMBBUTTON's layout, the tooltips) is tested on every
system and against the Rust vectors; the player's hook with clicks put in as the toolbar
would (a Tk subprocess, as test_player_gui.py's tests run); and, on Windows only, the toolbar
attached to a real Tk window, with "TaskbarButtonCreated" and every button's click sent to it
(locally: xvfb-run -a python -m pytest)."""

import ctypes
import hashlib
import json
import os
import shutil
import subprocess
import sys

import pytest

from player_library import make_library
from test_player_gui import _gui_available, _has_miniaudio, run_script
from realhires import i18n, settings, taskbar

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
windows_only = pytest.mark.skipif(sys.platform != "win32", reason="the taskbar's toolbar exists on Windows only")


# ------------------------------------------------------------------ the pure part ---
def test_buttons_follow_the_players_state():
    idle = taskbar.buttons(False, False)
    assert [b.action for b in idle] == ["previous", "play_pause", "next"]
    assert [b.enabled for b in idle] == [False, True, False], "Previous and Next are disabled when nothing plays"
    assert [b.icon for b in idle] == ["previous", "play", "next"]
    assert [b.tooltip for b in idle] == ["Previous", "Play", "Next"]
    playing = taskbar.buttons(True, True)
    assert [b.enabled for b in playing] == [True, True, True]
    assert (playing[1].icon, playing[1].tooltip) == ("pause", "Pause")
    assert taskbar.buttons(True, False)[1].icon == "play"
    assert [b.id for b in playing] == [taskbar.BUTTON_IDS[a] for a in taskbar.ACTIONS]
    assert len(set(taskbar.BUTTON_IDS.values())) == 3


def test_tooltips_are_the_playback_bars_and_so_their_japanese():
    try:
        i18n.set_language("日本語")
        for b in taskbar.buttons(True, False) + taskbar.buttons(True, True):
            shown = i18n.tr(b.tooltip)
            assert shown != b.tooltip, f"{b.tooltip!r} has no Japanese"
        assert i18n.tr(taskbar.TOOLTIPS["previous"]) == i18n.tr("Previous")
    finally:
        i18n.set_language("English")


def test_clicks_are_decoded_and_other_commands_left_alone():
    for action, bid in taskbar.BUTTON_IDS.items():
        w = taskbar.command_wparam(bid)
        assert w == (0x1800 << 16) | bid
        assert taskbar.decode_command(w) == action
        assert taskbar.decode_command(bid) is None, "a menu's command with the same id is the window's"
        assert taskbar.decode_command(taskbar.command_wparam(bid, 1)) is None, "an accelerator's"
        assert taskbar.decode_command((7 << 40) | w) == action, "only the low 32 bits count"
    assert taskbar.decode_command(taskbar.command_wparam(0x7A04)) is None
    assert taskbar.decode_command(0) is None


def test_icon_sizes_and_the_light_taskbar():
    assert [taskbar.icon_size(d) for d in (0, 72, 96, 120, 144, 192, 288)] == [16, 16, 16, 20, 24, 32, 48]
    assert taskbar.icon_size(10_000) == 96
    assert not taskbar.light_taskbar(None) and not taskbar.light_taskbar(0)
    assert taskbar.light_taskbar(1)
    assert not taskbar.light_taskbar(True), "a DWORD, not a flag"
    if sys.platform != "win32":
        assert taskbar.system_uses_light_taskbar() is False


def test_icons_are_white_or_black_and_look_like_the_playback_bars():
    for name in taskbar.ICONS:
        for size in (16, 24, 32):
            for light in (False, True):
                px = taskbar.icon_rgba(name, size, light)
                assert len(px) == size * size * 4
                colour = 0 if light else 255
                for k in range(0, len(px), 4):
                    if px[k + 3]:
                        assert px[k:k + 3] == bytes((colour,) * 3)
                    else:
                        assert px[k:k + 3] == b"\0\0\0"
                alpha = px[3::4]
                assert alpha.count(255) >= size * size // 10, f"{name} {size}: solid"
                # a transparent border: the shapes stay inside the 16-unit grid's margin
                assert not any(alpha[:size]) and not any(alpha[-size:])
                assert not any(alpha[y * size] for y in range(size))
    # Previous is Next mirrored, Play a right-pointing triangle, Pause two bars
    nxt, prev = taskbar.icon_rgba("next", 16, False)[3::4], taskbar.icon_rgba("previous", 16, False)[3::4]
    assert all(prev[y * 16 + x] == nxt[y * 16 + 15 - x] for y in range(16) for x in range(16))
    play = taskbar.icon_rgba("play", 16, False)[3::4]
    assert play[8 * 16 + 5] == 255 and play[8 * 16 + 12] > 0 and play[3 * 16 + 12] == 0
    pause = taskbar.icon_rgba("pause", 16, False)[3::4]
    assert pause[8 * 16 + 5] == 255 and pause[8 * 16 + 8] == 0 and pause[8 * 16 + 10] == 255
    # whole-pixel edges stay sharp at 100 %: the bars have no half-covered columns
    assert set(pause[8 * 16:9 * 16]) == {0, 255}


def test_icon_bitmaps_for_create_icon():
    rgba = taskbar.icon_rgba("play", 20, False)
    bgra = taskbar.icon_bgra(bytes([1, 2, 3, 4, 5, 6, 7, 8]))
    assert bgra == bytes([3, 2, 1, 4, 7, 6, 5, 8])
    mask = taskbar.and_mask(rgba, 20)
    assert len(mask) == 4 * 20, "rows of 20 pixels padded to 32 bits"
    for y in range(20):
        for x in range(20):
            bit = bool(mask[y * 4 + x // 8] & (0x80 >> (x % 8)))
            assert bit == (rgba[(y * 20 + x) * 4 + 3] == 0)
    assert len(taskbar.and_mask(taskbar.icon_rgba("play", 16, False), 16)) == 2 * 16


def test_tooltip_units_and_the_thumbbutton_layout():
    assert taskbar.tip_units("Next")[:5] == [ord(c) for c in "Next"] + [0]
    assert len(taskbar.tip_units("")) == 260
    long = taskbar.tip_units("x" * 300)
    assert long[258] == ord("x") and long[259] == 0
    # never half a surrogate pair at the end
    cut = taskbar.tip_units("y" * 258 + "\U0001F600")
    assert cut[258] == 0 and cut[257] == ord("y")
    assert taskbar.tip_units("a\U0001F600")[:3] == [ord("a"), 0xD83D, 0xDE00]
    # shobjidl_core.h's THUMBBUTTON with the default packing
    T = taskbar.THUMBBUTTON
    wide = ctypes.sizeof(ctypes.c_void_p) == 8
    assert ctypes.sizeof(T) == (552 if wide else 540)
    assert (T.iId.offset, T.iBitmap.offset, T.hIcon.offset) == (4, 8, 16 if wide else 12)
    assert T.szTip.offset == (24 if wide else 16) and T.dwFlags.offset == (544 if wide else 536)
    assert bytes(taskbar.GUID.parse(taskbar.CLSID_TASKBARLIST)).hex() == "44f3fd566dfdd011958a006097c9a090"
    assert bytes(taskbar.GUID.parse(taskbar.IID_ITASKBARLIST3)).hex() == "91fb1aea289e864b90e99e9f8a5eefaf"


def test_elsewhere_the_taskbar_only_passes_clicks_on():
    bar = taskbar.Taskbar(None)
    assert bar.poll(False, False) == [] and bar.win is None
    bar.click("next")
    bar.click("nonsense")
    bar.click("play_pause")
    assert bar.poll(True, True) == ["next", "play_pause"]
    assert bar.state == (True, True) and bar.buttons()[1].icon == "pause"
    bar.show(True, False)
    assert bar.buttons()[1].icon == "play"
    bar.close()
    bar.close()
    assert bar.win is None


def test_the_hook_does_what_the_playback_bars_buttons_do():
    class Engine:
        playing = False

    class App:
        def __init__(self):
            self.taskbar, self.engine, self.current, self.calls = taskbar.Taskbar(None), Engine(), None, []

        def play_pause(self):
            self.calls.append("play_pause")
            self.current = "song"
            self.engine.playing = not self.engine.playing

        def previous(self):
            self.calls.append("previous")

        def next(self):
            self.calls.append("next")

    app = App()
    taskbar.tick(app)
    assert app.taskbar.state == (False, False)
    app.taskbar.click("next")
    app.taskbar.click("previous")
    taskbar.tick(app)
    assert app.calls == [], "disabled while nothing plays"
    app.taskbar.click("play_pause")
    taskbar.tick(app)
    assert app.calls == ["play_pause"] and app.taskbar.state == (True, True), "the new state shown at once"
    for a in ("next", "previous", "play_pause"):
        app.taskbar.click(a)
    taskbar.tick(app)
    assert app.calls == ["play_pause", "next", "previous", "play_pause"]
    assert app.taskbar.state == (True, False)


def test_rust_vectors_hold_pythons_answers(tmp_path):
    out = tmp_path / "taskbar.json"
    subprocess.run([sys.executable, os.path.join(ROOT, "rust", "tools", "gen_taskbar_vectors.py"), str(out)],
                   check=True, capture_output=True)
    committed = os.path.join(ROOT, "rust", "crates", "core", "tests", "python_taskbar.json")
    with open(out, encoding="utf-8") as a, open(committed, encoding="utf-8") as b:
        assert json.load(a) == json.load(b), "run rust/tools/gen_taskbar_vectors.py"
    data = json.loads(out.read_text(encoding="utf-8"))
    play16 = next(i for i in data["icons"] if i["icon"] == "play" and i["size"] == 16 and not i["light"])
    assert play16["rgba"] == hashlib.sha1(taskbar.icon_rgba("play", 16, False)).hexdigest()


# ---------------------------------------------------------- the Tk player's hook ---
def _env(tmp_path, lib):
    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    cfg.theme = "Light"
    cfg.analyse_moods = False
    settings.save(cfg, str(tmp_path / "settings.json"))
    return dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
                REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
                REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
                REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_TABS=str(tmp_path / "tabs"),
                REALHIRES_AUDIO_BACKEND="null", NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost")


@needs_ffmpeg
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
def test_taskbar_clicks_in_the_tk_player(tmp_path):
    """Clicks put in as the toolbar would do what the playback bar's buttons do: Previous
    and Next nothing while nothing plays, Play/Pause pauses and plays (the toolbar showing
    Play or Pause at once), Next and Previous move through the album; Quit closes it."""
    lib = make_library(tmp_path, seconds=12, mp3=False)
    body = f"LIB = {json.dumps(lib)}\n" + r"""
import tkinter as tk
from realhires import player_gui, taskbar
player_gui.messagebox.askyesno = lambda *a, **k: True
player_gui.messagebox.showinfo = lambda *a, **k: None
state = {}

def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)

def wait(cond, then, timeout=90.0, what="", start=None):
    start = start or time.monotonic()
    if cond():
        return root.after(50, then)
    assert time.monotonic() - start < timeout, "timed out: " + what
    root.after(100, lambda: wait(cond, then, timeout, what, start))

root = tk.Tk()
root.geometry("1024x700")
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
bar = app.taskbar

def taken():  # the clicks put in were drained by a tick (and acted on in it)
    return not bar.events

def loaded():
    print("toolbar on this system:", bar.win is not None, bar.error, flush=True)
    assert bar.state == (False, False), bar.state
    assert [b.enabled for b in bar.buttons()] == [False, True, False]
    assert bar.buttons()[1].tooltip == "Play"
    bar.click("next")
    bar.click("previous")
    wait(taken, idle_clicks, what="the clicks taken")

def idle_clicks():
    assert app.current is None, "Next and Previous start nothing"
    album = next(a for a in app.albums if a["title"] == "Northern Lights")
    state["songs"] = [t.path for t in album["tracks"]]
    app.play_list(album["tracks"], 0, album["title"])
    wait(lambda: app.engine.playing and bar.state == (True, True), playing, what="the first song")

def playing():
    songs = state["songs"]
    assert app.current == songs[0]
    assert [b.enabled for b in bar.buttons()] == [True, True, True]
    assert (bar.buttons()[1].icon, bar.buttons()[1].tooltip) == ("pause", "Pause")
    bar.click("play_pause")
    wait(taken, paused, what="Pause")

def paused():
    assert not app.engine.playing and bar.state == (True, False), "the toolbar shows Play at once"
    assert bar.buttons()[1].tooltip == "Play"
    bar.click("play_pause")
    wait(lambda: app.engine.playing, play_again, what="playing again")

def play_again():
    bar.click("next")
    wait(lambda: app.current == state["songs"][1] and app.engine.playing, second, what="the second song")

def second():
    bar.click("play_pause")  # paused, so its position stays where it is
    wait(lambda: taken() and not app.engine.playing, second_paused, what="the second song paused")

def second_paused():
    state["pos"] = app.position()
    bar.click("previous")
    wait(taken, went_back, what="Previous")

def went_back():
    songs = state["songs"]
    if state["pos"] <= 3.0:  # as the playback bar's Previous: the song before, else the start
        wait(lambda: app.current == songs[0], done, what="the first song again")
    else:
        assert app.current == songs[1] and app.position() < 1.0
        done()

def done():
    app.quit()
    assert bar.closed and bar.win is None
    print("OK")

wait(lambda: len(app.tracks) == len(LIB["songs"]) and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, _env(tmp_path, lib))


# ------------------------------------------------------------------- Windows only ---
@windows_only
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter")
def test_the_toolbar_on_a_real_tk_window(tmp_path):
    """The toolbar attaches to the Tk toplevel's frame window (its window procedure wrapped,
    the four icons made, ITaskbarList3 made); "TaskbarButtonCreated" makes it add its
    buttons; WM_COMMAND with THBN_CLICKED for each button id comes out of poll() as that
    button's action, while a menu's command with the same id is left to Tk; close() gives
    the window its own procedure back; a window destroyed while attached unhooks itself."""
    body = r"""
import ctypes
import tkinter as tk
from realhires import taskbar as t

u = ctypes.WinDLL("user32")
u.SendMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_ssize_t]
u.SendMessageW.restype = ctypes.c_ssize_t
get_proc = u.GetWindowLongPtrW
get_proc.argtypes = [ctypes.c_void_p, ctypes.c_int]
get_proc.restype = ctypes.c_ssize_t
u.RegisterWindowMessageW.argtypes = [ctypes.c_wchar_p]
u.RegisterWindowMessageW.restype = ctypes.c_uint

def mapped(w):
    start = time.monotonic()
    while not w.winfo_ismapped():
        assert time.monotonic() - start < 30, "the window never appeared"
        w.update()
    w.update()

def send(hwnd, msg, wparam=0):
    return u.SendMessageW(hwnd, msg, wparam, 0)

root = tk.Tk()
root.geometry("320x200+40+40")
mapped(root)
bar = t.Taskbar(root)
assert bar.poll(False, False) == []
assert bar.win is not None, "the toolbar did not attach: " + bar.error
win = bar.win
hwnd = win.hwnd
assert hwnd == t._frame_hwnd(root) and hwnd != root.winfo_id(), "the frame window, not Tk's child"
assert win.hooked and get_proc(hwnd, t.GWLP_WNDPROC) == win.proc_addr, "the window procedure is wrapped"
assert win in t._LIVE
assert win.old and win.taskbar, "Tk's procedure kept, ITaskbarList3 made"
assert sorted(win.icons) == sorted(t.ICONS) and all(win.icons.values()), "the four icons made"
created = u.RegisterWindowMessageW(t.TASKBAR_CREATED)
assert created == win.created_msg
send(hwnd, created)  # Explorer's message: the buttons are added
assert bar.poll(True, False) == []
print("toolbar added:", win.added, win.last_error, flush=True)  # needs Explorer's taskbar button
for action, bid in t.BUTTON_IDS.items():
    assert send(hwnd, t.WM_COMMAND, t.command_wparam(bid)) == 0
    got = bar.poll(True, True)
    assert got == [action], f"the click on {action} gave {got}"
    send(hwnd, t.WM_COMMAND, bid)  # a menu's command with the same id is Tk's
    assert bar.poll(True, True) == [], f"a menu command was taken as {action}"
send(hwnd, t.WM_COMMAND, t.command_wparam(t.BUTTON_IDS["next"]))
send(hwnd, t.WM_COMMAND, t.command_wparam(t.BUTTON_IDS["play_pause"]))
assert bar.poll(False, False) == ["next", "play_pause"], "two clicks come out in order"
send(hwnd, t.WM_SETTINGCHANGE)  # (WM_DPICHANGED is not sent: Tk may read its lParam's rectangle)
assert win.events and win.events[-1] == ("look", None)
assert bar.poll(False, False) == [] and len(win.icons) == 4 and bar.win is win
root.update()  # Tk still handles its window
bar.close()
assert get_proc(hwnd, t.GWLP_WNDPROC) == win.old, "Tk's own window procedure is back"
assert win not in t._LIVE and not win.hooked
send(hwnd, t.WM_COMMAND, t.command_wparam(t.BUTTON_IDS["next"]))
assert bar.poll(True, True) == [] and bar.win is None
root.update()

top = tk.Toplevel(root)
top.geometry("240x120+80+80")
mapped(top)
other = t.Taskbar(top)
other.poll(False, False)
assert other.win is not None, "the toplevel's toolbar did not attach: " + other.error
gone = other.win
send(gone.hwnd, t.WM_COMMAND, t.command_wparam(t.BUTTON_IDS["previous"]))
assert other.poll(True, False) == ["previous"]
top.destroy()
root.update()
assert gone.dead and not gone.hooked, "WM_NCDESTROY unhooked it"
assert other.poll(True, False) == [] and other.win is None, "a destroyed window's toolbar is dropped"
root.destroy()
print("OK")
"""
    run_script(tmp_path, body, dict(os.environ))


# ------------------------------------------- miniaudio and the window thread's COM ---
def test_miniaudio_works_off_the_window_thread_on_windows(monkeypatch):
    """miniaudio's context init calls CoInitializeEx and its uninit CoUninitialize without
    checking the first, which on the window's thread ended the COM the toolbar's object
    lives in (an access violation at Quit in the 2.5 CI).  On Windows the player's output
    therefore lists, probes, opens and closes devices on a thread of its own when the main
    thread asks; elsewhere, and on other threads, nothing changes."""
    from realhires import player

    seen = []
    monkeypatch.setattr(player.MiniaudioOutput, "_devices", lambda self: seen.append(("devices", _thread())) or [])
    monkeypatch.setattr(player.MiniaudioOutput, "_exclusive", lambda self, d: seen.append(("exclusive", _thread())))
    monkeypatch.setattr(player.MiniaudioOutput, "_open", lambda self, *a: seen.append(("open", _thread())))
    monkeypatch.setattr(player.MiniaudioOutput, "_close", lambda self: seen.append(("close", _thread())))
    out = player.MiniaudioOutput()

    def use():
        out.devices()
        out.exclusive("")
        out.open("", 44100, lambda n: None)
        out.close()

    monkeypatch.setattr(player, "SEPARATE_COM_THREAD", True)
    use()
    assert [k for k, _ in seen] == ["devices", "exclusive", "open", "close"]
    assert all(name == "realhires-miniaudio" for _, name in seen), seen
    seen.clear()
    t = __import__("threading").Thread(target=use, name="engine")
    t.start()
    t.join()
    assert all(name == "engine" for _, name in seen), "another thread does the work itself"
    seen.clear()
    monkeypatch.setattr(player, "SEPARATE_COM_THREAD", False)
    use()
    assert all(name == "MainThread" for _, name in seen), "outside Windows nothing changes"

    def broken():
        raise ValueError("no device")

    monkeypatch.setattr(player, "SEPARATE_COM_THREAD", True)
    with pytest.raises(ValueError, match="no device"):
        player.away_from_ui(broken)
    assert player.away_from_ui(lambda a, b=0: a + b, 2, b=3) == 5


def _thread():
    return __import__("threading").current_thread().name


@windows_only
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter")
def test_sound_devices_leave_the_toolbars_com_alone(tmp_path):
    """With a toolbar on the window, the player's output lists the devices and opens and closes
    one from the main thread, and the toolbar's object stays as it was.  When COM is ended on
    the window's thread behind the toolbar's back, it drops its object without calling it, is
    made again at the next poll, and closes without a crash."""
    body = r"""
import ctypes
import numpy as np
import tkinter as tk
import miniaudio
from realhires import player
from realhires import taskbar as t

def mapped(w):
    start = time.monotonic()
    while not w.winfo_ismapped():
        assert time.monotonic() - start < 30, "the window never appeared"
        w.update()
    w.update()

root = tk.Tk()
root.geometry("320x200+40+40")
mapped(root)
bar = t.Taskbar(root)
bar.poll(True, False)
assert bar.win is not None, "the toolbar did not attach: " + bar.error
win = bar.win
before = win._current_apartment()
print("apartment:", before, flush=True)
assert before == win.apartment and win._com_alive()
out = player.MiniaudioOutput(backends=[miniaudio.Backend.NULL])
for _ in range(3):
    out._dev_cache = None
    print("devices:", [d.name for d in out.devices()], flush=True)
    out.open("", 44100, lambda n: np.zeros((n, 2), np.float32))
    out.close()
assert win._current_apartment() == before and win._com_alive(), "the toolbar's COM was ended"
bar.poll(True, True)
assert bar.win is win and not win.dead

ole = ctypes.WinDLL("ole32")
ole.CoUninitialize.restype = None
for calls in range(1, 6):  # an unbalanced CoUninitialize, as a library could make (Tk may hold a share)
    ole.CoUninitialize()
    if win._current_apartment() != before:
        break
print("apartment after", calls, "CoUninitialize:", win._current_apartment(), flush=True)
if win._current_apartment() == before:
    print("COM stayed: the recovery could not be tried here", flush=True)
else:
    assert not win._com_alive() and win.taskbar is None and win.dead, "the toolbar dropped its object"
    ole.CoInitializeEx.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    bar.poll(True, False)
    assert bar.win is not None and bar.win is not win, "made again: " + bar.error
    assert bar.win._com_alive()
bar.close()
assert bar.win is None
root.update()
root.destroy()
print("OK")
"""
    run_script(tmp_path, body, dict(os.environ))


# TEMPORARY (2.5 CI diagnosis, to be removed): what happened to the toolbar's object when the
# player's miniaudio work ran on the window thread.  Both always fail, to show their logs.
DIAG = r"""
import ctypes
from ctypes import wintypes
from realhires import player as _pl
from realhires import taskbar as _tb

_k = ctypes.WinDLL("kernel32", use_last_error=True)
_k.GetModuleHandleW.argtypes = [ctypes.c_wchar_p]
_k.GetModuleHandleW.restype = ctypes.c_void_p
_k.GetModuleHandleExW.argtypes = [wintypes.DWORD, ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p)]
_k.GetModuleHandleExW.restype = wintypes.BOOL
_k.GetModuleFileNameW.argtypes = [ctypes.c_void_p, ctypes.c_wchar_p, wintypes.DWORD]
_k.VirtualQuery.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t]
_k.VirtualQuery.restype = ctypes.c_size_t

def _module_of(addr):
    h = ctypes.c_void_p()
    if not _k.GetModuleHandleExW(6, addr, ctypes.byref(h)):  # FROM_ADDRESS | UNCHANGED_REFCOUNT
        return None
    buf = ctypes.create_unicode_buffer(260)
    _k.GetModuleFileNameW(h, buf, 260)
    return buf.value.rsplit(chr(92), 1)[-1]

def _readable(addr):
    info = (ctypes.c_byte * 48)()
    if not addr or not _k.VirtualQuery(addr, info, 48):
        return False
    raw = bytes(info)
    state, protect = int.from_bytes(raw[32:36], "little"), int.from_bytes(raw[36:40], "little")
    return state == 0x1000 and protect not in (0, 1) and not protect & 0x100

_last = {}

def report(step, always=False):
    for w in list(_tb._LIVE):
        obj = w.taskbar
        line = ["apartment", w._current_apartment(), "ExplorerFrame", bool(_k.GetModuleHandleW("ExplorerFrame.dll"))]
        if obj:
            line += ["object", _readable(obj)]
            if _readable(obj):
                vt = ctypes.c_void_p.from_address(obj).value
                line += ["vtable", _module_of(vt) if vt else None, bool(vt) and _readable(vt)]
                if vt and _readable(vt):
                    rel = ctypes.c_void_p.from_address(vt + 16).value
                    line += ["Release in", _module_of(rel) if rel else None]
        text = " ".join(map(str, line))
        if always or _last.get(id(w)) != text:
            print("DIAG", step, "|", text, flush=True)
            _last[id(w)] = text

_pl.SEPARATE_COM_THREAD = False
import threading as _th

def _wrap(cls, name):
    real = getattr(cls, name)
    def wrapped(self, *a, **kw):
        try:
            return real(self, *a, **kw)
        finally:
            if _th.current_thread() is _th.main_thread():
                report(cls.__name__ + "." + name)
    setattr(cls, name, wrapped)

for _n in ("_devices", "_exclusive", "_open", "_close"):
    _wrap(_pl.MiniaudioOutput, _n)
_real_close = _tb._ThumbBar.close
def _close(self):
    report("before the toolbar's close", always=True)
    _real_close(self)
_tb._ThumbBar.close = _close
_real_show = _tb._ThumbBar.show
def _show(self, state):
    report("show")
    _real_show(self, state)
_tb._ThumbBar.show = _show
"""


@windows_only
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter")
def test_diagnose_the_toolbar_crash_in_the_player(tmp_path, monkeypatch):
    import test_player_gui as tpg

    got = {}
    real = tpg.run_script

    def run(tmp, body, env, timeout=240):
        try:
            got["log"] = real(tmp, DIAG + body, env, timeout)
        except AssertionError as exc:
            got["log"] = "CRASHED OR FAILED\n" + str(exc)[-12000:]
        return got["log"]

    monkeypatch.setattr(tpg, "run_script", run)
    try:
        tpg.test_bit_perfect_playback_controls(tmp_path)
    except AssertionError:
        pass
    pytest.fail("diagnosis (temporary test):\n" + "\n".join(
        line for line in got.get("log", "no log").splitlines() if "DIAG" in line or "Error" in line
        or "fatal" in line or "CRASHED" in line or "File " in line))
