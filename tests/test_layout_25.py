"""2.5 (docs/player-spec.md, item 11e): a layout of your own.  The core (realhires/layout.py:
cleaning, the merge rule, the changes, the start page, layout files) is checked here and
against the Rust vectors; the Tk player runs in subprocesses, as test_player_gui.py's do
(skipped without Tk or a display; locally: xvfb-run -a python -m pytest): every choice is
applied to the running window at once and kept across a restart (the sidebar on the right
and wider, the playback bar at the bottom, compact rows, the cover on the right, the start
page), the Customize Layout window's lists, export and import, and entries the layout does
not know shown after the known ones."""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

from player_library import make_library
from test_player_gui import _gui_available, _has_miniaudio, run_script
from realhires import layout as L
from realhires import playerstate, settings

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
ROOT = Path(__file__).resolve().parents[1]
VECTORS = ROOT / "rust" / "crates" / "core" / "tests" / "python_layout.json"


# ------------------------------------------------------------------- the core ---
def test_a_messy_layout_is_cleaned_and_the_default_is_filled_in():
    assert L.clean_layout(None) == L.default_layout() == {
        "sidebar_order": [], "sidebar_hidden": [], "sidebar_side": "left", "sidebar_width": 220, "bar": "top",
        "library_order": [], "library_hidden": [], "cover": "left", "rows": "comfortable", "start": "library"}
    got = L.clean_layout({"sidebar_order": ["stats", "stats", "nonsense", "playlist:p1", "quality", 7],
                          "sidebar_hidden": ["library", "settings", "quality", "moods"],
                          "sidebar_side": "right", "sidebar_width": 999, "bar": "middle", "rows": "compact",
                          "library_order": ["head:library", "tab:Jazz", "stats"], "start": "settings", "extra": 1})
    assert got["sidebar_order"] == ["stats", "playlist:p1"]  # Quality Check is in the foot, not the list
    assert got["sidebar_hidden"] == ["moods", "quality"]  # Library and Settings always stay
    assert (got["sidebar_side"], got["sidebar_width"], got["bar"], got["rows"]) == ("right", 360, "top", "compact")
    assert got["library_order"] == ["tab:Jazz", "stats"] and got["start"] == "library" and "extra" not in got
    assert [L.clean_width(v) for v in (252.5, 253.5, True, "300", float("nan"), 10, 300)] == \
        [252, 254, 220, 220, 220, 180, 300]


def test_entries_the_layout_does_not_know_come_after_the_known_ones():
    old = L.sidebar_entries(["a", "b"], ["Jazz"])
    lay = L.move(L.default_layout(), "sidebar", old, "stats", -100)  # Your Stats to the top
    lay = L.set_shown(lay, "sidebar", "moods", False)
    assert lay["sidebar_order"] == ["stats"] + [k for k in old if k != "stats"]
    # a new version's entry would be unknown too; here: a new playlist and a new tab
    new = L.sidebar_entries(["a", "b", "c"], ["Jazz", "Rock"])
    shown = L.shown_sidebar(lay, new)
    assert shown[0] == "stats" and "moods" not in shown
    assert shown[shown.index("playlist:b") + 1] == "playlist:c"
    assert shown[shown.index("tab:Jazz") + 1] == "tab:Rock"
    # entries that are gone are left out, nothing else moves
    assert L.shown_sidebar(lay, L.sidebar_entries(["b"], [])) == [k for k in shown
                                                                   if k not in ("playlist:a", "playlist:c",
                                                                                "tab:Jazz", "tab:Rock")]
    # a heading with nothing shown under it is left out
    lay = L.set_shown(L.set_shown(L.default_layout(), "sidebar", "new_tab", False), "sidebar", "tab:Jazz", False)
    assert "head:tabs" not in L.shown_sidebar(lay, old) and "head:history" in L.shown_sidebar(lay, old)
    assert L.shown_foot(L.set_shown(lay, "sidebar", "quality", False)) == ["settings"]
    assert L.shown_foot(L.set_shown(lay, "sidebar", "settings", False)) == ["quality", "settings"]


def test_the_start_page_falls_back_to_the_library():
    av = L.sidebar_entries(["p1"], ["Jazz"])
    assert L.start_page(L.default_layout(), "genres", av) == "library"
    last = L.set_value(L.default_layout(), "start", "last")
    assert L.start_page(last, "genres", av) == "genres"
    assert L.start_page(last, "playlist:gone", av) == "library"  # the playlist was deleted
    assert L.start_page(last, "", av) == "library"
    chosen = L.set_value(L.default_layout(), "start", "tab:Jazz")
    assert L.start_page(chosen, "genres", av) == "tab:Jazz"
    assert L.start_page(L.rename_tab(chosen, "Jazz", "Bebop"), "", L.sidebar_entries(["p1"], ["Bebop"])) == "tab:Bebop"
    assert L.start_choices(av)[:3] == ["library", "last", "songs"] and L.start_choices(av)[-1] == "quality"
    assert "settings" not in L.start_choices(av) and "head:tabs" not in L.start_choices(av)


def test_layout_files_are_written_read_and_refused_with_a_reason(tmp_path):
    lay = L.set_value(L.set_value(L.default_layout(), "bar", "bottom"), "sidebar_side", "right")
    path = tmp_path / "mine.json"
    L.export_layout(lay, str(path))
    data = json.loads(path.read_text(encoding="utf-8"))
    assert data["format"] == "universal-music-player-layout" and data["version"] == 1
    assert L.import_layout(str(path)) == lay
    bad = tmp_path / "bad.json"
    for text, why in (("{}", L.NOT_A_LAYOUT), ('{"format": "universal-music-player-theme", "layout": {}}', L.NOT_A_LAYOUT),
                      ('{"format": "universal-music-player-layout", "version": 9, "layout": {}}', L.NEWER_VERSION),
                      ('{"format": "universal-music-player-layout", "version": "1", "layout": {}}', L.UNKNOWN_VERSION),
                      ("not json", L.NOT_A_LAYOUT)):
        bad.write_text(text, encoding="utf-8")
        with pytest.raises(L.LayoutError) as exc:
            L.import_layout(str(bad))
        assert str(exc.value) == why
    bad.write_bytes(b" " * (L.MAX_FILE_BYTES + 1))
    with pytest.raises(L.LayoutError, match="larger than 64 KB"):
        L.import_layout(str(bad))
    with pytest.raises(L.LayoutError, match="could not be read"):
        L.import_layout(str(tmp_path / "missing.json"))
    with pytest.raises(L.LayoutError, match="could not be exported"):
        L.export_layout(lay, str(tmp_path / "no" / "such" / "folder" / "x.json"))


def test_player_json_keeps_the_layout_and_the_page_open_last(tmp_path):
    st = playerstate.PlayerState()
    st.layout = L.set_value(st.layout, "rows", "compact")
    st.last_page = "genres"
    path = str(tmp_path / "player.json")
    playerstate.save(st, path)
    back = playerstate.load(path)
    assert back.layout["rows"] == "compact" and back.last_page == "genres"
    raw = json.loads(Path(path).read_text(encoding="utf-8"))
    raw["layout"]["bar"], raw["last_page"] = "sideways", "head:tabs"
    Path(path).write_text(json.dumps(raw), encoding="utf-8")
    back = playerstate.load(path)
    assert back.layout["bar"] == "top" and back.last_page == ""


def test_rust_vectors_are_current(tmp_path):
    """python_layout.json is what rust/tools/gen_layout_vectors.py writes from layout.py;
    the Rust core is compared with it in layout_vectors.rs."""
    out = tmp_path / "python_layout.json"
    subprocess.run([sys.executable, str(ROOT / "rust" / "tools" / "gen_layout_vectors.py"), str(out)], check=True,
                   capture_output=True)
    assert json.loads(out.read_text(encoding="utf-8")) == json.loads(VECTORS.read_text(encoding="utf-8")), \
        "run rust/tools/gen_layout_vectors.py"


# ------------------------------------------------------------------ the Tk app ---
def _env(tmp_path, lib, **cfg_values):
    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    cfg.theme = "Light"
    cfg.analyse_moods = False  # not these tests' business
    for k, v in cfg_values.items():
        setattr(cfg, k, v)
    settings.save(cfg, str(tmp_path / "settings.json"))
    return dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
                REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
                REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
                REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_TABS=str(tmp_path / "tabs"),
                REALHIRES_COMPONENTS=str(tmp_path / "components"), REALHIRES_AUDIO_BACKEND="null",
                REALHIRES_NO_ANIMATION="1")


HELPERS = r"""
import tkinter as tk
from realhires import i18n, layout as L, player_gui, playerstate
from realhires.player_layout import EntryList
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

def texts(canvas):
    return [canvas.itemcget(i, "text") for i in canvas.find_all() if canvas.type(i) == "text"]

def menu_labels(m):
    return [m.entrycget(i, "label") for i in range(m.index("end") + 1) if m.type(i) != "separator"]

def keys():
    return [k for k, _, _ in app.sidebar.items()]

def press(button):  # a PillButton, as a click releases it
    button.event_generate("<ButtonRelease-1>", x=5, y=5)
    root.update()

def see(lst, key):  # scrolls the list so that the entry's row is in view; its middle, on the canvas
    i = lst.keys().index(key)
    lst.c.yview_moveto(max(0.0, (i - 2) * lst.ROW / max(1, len(lst.rows) * lst.ROW)))
    root.update()
    return int(lst.row_y(i))

def click_row(lst, key, x=120):
    y = see(lst, key)
    lst.c.event_generate("<ButtonPress-1>", x=x, y=y)
    lst.c.event_generate("<ButtonRelease-1>", x=x, y=y)
    root.update()

def choose(choices, key, value):  # a choice of the menus, as a person picks it
    cb = choices.boxes[key]
    choices._fill_start()
    cb.current(choices.values[key].index(value))
    cb.event_generate("<<ComboboxSelected>>")
    root.update()

def saved():
    return playerstate.load().layout

root = tk.Tk()
root.geometry("@GEOMETRY@")
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
"""


@needs_ffmpeg
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
@pytest.mark.parametrize("geometry", ["1280x800", "1024x700"])
def test_a_layout_of_your_own_in_the_tk_player(tmp_path, geometry):
    lib = make_library(tmp_path, seconds=3, mp3=False)
    os.makedirs(tmp_path / "tabs")
    tab = {"format": "universal-music-player-tab", "version": 1, "name": "Hi-Res", "match": "all",
           "rules": [{"field": "quality", "op": "is", "value": "Hi-Res Lossless"}]}
    (tmp_path / "tabs" / "hires.json").write_text(json.dumps(tab), encoding="utf-8")
    env = _env(tmp_path, lib)
    first = f"LIB = {json.dumps(lib)}\nS = LIB['songs']\nTABS = {str(tmp_path / 'tabs')!r}\n" \
        f"OUT = {str(tmp_path)!r}\n" + HELPERS.replace("@GEOMETRY@", geometry) + r"""
def loaded():
    app.engine.pause()
    # the default: what the sidebar always showed (2.5: Playlists in it, as in the Rust app)
    ks = keys()
    assert ks[:2] == ["library", "head"] and ks.index("playlists") == ks.index("foryou") - 1, ks
    assert [t for k, t, _ in app.sidebar.items() if k == "head"] == ["Library", "Playlists", "Tabs", "History"]
    assert [k for k, _, _ in app.sidebar.foot_items()] == ["quality", "settings"]
    assert len(app.page("library").entries()) == 17 and app.page_name == "library"
    assert app.sidebar.winfo_rootx() < app.main.winfo_rootx() and app.bar.winfo_rooty() < app.body.winfo_rooty()
    pid = app.new_playlist(name="Road Trip", open_page=False)
    state["pid"] = pid
    # a right click on the sidebar: Customize Layout…, also at the end of a playlist's or a tab's menu
    assert menu_labels(app.sidebar_menu(None)) == ["Customize Layout…"]
    assert menu_labels(app.sidebar_menu("albums")) == ["Customize Layout…"]
    assert menu_labels(app.sidebar_menu("playlist:" + pid))[-1] == "Customize Layout…"
    assert menu_labels(app.sidebar_menu("tab:Hi-Res"))[-1] == "Customize Layout…"
    if root.tk.call("tk", "windowingsystem") == "x11":  # (tk_popup is modal on Windows and macOS)
        row = next(r for r in app.sidebar._rows() if r[0] == "albums")
        app.sidebar.nav.event_generate("<Button-3>", x=40, y=int(row[3] + 10))
        root.update()
        m = app.last_sidebar_menu
        assert m is not None and menu_labels(m) == ["Customize Layout…"]
        m.unpost()
        if root.grab_current() is not None:
            root.grab_current().grab_release()
        m.invoke(m.index("end"))
    else:
        app.sidebar_menu(None).invoke(0)
    root.update()
    w = app.layout_window
    assert w is not None and w.win.winfo_exists() and w.win.title() == "Customize Layout"
    assert app.customize_layout() is w, "one window at a time"
    wait(lambda: w.lists["sidebar"].c.winfo_width() > 1, lists, what="the lists drawn")

def lists():
    w = app.layout_window
    side, libl = w.lists["sidebar"], w.lists["library"]
    assert side.keys() == L.sidebar_entries([state["pid"]], ["Hi-Res"]) + ["quality", "settings"], side.keys()
    shown = texts(side.c)
    assert "Heading: Playlists" in shown and "Road Trip" in shown and "Settings (at the bottom)" in shown
    # a click on a box hides the entry at once (and keeps it); Library cannot be hidden
    click_row(side, "moods", x=18)
    assert "moods" not in keys() and saved()["sidebar_hidden"] == ["moods"]
    click_row(side, "library", x=18)
    assert "library" in keys() and saved()["sidebar_hidden"] == ["moods"]
    click_row(side, "quality", x=18)  # Quality Check can be hidden, Settings cannot
    assert [k for k, _, _ in app.sidebar.foot_items()] == ["settings"]
    click_row(side, "settings", x=18)
    click_row(side, "quality", x=18)
    assert [k for k, _, _ in app.sidebar.foot_items()] == ["quality", "settings"] and saved()["sidebar_hidden"] == ["moods"]
    click_row(side, "quality")  # the bottom rows are not moved
    assert side.selected == "quality" and not w.moves["sidebar"][0].enabled and not w.moves["sidebar"][1].enabled
    # Up and Down move the selected entry; they are off without a selection
    assert not w.moves["sidebar"][0].enabled
    click_row(side, "liked")
    assert side.selected == "liked" and w.moves["sidebar"][0].enabled
    press(w.moves["sidebar"][0])
    ks = keys()
    assert ks.index("liked") == ks.index("foryou") - 1, ks
    # a drag: Your Stats to the top of the sidebar
    y = see(side, "stats")
    side.c.event_generate("<ButtonPress-1>", x=120, y=y)
    for k in range(1, 9):
        side.c.event_generate("<B1-Motion>", x=120, y=int(y - k * (y + 40) / 8))
        root.update()
    side.c.yview_moveto(0)
    root.update()
    side.c.event_generate("<B1-Motion>", x=120, y=2)
    root.update()
    assert side.drop_at == 0, side.drop_at
    side.c.event_generate("<ButtonRelease-1>", x=120, y=2)
    root.update()
    assert keys()[0] == "stats" and saved()["sidebar_order"][0] == "stats", keys()[:3]
    # the Library page's entries: Folders hidden, Your Stats first
    click_row(libl, "folders", x=18)
    click_row(libl, "stats")
    for _ in range(20):
        press(w.moves["library"][0])
    entries = [e[0] for e in app.page("library").entries()]
    assert entries[0] == "stats" and "folders" not in entries and len(entries) == 16, entries
    app.show_page("library")
    root.update()
    shown = texts(app.page("library").c)
    assert "Folders" not in shown and "Your Stats" in shown
    choices()

def choices():
    w = app.layout_window
    c = w.choices
    # the sidebar on the right: at once, the main area keeps its page
    choose(c, "sidebar_side", "right")
    root.update()
    assert app.sidebar.winfo_rootx() > app.main.winfo_rootx() and app.page_name == "library"
    # its edge dragged: 40 pixels to the left makes it 40 wider (it is on the right)
    g = app.sidebar_grip
    x0, y0 = g.winfo_rootx() + 2, g.winfo_rooty() + 100
    g.event_generate("<ButtonPress-1>", x=2, y=100, rootx=x0, rooty=y0)
    for k in range(1, 5):
        g.event_generate("<B1-Motion>", x=2 - 10 * k, y=100, rootx=x0 - 10 * k, rooty=y0)
        root.update()
    g.event_generate("<ButtonRelease-1>", x=-38, y=100, rootx=x0 - 40, rooty=y0)
    root.update()
    assert saved()["sidebar_width"] == 260
    shown = app.sidebar.winfo_width() + app.sidebar_grip.winfo_width()
    assert shown == 260, shown  # the sidebar and its edge together
    # ... and take nothing more from the page (the playback bar's display needs every pixel at 1024)
    rest = root.winfo_width() - app.main.winfo_width() - app.sidebar_sep.winfo_width()
    assert rest == 260, rest
    assert "260" in w.width_l.cget("text")
    # the playback bar at the bottom
    choose(c, "bar", "bottom")
    assert app.bar.winfo_rooty() > app.body.winfo_rooty()
    # compact rows, in the lists shown and in those made later
    app.show_page("songs")
    root.update()
    choose(c, "rows", "compact")
    tables = [t for t in app.song_tables if t.winfo_exists()]
    assert tables and all(t.rh == 24 for t in tables)
    app.open_album(app.albums[0])
    root.update()
    assert all(t.rh == 24 for t in app.song_tables if t.winfo_exists())
    # Now Playing's cover on the right (the back link stays clear of the switch)
    choose(c, "cover", "right")
    app.play_list(app.tracks, 0)
    app.set_np_tab("details")  # the two halves, whatever lyrics the song has
    app.show_page("nowplaying")
    root.update()
    np = app.page("nowplaying")
    assert float(np.art.place_info()["relx"]) == 0.5 and float(np.right.place_info()["relx"]) == 0.0
    assert float(np.back_link.place_info()["relx"]) == 0.5
    choose(c, "cover", "left")
    assert float(np.art.place_info()["relx"]) == 0.0 and float(np.back_link.place_info()["relx"]) == 0.0
    choose(c, "cover", "right")
    app.engine.pause()
    # the start page: the page open last
    choose(c, "start", "last")
    assert saved()["start"] == "last"
    files()

def files():
    w = app.layout_window
    mine = os.path.join(OUT, "mine.json")
    assert app.export_layout_file(mine) == mine and "mine.json" in w.note.cget("text")
    kept = dict(app.state.layout)
    # Reset layout: everything as it was, at once
    press(w.buttons[0])
    assert app.state.layout == L.default_layout() == saved()
    assert app.sidebar.winfo_rootx() < app.main.winfo_rootx() and app.bar.winfo_rooty() < app.body.winfo_rooty()
    assert keys()[0] == "library" and "moods" in keys()
    # Import layout…: the file's layout at once; files that are not layouts say why
    bad = os.path.join(OUT, "bad.json")
    with open(bad, "w", encoding="utf-8") as fh:
        fh.write('{"format": "universal-music-player-layout", "version": 7, "layout": {}}')
    assert app.import_layout_file(bad) is None and app.state.layout == L.default_layout()
    assert w.note.cget("text") == L.NEWER_VERSION
    assert app.import_layout_file(mine) == kept and app.state.layout == kept
    root.update()
    assert app.sidebar.winfo_rootx() > app.main.winfo_rootx() and keys()[0] == "stats"
    # entries the layout does not know: a new playlist after the one before it, a new tab after its own
    pid2 = app.new_playlist(name="Later", open_page=False)
    root.update()
    ks = keys()
    assert ks.index("playlist:" + pid2) == ks.index("playlist:" + state["pid"]) + 1, ks
    with open(os.path.join(TABS, "jazz.json"), "w", encoding="utf-8") as fh:
        json.dump({"format": "universal-music-player-tab", "version": 1, "name": "Jazz", "match": "all",
                   "rules": [{"field": "genre", "op": "is", "value": "Jazz"}]}, fh)
    app.reload_tabs()
    root.update()
    ks = keys()
    assert ks.index("tab:Jazz") == ks.index("tab:Hi-Res") + 1, ks
    entries = [e[0] for e in app.page("library").entries()]
    assert entries[-1] == "tab:Jazz" and entries[0] == "stats", entries
    assert "playlist:" + pid2 in w.lists["sidebar"].keys() and "Later" in texts(w.lists["sidebar"].c)
    assert "tab:Jazz" in w.lists["sidebar"].keys() and "tab:Jazz" in w.lists["library"].keys()
    # Settings → Appearance → Layout: the same choices, and Customize Layout…
    app.show_page("settings", group="Appearance")
    root.update()
    box = app.page("settings").layout_box
    assert box is not None and box.choices.values["bar"][box.choices.boxes["bar"].current()] == "bottom"
    w.close()
    root.update()
    assert app.layout_window is None
    choose(box.choices, "rows", "comfortable")
    assert all(t.rh == 32 for t in app.song_tables if t.winfo_exists())
    choose(box.choices, "rows", "compact")
    # the page open last: Genres
    app.show_page("genres")
    root.update()
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == len(S) and not app.library_busy(), loaded, what="library")
root.mainloop()
"""
    run_script(tmp_path, first, env)
    lay = playerstate.load(str(tmp_path / "player.json")).layout
    assert (lay["sidebar_side"], lay["sidebar_width"], lay["bar"], lay["rows"], lay["cover"], lay["start"]) == \
        ("right", 260, "bottom", "compact", "right", "last")
    # started again: everything as it was left, on the page open last
    again = f"LIB = {json.dumps(lib)}\nS = LIB['songs']\n" + HELPERS.replace("@GEOMETRY@", geometry) + r"""
def loaded():
    app.engine.pause()
    assert app.page_name == "genres", app.page_name
    assert app.sidebar.winfo_rootx() > app.main.winfo_rootx()
    assert app.sidebar.winfo_width() + app.sidebar_grip.winfo_width() == 260
    assert app.bar.winfo_rooty() > app.body.winfo_rooty()
    ks = keys()
    assert ks[0] == "stats" and "moods" not in ks and ks.index("liked") < ks.index("foryou"), ks
    entries = [e[0] for e in app.page("library").entries()]
    assert entries[0] == "stats" and "folders" not in entries
    app.show_page("songs")
    root.update()
    assert all(t.rh == 24 for t in app.song_tables if t.winfo_exists())
    # now a chosen entry: the playlist
    pid = app.state.playlists[0]["id"]
    app.change_layout("start", "playlist:" + pid)
    app.show_page("albums")
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == len(S) and not app.library_busy(), loaded, what="library")
root.mainloop()
"""
    run_script(tmp_path, again, env)
    third = f"LIB = {json.dumps(lib)}\nS = LIB['songs']\n" + HELPERS.replace("@GEOMETRY@", geometry) + r"""
def loaded():
    app.engine.pause()
    assert app.page_name == "playlist" and app.page("playlist").pid == app.state.playlists[0]["id"], app.page_name
    assert app.sidebar.selected == "playlist:" + app.state.playlists[0]["id"]
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == len(S) and not app.library_busy(), loaded, what="library")
root.mainloop()
"""
    run_script(tmp_path, third, env)


@needs_ffmpeg
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
def test_customize_layout_in_japanese(tmp_path):
    lib = make_library(tmp_path, seconds=3, mp3=False)
    env = _env(tmp_path, lib, language="日本語")
    body = f"LIB = {json.dumps(lib)}\nS = LIB['songs']\n" + HELPERS.replace("@GEOMETRY@", "1024x700") + r"""
def loaded():
    app.engine.pause()
    m = app.sidebar_menu(None)
    assert menu_labels(m) == ["レイアウトをカスタマイズ…"], menu_labels(m)
    w = app.customize_layout()
    root.update()
    assert w.win.title() == "レイアウトのカスタマイズ", w.win.title()
    wait(lambda: w.lists["sidebar"].c.winfo_width() > 1, check, what="the lists drawn")

def check():
    w = app.layout_window
    shown = texts(w.lists["sidebar"].c)
    assert "見出し: ライブラリ" in shown and "すべての曲" in shown, shown
    assert w.choices.boxes["bar"].cget("values")[0] == "上部", w.choices.boxes["bar"].cget("values")
    for cb in w.choices.boxes.values():  # every choice translated
        for v in cb.cget("values"):
            assert not v.isascii() or v in ("Hi-Res",), v
    app.show_page("settings", group="Appearance")
    root.update()
    box = app.page("settings").layout_box
    assert box.choices.boxes["rows"].cget("values")[1] == "コンパクト"
    w.close()
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == len(S) and not app.library_busy(), loaded, what="library")
root.mainloop()
"""
    run_script(tmp_path, body, env)
