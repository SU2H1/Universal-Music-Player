"""2.5 (docs/player-spec.md, "2.5" items 3 and 10) in the Tk player: every window
closes with the system's close button and with Esc, doing what its Cancel or Close
button does, and the Properties window's clipboard-watch note has an X that ends the
wait; on the Genres page a genre is dragged onto another to merge them (a click still
opens it, Esc or a drop beside the cards does nothing, several selected genres are
dragged together, the grid scrolls along near its edges).  The GUI tests run in a
subprocess, as test_player_gui.py's do (skipped without Tk or a display; locally:
xvfb-run -a python -m pytest)."""

import json
import os
import shutil

import pytest

from player_library import make_library
from test_player_gui import _gui_available, _has_miniaudio, run_script
from realhires import settings

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
pytestmark = [needs_ffmpeg, pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed"),
              pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")]


def _env(tmp_path, lib, **cfg_values):
    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    cfg.theme = "Light"
    cfg.analyse_moods = False  # not these tests' business (and it would hold the files open on Windows)
    for k, v in cfg_values.items():
        setattr(cfg, k, v)
    settings.save(cfg, str(tmp_path / "settings.json"))
    return dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
                REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
                REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
                REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_TABS=str(tmp_path / "tabs"),
                REALHIRES_AUDIO_BACKEND="null", NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost")


HELPERS = """
import tkinter as tk
import tkinter.ttk
from realhires import i18n, player_gui, player_pages, tagedit
from realhires.probe import probe
player_gui.messagebox.askyesno = lambda *a, **k: True  # confirmations say yes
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

def tag_job():  # the window of the rename or merge that runs (the player has none before the first)
    return getattr(app, "tag_job", None)

def genre_of(path):
    return probe(path).tags.get("genre")

def press(button):  # a PillButton or IconButton, as a click releases it
    button.event_generate("<ButtonRelease-1>", x=5, y=5)
    root.update()

def answer(name=None):  # answers the next name dialog once it is on the screen (None: as it is filled in)
    def go(tries=0):
        d = app.name_dialog
        if d is None:
            return root.after(50, lambda: go(tries))
        if not d.win.winfo_viewable() and tries < 40:
            return root.after(50, lambda: go(tries + 1))
        state["choices"] = list(d.entry.cget("values")) if isinstance(d.entry, tk.ttk.Combobox) else None
        state["initial"] = d.var.get()
        state["title"] = d.win.title()
        if name is not None:
            d.var.set(name)
        d.submit()
    root.after(50, go)

root = tk.Tk()
root.geometry("@GEOMETRY@")
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
opened = []
app.url_opener = opened.append      # never a real browser
clip = ["what was copied before"]
app.clipboard_reader = lambda: clip[0]
"""


@pytest.mark.parametrize("geometry", ["1280x800", "1024x700"])
def test_genres_are_dragged_onto_each_other_to_merge(tmp_path, geometry):
    """A genre card dragged onto another opens the Merge dialog with both chosen and the
    target's name filled in, and the songs' genre tags change on disk; a click still opens
    the genre; a drop beside the cards and Esc change nothing; several selected genres are
    dragged together; near the grid's edge the grid scrolls, and the wheel scrolls it."""
    lib = make_library(tmp_path, seconds=2, mp3=False)
    env = _env(tmp_path, lib)
    body = f"LIB = {json.dumps(lib)}\nS = LIB['songs']\n" + HELPERS.replace("@GEOMETRY@", geometry) + r"""
def card(name):  # the middle of a card's cover, in the canvas window's coordinates
    g = app.page("genres").grid_w
    x, y, _i = g.positions[next(c["key"] for c in g.albums if c["title"] == name)]
    return int(x + g.COVER / 2 - g.canvas.canvasx(0)), int(y + g.COVER / 2 - g.canvas.canvasy(0))

def index(name):
    return [c["title"] for c in app.page("genres").grid_w.albums].index(name)

def down(at, **kw):
    c = app.page("genres").grid_w.canvas
    c.event_generate("<ButtonPress-1>", x=at[0], y=at[1], **kw)
    root.update()

def move(a, b, steps=6):  # the pointer from a to b with the button held
    c = app.page("genres").grid_w.canvas
    for k in range(1, steps + 1):
        c.event_generate("<B1-Motion>", x=int(a[0] + (b[0] - a[0]) * k / steps), y=int(a[1] + (b[1] - a[1]) * k / steps))
        root.update()

def up(at):
    c = app.page("genres").grid_w.canvas
    c.event_generate("<ButtonRelease-1>", x=at[0], y=at[1])
    root.update()

def titles():
    return [c["title"] for c in app.page("genres").grid_w.albums]

def alpha_at(name):  # the alpha of a picture's middle pixel, read from the PNG Tk writes (rows of filter 0)
    import struct, zlib
    data = root.tk.call(name, "data", "-format", "png")
    i, idat, w, h, kind = 8, b"", 0, 0, 0
    while i < len(data):
        n, = struct.unpack(">I", data[i:i + 4])
        tag, body = data[i + 4:i + 8], data[i + 8:i + 8 + n]
        if tag == b"IHDR":
            w, h, _depth, kind = struct.unpack(">IIBB", body[:10])
        elif tag == b"IDAT":
            idat += body
        i += 12 + n
    if kind != 6:
        return 255
    raw = zlib.decompress(idat)
    row = raw[(h // 2) * (w * 4 + 1):(h // 2 + 1) * (w * 4 + 1)]
    assert row[0] == 0, "Tk writes no row filters"
    return row[1 + (w // 2) * 4 + 3]

ALL = {t: genre_of(p) for t, p in S.items()}

def loaded():
    app.engine.pause()
    app.show_page("genres")
    root.update()
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag
    assert titles() == ["Ambient", "Electronic", "Indie Pop", "Jazz"], titles()
    # the hint, under the existing one
    lines = page.sub.cget("text").split("\n")
    assert lines[-1] == "Drag a genre onto another to merge them." and "merge or rename them" in lines[0], lines
    assert page.sub.winfo_reqwidth() <= page.sub.master.winfo_width(), "the hint fits the page"
    # only genres can be dragged
    assert d is not None and app.page("artists").drag is None and app.page("years").drag is None
    wait(lambda: all(d._picture(a) is not None for a in g.albums), clicks_and_drags, what="the covers")

def clicks_and_drags():
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag

    # a click (press and release in place) still opens the genre, when the button is let go
    down(card("Jazz"))
    assert app.page_name == "genres"
    up(card("Jazz"))
    assert app.page_name == "group" and app.page("group").name == "Jazz"
    app.show_page("genres")
    root.update()
    # so does a press that moves less than 5 pixels
    a = card("Jazz")
    down(a)
    move(a, (a[0] + 3, a[1] + 2), steps=2)
    assert not d.dragging and not c.find_withtag("dragghost")
    up((a[0] + 3, a[1] + 2))
    assert app.page_name == "group" and app.page("group").name == "Jazz"
    app.show_page("genres")
    root.update()

    # 5 pixels make it a drag: the cover follows the pointer in a ring; over no card nothing is marked
    down(a)
    move(a, (a[0] + 6, a[1] + 3), steps=2)
    assert d.dragging and d.items == [index("Jazz")] and d.target is None
    ghost = c.bbox("dragghost")
    assert ghost is not None and not c.find_withtag("dragtarget") and not c.find_withtag("dragcount")
    gw = ghost[2] - ghost[0]
    assert 0.78 * g.COVER <= gw <= 0.86 * g.COVER, (gw, "the ghost is the cover at 80 %")
    gx, gy = (ghost[0] + ghost[2]) / 2 - c.canvasx(0), (ghost[1] + ghost[3]) / 2 - c.canvasy(0)
    assert abs(gx - (a[0] + 6)) <= 2 and abs(gy - (a[1] + 3)) <= 2, "under the pointer"
    # "a slightly transparent copy": Tk 8.6 blends the picture's partly transparent pixels
    pic = [c.itemcget(i, "image") for i in c.find_withtag("dragghost") if c.type(i) == "image"]
    assert pic and 150 <= alpha_at(pic[0]) <= 220, ("the ghost is translucent", pic)
    assert str(c.cget("cursor")) == "fleur"
    # over another card: that card is marked (a ring, its cover about 6 % larger)
    b = card("Electronic")
    move((a[0] + 6, a[1] + 3), b)
    assert d.target == index("Electronic")
    t = c.bbox("dragtarget")
    x, y, _ = g.positions[g.albums[index("Electronic")]["key"]]
    assert t[0] < x and t[1] < y and t[2] > x + g.COVER and t[3] > y + g.COVER, (t, x, y)
    big = [c.itemcget(i, "image") for i in c.find_withtag("dragtarget") if c.type(i) == "image"]
    assert big and 1.05 * g.COVER <= root.tk.call("image", "width", big[0]) <= 1.07 * g.COVER, big
    ring = [i for i in c.find_withtag("dragtarget") if c.type(i) == "polygon"]
    assert ring and c.itemcget(ring[-1], "outline").lower() == app.theme.c("accent").lower()
    # over itself: nothing is marked
    move(b, a)
    assert d.target is None and not c.find_withtag("dragtarget")
    # dropped beside the cards (at the grid's right edge): nothing happens
    corner = (c.winfo_width() - 8, c.winfo_height() // 2)
    move(a, corner)
    assert d.dragging and d.target is None
    up(corner)
    assert not d.dragging and not c.find_withtag("dragghost") and str(c.cget("cursor")) == ""
    assert app.name_dialog is None and tag_job() is None and app.page_name == "genres"
    assert titles() == ["Ambient", "Electronic", "Indie Pop", "Jazz"]

    # Esc during a drag ends it; letting go over a card then does nothing
    c.yview_moveto(0)
    g._draw_visible()
    a, b = card("Jazz"), card("Electronic")
    down(a)
    move(a, b)
    assert d.dragging and d.target == index("Electronic")
    root.focus_force()
    root.update()
    root.event_generate("<Escape>")
    root.update()
    assert not d.dragging and not c.find_withtag("dragghost") and not c.find_withtag("dragtarget")
    up(b)
    assert app.name_dialog is None and tag_job() is None and app.page_name == "genres"
    # and Esc without a drag still leaves select mode
    press(page.select_b)
    assert g.select_mode
    root.event_generate("<Escape>")
    root.update()
    assert not g.select_mode
    scrolling()

def scrolling():
    # a window so low that the cards do not fit: near the bottom edge the grid scrolls along,
    # near the top edge back; the wheel scrolls it during a drag, and the ghost stays under the pointer
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag
    state["geometry"], state["height"] = root.geometry().split("+")[0], c.winfo_height()
    root.geometry("900x460")
    def low():
        root.update()
        return 150 <= c.winfo_height() < state["height"] and c.yview() != (0.0, 1.0)
    wait(low, scrolling2, what="a low window")

def scrolling2():
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag
    c.yview_moveto(0)
    g._draw_visible()
    root.update()
    a = card("Ambient")
    a = (a[0], min(a[1], c.winfo_height() - 60))
    down(a)
    edge = (a[0] + 30, c.winfo_height() - 10)
    move(a, edge)
    assert d.dragging
    state["edge"] = edge
    wait(lambda: c.canvasy(0) > 20, scrolled_down, what="the grid to scroll along near its bottom edge")

def scrolled_down():
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag
    edge = state["edge"]
    ghost = c.bbox("dragghost")
    assert abs((ghost[1] + ghost[3]) / 2 - c.canvasy(edge[1])) <= 3, "the ghost follows while the grid scrolls"
    # away from the edge the scrolling stops
    mid = (edge[0], c.winfo_height() // 2)
    move(edge, mid, steps=2)
    top = c.canvasy(0)
    root.after(200, lambda: wheel(top, mid))

def wheel(top, mid):
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag
    assert c.canvasy(0) == top, "no scrolling away from the edges"
    # the wheel still scrolls the grid during the drag
    c.yview_moveto(0.0)
    g._draw_visible()
    root.update()
    if root.tk.call("tk", "windowingsystem") == "x11":
        c.event_generate("<Button-5>", x=mid[0], y=mid[1])
    else:
        c.event_generate("<MouseWheel>", x=mid[0], y=mid[1], delta=-120)
    root.update()
    root.update_idletasks()
    assert c.canvasy(0) > 0 and d.dragging, "the wheel scrolls during a drag"
    state["mid"] = mid
    wait(lambda: abs((c.bbox("dragghost")[1] + c.bbox("dragghost")[3]) / 2 - c.canvasy(mid[1])) <= 3, near_top,
         what="the ghost under the pointer after the wheel")

def near_top():
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag
    mid = state["mid"]
    c.yview_moveto(1.0)
    g._draw_visible()
    root.update()
    top = (mid[0], 8)
    move(mid, top, steps=3)
    state["top"] = top
    wait(lambda: c.canvasy(0) == 0, scrolled_up, what="the grid to scroll back near its top edge")

def scrolled_up():
    page = app.page("genres")
    c, d = page.grid_w.canvas, page.drag
    corner = (c.winfo_width() - 8, c.winfo_height() // 2)
    move(state["top"], corner, steps=2)
    up(corner)  # beside the cards: nothing
    assert not d.dragging and app.name_dialog is None and tag_job() is None
    assert {t: genre_of(p) for t, p in S.items()} == ALL, "nothing was changed so far"
    root.geometry(state["geometry"])
    def back():
        root.update()
        return c.winfo_height() == state["height"]
    wait(back, merge_two, what="the window's size again")

def merge_two():
    # Indie Pop (3 songs) dropped onto Electronic (2 songs): the Merge dialog with both chosen,
    # the biggest first as always, and the target's name filled in
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag
    c.yview_moveto(0)
    g._draw_visible()
    root.update()
    a, b = card("Indie Pop"), card("Electronic")
    down(a)
    move(a, b)
    assert d.items == [index("Indie Pop")] and d.target == index("Electronic")
    answer()
    up(b)
    wait(lambda: tag_job() is not None, merging_two, what="the merge to start")

def merging_two():
    job = tag_job()
    assert state["title"] == "Merge 2 genres" and state["choices"] == ["Indie Pop", "Electronic"], state
    assert state["initial"] == "Electronic", state
    page = app.page("genres")
    assert not page.drag.dragging and not page.grid_w.canvas.find_withtag("dragghost")
    state["job"] = job
    wait(lambda: job.done and not app.library_busy(), merged_two, what="genres merged")

def merged_two():
    job = state["job"]
    assert all(o.ok for o in job.outcomes) and len(job.outcomes) == 3, job.outcomes  # only the files that change
    for t in ("Umbrella Weather", "Taxi Lights", "Last Train Home", "Carrier Wave", "Low Pass"):
        assert genre_of(S[t]) == "Electronic", (t, genre_of(S[t]))
    assert genre_of(S["Blue Kettle"]) == "Jazz" and genre_of(S["First Light"]) == "Ambient"
    job.close()
    assert titles() == ["Ambient", "Electronic", "Jazz"], titles()
    # several selected genres (Ctrl-click; Cmd-click on macOS) are dragged together, with a count
    page = app.page("genres")
    g, c, d = page.grid_w, page.grid_w.canvas, page.drag
    mod = 0x8 if sys.platform == "darwin" else 0x4
    for name in ("Ambient", "Jazz"):
        at = card(name)
        c.event_generate("<Button-1>", x=at[0], y=at[1], state=mod)
        c.event_generate("<ButtonRelease-1>", x=at[0], y=at[1], state=mod)
        root.update()
    assert [x["title"] for x in g.selected_items()] == ["Ambient", "Jazz"] and app.page_name == "genres"
    # the title row's grey lines wrap beside "2 selected" and its buttons, which keep their room
    root.update()
    cl = page.count_l
    assert cl.cget("text") == "2 selected" and cl.winfo_width() >= cl.winfo_reqwidth(), (cl.winfo_width(), cl.winfo_reqwidth())
    assert page.sub.winfo_rootx() + page.sub.winfo_width() <= cl.winfo_rootx(), "the lines end before the buttons"
    a, b = card("Jazz"), card("Electronic")
    down(a)
    move(a, b)
    assert sorted(d.items) == [index("Ambient"), index("Jazz")] and d.target == index("Electronic")
    count = c.find_withtag("dragcount")
    assert count and c.itemcget(count[0], "text") == "2"
    # a selected card is not a target for the others
    move(b, card("Ambient"))
    assert d.target is None
    move(card("Ambient"), b)
    answer()
    up(b)
    wait(lambda: tag_job() is not None and tag_job() is not job, merging_three, what="the second merge")

def merging_three():
    job = tag_job()
    assert state["title"] == "Merge 3 genres" and state["initial"] == "Electronic", state
    assert state["choices"] == ["Electronic", "Ambient", "Jazz"], state
    page = app.page("genres")
    assert not page.grid_w.selected and not page.grid_w.select_mode  # done with the selection
    state["job"] = job
    wait(lambda: job.done and not app.library_busy(), merged_three, what="three genres merged")

def merged_three():
    job = state["job"]
    assert all(o.ok for o in job.outcomes) and len(job.outcomes) == 6, job.outcomes
    assert {genre_of(p) for p in S.values()} == {"Electronic"}
    job.close()
    assert titles() == ["Electronic"]
    page = app.page("genres")
    assert "Drag a genre" not in page.sub.cget("text"), "one genre: nothing to drag it onto"
    # in select mode a click (let go in place) selects, and a selected card can be dragged
    press(page.select_b)
    at = card("Electronic")
    down(at)
    up(at)
    assert [x["title"] for x in page.grid_w.selected_items()] == ["Electronic"] and app.page_name == "genres"
    down(at)
    move(at, (at[0] + 40, at[1] + 10))
    assert page.drag.dragging
    up((at[0] + 40, at[1] + 10))  # onto itself: nothing
    assert app.name_dialog is None and [x["title"] for x in page.grid_w.selected_items()] == ["Electronic"]
    press(page.done_b)
    # the right-click menu is as before
    m = player_pages.group_menu(app, "genres", "Electronic")
    labels = [m.entrycget(i, "label") for i in range(m.index("end") + 1) if m.type(i) != "separator"]
    assert "Merge into…" in labels and "Play" in labels, labels
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == len(S) and not app.library_busy(), loaded, what="library")
root.mainloop()
"""
    run_script(tmp_path, body, env)


def test_windows_close_with_the_close_button_and_esc(tmp_path):
    """Properties, the MusicBrainz window and the player's other windows close with the
    system's close button (WM_DELETE_WINDOW) and with Esc, doing what Cancel or Close
    does; Properties' clipboard-watch note has an X that ends the wait at once."""
    from fake_musicbrainz import FakeMusicBrainz
    from realhires import musicbrainz

    lib = make_library(tmp_path, seconds=2, mp3=False)
    fake = FakeMusicBrainz()  # the MusicBrainz windows search at once: never musicbrainz.org
    try:
        env = _env(tmp_path, lib, musicbrainz_server=fake.url)
        env[musicbrainz.INTERVAL_ENV] = "0"
        body = f"LIB = {json.dumps(lib)}\nS = LIB['songs']\n" + HELPERS.replace("@GEOMETRY@", "1024x700") + r"""
def system_close(win):  # what the window manager's close button does
    win.tk.eval(win.protocol("WM_DELETE_WINDOW"))
    root.update()

def has_focus(win):
    try:
        f = win.focus_get()
    except (KeyError, tk.TclError):  # (a menu has it)
        return False
    return f is not None and (str(f) == str(win) or str(f).startswith(str(win) + "."))

def escape(win):
    # Tk sends a key to the window with the keyboard focus; on the Windows runner focus_force()
    # moved it from Properties to the window above only a moment later, and the Esc went to
    # Properties: wait until the window really has it (up to 3 s)
    win.focus_force()
    end = time.monotonic() + 3.0
    while not has_focus(win) and time.monotonic() < end:
        win.update()
        time.sleep(0.02)
    win.event_generate("<Escape>")
    root.update()

def gone(win):
    try:
        return not win.winfo_exists()
    except tk.TclError:
        return True

def both(open_window, win_of, closed):
    # the window closes with the system's close button, and (opened again) with Esc
    for close in (system_close, escape):
        w = open_window()
        root.update()
        win = win_of(w)
        assert win.winfo_exists() and win.protocol("WM_DELETE_WINDOW"), "the close button is handled"
        close(win)
        assert gone(win) and closed(), (open_window, close.__name__)

def loaded():
    app.engine.pause()
    taxi = next(t for t in app.tracks if t.title == "Taxi Lights")
    state["taxi"] = taxi
    w = app.edit_info([taxi])
    state["w"] = w
    wait(lambda: w.ready, properties, what="the tags")

def properties():
    w, taxi = state["w"], state["taxi"]
    # the note of the clipboard watch has a small X that ends the wait at once
    assert not w.watch_x.winfo_ismapped()
    w.search_bs["composer"].command()
    root.update()
    assert w.watch is not None and w.watch_note.cget("text") == w.WATCHING
    assert w.watch_x.winfo_ismapped() and w.watch_x.icon == "close"
    assert w.watch_x.winfo_x() >= w.watch_note.winfo_x() + w.watch_note.winfo_width(), "after the note"
    assert w.watch_x.winfo_rootx() + w.watch_x.winfo_width() <= w.win.winfo_rootx() + w.win.winfo_width()
    assert i18n.tr(w.STOP_WATCHING) == "Stop waiting for a copied answer"
    press(w.watch_x)
    assert w.watch is None and w._watch_job is None and w.watch_note.cget("text") == ""
    assert not w.watch_x.winfo_ismapped(), "the X goes with the note"
    clip[0] = "Someone Else"
    assert w.watch_step() is None and w.vars["composer"].get() == "Mika Rowe", "nothing is filled in any more"
    # a copied answer removes the X too
    w.search_bs["composer"].command()
    clip[0] = "Another One"
    assert w.watch_step() == "composer" and w.watch_note.cget("text") == w.FILLED
    root.update()
    assert not w.watch_x.winfo_ismapped()
    # the system's close button is Cancel: the watch ends, nothing is saved
    w.search_bs["genre"].command()
    assert w.watch is not None
    w.vars["title"].set("Never Saved")
    system_close(w.win)
    assert gone(w.win) and app.edit_window is None and w.watch is None and w._watch_job is None
    assert probe(S["Taxi Lights"]).tags["title"] == "Taxi Lights"
    # Esc is Cancel too
    w = app.edit_info([taxi])
    root.update()
    w.search("composer")
    escape(w.win)
    assert gone(w.win) and app.edit_window is None and w.watch is None
    # while a save runs neither closes the window (as Cancel then)
    w = app.edit_info([taxi])
    state["w"] = w
    wait(lambda: w.ready, saving, what="the tags again")

def saving():
    w = state["w"]
    w.saving = True
    system_close(w.win)
    escape(w.win)
    assert not gone(w.win) and app.edit_window is w
    w.saving = False
    system_close(w.win)
    assert gone(w.win)
    # Acquire Metadata… over Properties: the MusicBrainz window's close button and Esc are
    # Cancel (a lookup that runs is stopped); Properties stays
    w = app.edit_info([state["taxi"]])
    for close in (system_close, escape):
        mb = w.acquire()
        root.update()
        assert app.mb_window is mb and not mb.stop.is_set()
        close(mb.win)
        assert gone(mb.win) and app.mb_window is None and mb.stop.is_set(), (close.__name__, has_focus(mb.win) if not gone(mb.win) else None)
        assert app.edit_window is w and not gone(w.win)
    mb = w.acquire()
    mb.saving = True
    system_close(mb.win)
    escape(mb.win)
    assert not gone(mb.win), "not while a save runs"
    mb.saving = False
    escape(mb.win)
    assert gone(mb.win)
    w.cancel()
    others()

def others():
    taxi = state["taxi"]
    both(app.open_eq, lambda _: app.eq_window.win, lambda: True)
    both(app.open_info, lambda _: app.info_window.win, lambda: True)
    both(lambda: app.open_cover_window(taxi.path), lambda w: w.win, lambda: app.cover_window is None)
    both(app.new_tab, lambda w: w.win, lambda: app.tab_window is None and not app.tabs)
    both(lambda: app.open_cover_search(taxi.path), lambda w: w.win, lambda: app.cover_search is None)
    # Tag Tools and All Tags (2.5, 11d)
    from realhires import player_tagtools
    both(lambda: app.tag_tools([taxi]), lambda w: w.win, lambda: getattr(app, "tagtools_window", None) is None)
    both(lambda: player_tagtools.open_all_tags(app, taxi), lambda w: w.win,
         lambda: getattr(app, "alltags_window", None) is None)
    both(app.customize_layout, lambda w: w.win, lambda: app.layout_window is None)  # 2.5, 11e
    both(app.show_log, lambda w: w.win, lambda: app.log_window is None)  # 2.6, 12: Show Log…
    if app.cover_window is not None:
        app.cover_window.close()
    # the name dialog (it waits for its answer): both are Cancel
    from realhires.player_windows import ask_name
    for close in (system_close, escape):
        def go(tries=0):
            d = app.name_dialog
            if d is None or (not d.win.winfo_viewable() and tries < 40):
                return root.after(50, lambda: go(tries + 1))
            close(d.win)
        root.after(50, go)
        assert ask_name(app, "New Playlist", "Name", "Evening") is None and app.name_dialog is None
    # the window that renames a genre: once its files are written, both close it
    job = player_pages.rename_group(app, "genres", "Jazz", "Bop", True)
    state["job"] = job
    system_close(job.win)  # (it may still be writing: then it stays)
    wait(lambda: job.done and not app.library_busy(), renamed, what="the genre renamed")

def renamed():
    job = state["job"]
    assert not gone(job.win), "it stays to show the outcome"
    system_close(job.win)
    assert gone(job.win) and genre_of(S["Blue Kettle"]) == "Bop"
    job = player_pages.rename_group(app, "genres", "Bop", "Jazz", True)
    state["job"] = job
    wait(lambda: job.done and not app.library_busy(), renamed_back, what="the genre renamed back")

def renamed_back():
    job = state["job"]
    escape(job.win)
    assert gone(job.win) and genre_of(S["Blue Kettle"]) == "Jazz"
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == len(S) and not app.library_busy(), loaded, what="library")
root.mainloop()
"""
        run_script(tmp_path, body, env)
    finally:
        fake.close()


def test_a_destroyed_widgets_timers_are_cancelled_with_it():
    """A timer of a widget that is destroyed before it fires is cancelled (2.5,
    player_theme.guard_timers()): otherwise Tcl keeps it, and when it fires its name may
    belong to a new callback by then (Tkinter reuses ids), which the Windows runner saw
    call a new Slider's handler with no event."""
    if not _gui_available():
        pytest.skip("needs Tk and a display")
    import tkinter as tk
    from realhires.player_theme import guard_timers

    guard_timers()
    root = tk.Tk()
    try:
        win = tk.Toplevel(root)
        label = tk.Label(win)
        fired = []
        ids = [win.after(60_000, lambda: fired.append("window")), label.after(60_000, lambda: fired.append("label")),
               win.after_idle(lambda: fired.append("idle"))]
        keep = root.after(60_000, lambda: fired.append("root"))
        pending = set(root.tk.splitlist(root.tk.call("after", "info")))
        assert set(ids) <= pending and keep in pending
        win.destroy()
        pending = set(root.tk.splitlist(root.tk.call("after", "info")))
        assert not set(ids) & pending, "the destroyed window's timers are cancelled"
        assert keep in pending, "other timers stay"
        root.update()
        assert fired == []
        # a timer cancelled the usual way, and one that has fired, still work as before
        n = root.after(10, lambda: fired.append("fired"))
        root.after_cancel(root.after(60_000, lambda: fired.append("cancelled")))
        while n in root.tk.splitlist(root.tk.call("after", "info")):
            root.update()
        assert fired == ["fired"]
    finally:
        root.destroy()
