"""The 2.6 to-do item 1c in the Tk player, headless (docs/player-spec.md, "1c. Play and
Shuffle buttons with their text in the centre"): every pill button (Play and Shuffle on
All Songs and an album page, Album Properties… and Acquire Metadata…, Select, Done,
Rename… and Merge… on Genres, New Playlist… on Playlists) shows its icon and text
together in the middle of the button, in English and in Japanese, in a 1024 x 768
window; so does a button a geometry manager stretches.  Measured twice: on the canvas
items (Tk's own bbox() of the icon and the text, which adds a pixel of its own to the
icon's strokes, hence 1.5 pixels there) and, on X11, on the pixels the screen shows
(Pillow's ImageGrab, within a pixel).  The Rust app's test is
`player::tests::buttons_26_icon_and_text_centred_in_pill_buttons`."""

import json
import os
import shutil

import pytest

from player_library import make_library
from test_player_gui import _gui_available, _has_miniaudio, run_script

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")


@pytest.fixture(scope="module")
def library(tmp_path_factory):
    return make_library(tmp_path_factory.mktemp("buttons26"), seconds=3, mp3=False)


@needs_ffmpeg
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
@pytest.mark.parametrize("language", ["English", "日本語"])
def test_pill_buttons_centre_their_icon_and_text(tmp_path, library, language):
    lib = library
    from realhires import settings

    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    cfg.language = language
    settings.save(cfg, str(tmp_path / "settings.json"))
    env = dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
               REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
               REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
               REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_TABS=str(tmp_path / "tabs"),
               REALHIRES_AUDIO_BACKEND="null", REALHIRES_NO_ANIMATION="1")
    body = f"""
LIB = {json.dumps(lib)}
LANGUAGE = {language!r}
import tkinter as tk
from realhires import player_gui, player_theme
from realhires.i18n import tr
root = tk.Tk()
root.geometry("1024x768+0+0")  # the CI runners' screens
def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)

# the screen's pixels, where Pillow can read them (X11: the CI's Linux runs under xvfb)
grab = None
if sys.platform.startswith("linux"):
    try:
        from PIL import ImageGrab
        ImageGrab.grab(bbox=(0, 0, 4, 4))
        grab = ImageGrab.grab
    except Exception as e:  # no Pillow, or one without XCB
        print("no screen grab:", e)

def wait(cond, then, timeout=60.0, what="", start=None):
    start = start or time.monotonic()
    if cond():
        return root.after(50, then)
    assert time.monotonic() - start < timeout, "timed out: " + what
    root.after(100, lambda: wait(cond, then, timeout, what, start))

def settle(n=3):
    for _ in range(n):
        root.update()

def widgets(w):
    yield w
    for c in w.winfo_children():
        yield from widgets(c)

def rgb(colour):
    return tuple(v // 257 for v in root.winfo_rgb(colour))

def by_items(b):
    # the icon and the text as Tk's bbox() has them (the first item is the background)
    items = b.find_all()[1:]
    x0, y0, x1, y1 = b.bbox(*items)
    return (x0 + x1) / 2 - b.winfo_width() / 2

def by_pixels(b):
    # the columns between the rounded ends where a pixel is nearer the text's colour
    # than the button's: the ink of the icon and the text
    first, text = b.find_all()[0], b.find_withtag("pill_text")[0]
    fill, fg = rgb(b.itemcget(first, "fill")), rgb(b.itemcget(text, "fill"))
    w, h = b.winfo_width(), b.winfo_height()
    x, y = b.winfo_rootx(), b.winfo_rooty()
    img = grab(bbox=(x, y, x + w, y + h)).convert("RGB")
    span = sum((a - c) ** 2 for a, c in zip(fill, fg)) ** 0.5
    cols = [cx for cx in range(4, w - 4)
            if any(sum((a - c) ** 2 for a, c in zip(img.getpixel((cx, cy)), fill)) ** 0.5 > span / 2
                   for cy in range(5, h - 5))]
    assert cols, ("no ink", b.text)
    return (cols[0] + cols[-1] + 1) / 2 - w / 2

checked = []

def check(where, wanted):
    settle()
    if grab:
        root.update_idletasks()
        time.sleep(0.15)
        settle()
    seen = [w for w in widgets(root) if isinstance(w, player_theme.PillButton) and w.winfo_ismapped()
            and w.winfo_viewable()]
    texts = [b.text for b in seen]
    for text in wanted:
        assert tr(text) in texts, (where, tr(text), texts)
    for b in seen:
        assert b.winfo_rootx() + b.winfo_width() <= root.winfo_rootx() + 1024, (where, b.text, "inside the window")
        off = by_items(b)
        assert abs(off) <= 1.5, (where, b.text, "icon and text off the centre by", off)
        if grab and b.winfo_rooty() + b.winfo_height() <= root.winfo_rooty() + 768:
            off = by_pixels(b)
            assert abs(off) <= 1.0, (where, b.text, "the pixels off the centre by", off)
        checked.append(b.text)

def loaded():
    album = next(a for a in app.albums if a["title"] == "Northern Lights")
    app.show_page("album", album=album)
    check("album", ["Play", "Shuffle", "Album Properties…", "Acquire Metadata…"])
    app.show_page("songs")
    check("songs", ["Play", "Shuffle"])
    app.show_page("genres")
    check("genres", ["Select"])
    genres = app.page("genres")
    genres.start_selecting()
    check("genres choosing", ["Done", "Rename…", "Merge…"])
    genres.done_selecting()
    app.show_page("playlists")
    check("playlists", ["New Playlist…"])

    # a button stretched by its geometry manager centres its content in the width it has
    box = tk.Frame(root, width=400, height=40)
    box.place(x=300, y=700)
    box.pack_propagate(False)
    wide = player_theme.PillButton(box, app.theme, tr("Shuffle"), icon="shuffle")
    wide.pack(fill="x")
    settle()
    assert wide.winfo_width() == 400 > wide.winfo_reqwidth(), (wide.winfo_width(), wide.winfo_reqwidth())
    assert abs(by_items(wide)) <= 1.5, by_items(wide)
    if grab:
        time.sleep(0.15)
        settle()
        assert abs(by_pixels(wide)) <= 1.0, by_pixels(wide)
    print("checked", len(checked), "buttons;", "pixels too" if grab else "without pixels")
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == {len(lib["songs"])} and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    log = run_script(tmp_path, body, env, timeout=150)
    print(next(line for line in log.splitlines() if line.startswith("checked")))
