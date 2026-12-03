"""The 2.6 to-do item 1w in the Tk player, headless (docs/player-spec.md, "1w. Hiding the
pointer on Now Playing when the mouse rests"): on Now Playing, in every layout (the two
halves, Lyrics only, the lyrics hidden, Up Next, Details, an instrumental song and one
without lyrics), the pointer is hidden once it has rested for 3 seconds over the window,
and a movement, a click, a scroll or a key (also Space, whose binding ends the event)
shows it again at once, each widget with its own cursor back (the cover keeps its hand).
It is never hidden on another page, while a menu, another window or a tooltip is open,
or while a mouse button is held.  Most waits run on a fake clock (`PointerHider.clock`);
the last one is real.  The Rust app's test is
`player::tests::pointer_26_hidden_on_now_playing_when_the_mouse_rests`."""

import json
import os
import shutil

import pytest

from player_library import make_library
from test_player_gui import _gui_available, _has_miniaudio, run_script

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")


@needs_ffmpeg
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
def test_pointer_hides_on_now_playing_when_the_mouse_rests(tmp_path):
    lib = make_library(tmp_path, seconds=3, mp3=False)
    midnight = lib["songs"]["Midnight Sun"]
    with open(os.path.splitext(midnight)[0] + ".lrc", "w", encoding="utf-8") as f:
        f.write("[au: instrumental]\n")
    from realhires import settings

    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    settings.save(cfg, str(tmp_path / "settings.json"))
    env = dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
               REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
               REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
               REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_TABS=str(tmp_path / "tabs"),
               REALHIRES_AUDIO_BACKEND="null", REALHIRES_NO_ANIMATION="1")
    body = f"""
LIB = {json.dumps(lib)}
S = LIB["songs"]
import tkinter as tk
from realhires import player_gui, player_pointer, player_theme
from realhires.player_pointer import WAKE_TAG
root = tk.Tk()
root.geometry("1024x768+0+0")  # the CI runners' screens
def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
X11 = root.tk.call("tk", "windowingsystem") == "x11"
NOW = [1000.0]
hider = app.pointer

def wait(cond, then, timeout=60.0, what="", start=None):
    start = start or time.monotonic()
    if cond():
        return root.after(50, then)
    assert time.monotonic() - start < timeout, "timed out: " + what
    root.after(100, lambda: wait(cond, then, timeout, what, start))

def settle(n=3):
    for _ in range(n):
        root.update()

def hidden():
    return hider.hidden

def check_hidden(where):
    assert hider.hidden, (where, "hidden")
    assert str(root.cget("cursor")) == "none", (where, root.cget("cursor"))
    assert WAKE_TAG in root.bindtags(), where

def check_shown(where):
    assert not hider.hidden, (where, "shown")
    assert str(root.cget("cursor")) == "", (where, root.cget("cursor"))
    assert WAKE_TAG not in root.bindtags() and not hider.saved and not hider.tagged, where

def advance(seconds):
    NOW[0] += seconds
    hider.tick()
    settle(1)

def move(widget=None, dx=0):
    # the pointer really moves (the X server sends the motion), to the middle of `widget`
    w = widget or root
    x = w.winfo_rootx() - root.winfo_rootx() + w.winfo_width() // 2 + dx
    y = w.winfo_rooty() - root.winfo_rooty() + w.winfo_height() // 2
    root.event_generate("<Motion>", warp=True, x=x, y=y)
    settle()
    time.sleep(0.05)
    settle()

def rests_and_hides(where):
    # not before the 3-second mark, at it
    advance(2.9)
    assert not hidden(), (where, "before 3 s")
    advance(0.2)
    check_hidden(where)

def play(title, song):
    album = next(a for a in app.albums if a["title"] == title)
    tracks = album["tracks"]
    app.play_list(tracks, [t.path for t in tracks].index(S[song]), title)
    app.engine.pause()  # the 3-second songs must not end during the checks
    settle()

def cover_box(np):
    c = next(l for l in np.links if l[0] == "cover")
    return c[1], c[2], c[3], c[4]

def loaded():
    hider.clock = lambda: NOW[0]
    hider.last_input = NOW[0]
    np = app.page("nowplaying")
    play("Northern Lights", "Glacier Song")
    app.show_page("nowplaying")
    settle()
    assert np.mode() == "halves", np.mode()

    # the pointer rests on the cover, which is a link: its hand comes back with the pointer
    x0, y0, x1, y1 = cover_box(np)
    def on_cover(dx=0):
        cx, cy = (x0 + x1) // 2 + dx, (y0 + y1) // 2
        root.event_generate("<Motion>", warp=True, x=np.art.winfo_rootx() - root.winfo_rootx() + cx,
                            y=np.art.winfo_rooty() - root.winfo_rooty() + cy)
        np.art.event_generate("<Motion>", x=cx, y=cy)  # (where the system's pointer did not follow)
        settle()
        time.sleep(0.05)
        settle()
    on_cover()
    assert str(np.art.cget("cursor")) == "hand2", np.art.cget("cursor")
    if not hider.over_window():
        # (a system that does not let a program move the pointer: the rest is checked without it;
        # Linux, under xvfb, checks it)
        print("the pointer could not be moved over the window:", root.winfo_pointerxy())
        hider.over_window = lambda: True
    hand = str(np.wide_btn.cget("cursor"))
    assert hand == "hand2", hand
    rests_and_hides("halves, on the cover")
    assert str(np.art.cget("cursor")) == "none" and str(np.wide_btn.cget("cursor")) == "none"
    advance(5)
    check_hidden("still resting")
    on_cover(2)
    check_shown("a movement")
    assert str(np.art.cget("cursor")) == "hand2" and str(np.wide_btn.cget("cursor")) == hand, "their own cursors back"

    # a click shows it
    rests_and_hides("before a click")
    np.head.event_generate("<ButtonPress-1>", x=4, y=4)
    check_shown("a press")
    np.head.event_generate("<ButtonRelease-1>", x=4, y=4)
    settle()
    # a key shows it, also Space, whose binding of the window ends the event with "break", and
    # a scroll (Tk gives key and wheel events to the window with the keyboard focus, which the
    # macOS runner's window may not get)
    root.focus_force()
    settle()
    if root.focus_get() is not None:
        rests_and_hides("before Space")
        playing = app.engine.playing
        root.event_generate("<KeyPress-space>")
        settle()
        check_shown("Space")
        assert app.engine.playing != playing, "Space did its own work too"
        app.engine.pause()
        settle()
        rests_and_hides("before a scroll")
        np.head.event_generate("<MouseWheel>", delta=-120, x=4, y=4)
        settle()
        check_shown("a scroll")
    else:
        print("no keyboard focus: Space and the wheel not checked")
    if X11:
        rests_and_hides("before a wheel step on X11")
        np.head.event_generate("<Button-5>", x=4, y=4)
        np.head.event_generate("<ButtonRelease-5>", x=4, y=4)
        settle()
        check_shown("a wheel step on X11")

    # every layout of Now Playing
    move(np.art)
    def layouts():
        app.toggle_lyrics_wide()  # Lyrics only
        settle()
        yield "wide"
        app.toggle_lyrics_wide()
        np.switch.choose("lyrics")  # Lyrics chosen again: the lyrics hidden, the cover centred (1j)
        settle()
        yield "centred"
        np.switch.choose("lyrics")
        app.set_np_tab("upnext")
        settle()
        yield "halves"  # Up Next
        app.set_np_tab("details")
        settle()
        yield "halves"  # Details
        app.set_np_tab("lyrics")
        play("Northern Lights", "Midnight Sun")
        yield "instrumental"
        play("Northern Lights", "First Light")
        yield "nolyrics"
    for mode in layouts():
        assert np.mode() == mode, (np.mode(), mode)
        move(np.art, dx=int(NOW[0]) % 7)
        check_shown(mode)
        rests_and_hides(mode + " " + app.np_tab)
        move(np.art, dx=3)
        check_shown(mode)
    play("Northern Lights", "Glacier Song")

    # never on another page; leaving Now Playing shows it at once
    rests_and_hides("before leaving")
    app.show_page("songs")
    check_shown("another page")
    advance(10)
    assert not hidden(), "never hidden on another page"
    app.show_page("nowplaying")
    settle()
    move(np.art)

    # never while a mouse button is held (a drag)
    np.head.event_generate("<ButtonPress-1>", x=4, y=4)
    advance(10)
    assert not hidden(), "a button held"
    np.head.event_generate("<ButtonRelease-1>", x=4, y=4)
    settle()
    rests_and_hides("after the release")
    move(np.art, dx=2)

    # never while another window of the app is open; one opening shows it
    app.open_info()
    settle()
    advance(10)
    assert not hidden(), "Playback info open"
    app.info_window.close()
    settle()
    move(np.art)
    rests_and_hides("after Playback info")
    app.open_eq()
    settle()
    advance(0.1)
    check_shown("the Equalizer opened while hidden")
    app.eq_window.close()
    settle()
    move(np.art, dx=1)

    # never while a tooltip is open (Lyrics only's)
    assert np.mode() == "halves" and app.np_tab == "lyrics" and np.wide_btn.winfo_ismapped()
    def tip_open():
        return any(isinstance(c, tk.Toplevel) and c.winfo_ismapped() for c in np.wide_btn.winfo_children())
    move(np.wide_btn)
    tip = None
    if root.winfo_containing(*root.winfo_pointerxy()) is not np.wide_btn:
        # the system's pointer did not follow: a tooltip of the same kind, shown by hand
        tip = player_theme.Tooltip(np.wide_btn, app.theme, lambda: "Lyrics only")
        tip._show()
    end = time.monotonic() + 3
    while not tip_open():
        assert time.monotonic() < end, "the tooltip"
        settle(1)
        time.sleep(0.05)
    advance(10)
    assert not hidden(), "a tooltip open"
    move(np.art)
    if tip is not None:
        tip._hide()
    settle()
    assert not tip_open()
    rests_and_hides("the tooltip closed")
    move(np.art, dx=2)

    # never while a menu is open (posted only on X11: tk_popup waits for the menu elsewhere)
    if X11:
        m = np.cover_menu()
        seen = []
        m.configure(postcommand=lambda: seen.append(player_pointer.menu_open()))
        m.tk_popup(np.art.winfo_rootx() + 20, np.art.winfo_rooty() + 20)
        settle()
        assert seen == [True], ("tk_popup is counted while it runs", seen)
        advance(10)
        assert not hidden(), "a menu open"
        m.unpost()
        g = root.grab_current()
        if g is not None:
            g.grab_release()
        settle()
        assert not player_pointer.menu_open()
        advance(3.1)
        check_hidden("the menu closed")
        move(np.art, dx=1)

    # the real wait, with the player's own timer
    hider.clock = time.monotonic
    move(np.art)
    start = time.monotonic()
    while time.monotonic() - start < 2.4:
        settle(1)
        time.sleep(0.02)
    assert not hidden(), "before 3 s"
    while not hidden():
        assert time.monotonic() - start < 4.5, ("hidden by 3 s", hider.allowed(), hider.over_window(), hider.held,
                                                app.page_name, player_pointer.menu_open(),
                                                str(root.tk.call("grab", "current")),
                                                str(root.tk.call("wm", "stackorder", ".")))
        settle(1)
        time.sleep(0.02)
    print("hidden after", round(time.monotonic() - start, 2), "s")
    move(np.art, dx=2)
    check_shown("moved")
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == {len(lib["songs"])} and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    log = run_script(tmp_path, body, env, timeout=180)
    print(next(line for line in log.splitlines() if line.startswith("hidden after")))
