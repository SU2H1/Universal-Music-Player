"""Now Playing's 2.6 to-do items 1j and 1v and the Shuffle button's 1x in the Tk player,
headless (docs/player-spec.md, "2.6"): Lyrics chosen again hides and shows the lyrics,
with the switch kept above the centred cover and no segment chosen; the current synced
line stands level with the cover's centre; a song without lyrics gets the centred cover
with Get lyrics under the artist; a page's Shuffle always means "Songs in this list".
The Rust app's test is `player::tests::now_playing_26_lyrics_switch_line_level_no_lyrics_and_shuffle`."""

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
def test_lyrics_switch_line_level_no_lyrics_and_shuffle(tmp_path):
    lib = make_library(tmp_path, seconds=3, mp3=False)
    glacier = lib["songs"]["Glacier Song"]
    with open(os.path.splitext(glacier)[0] + ".lrc", "w", encoding="utf-8") as f:
        for i in range(14):
            f.write(f"[00:{i * 0.2:05.2f}]Line number {i}\n")
    from realhires import settings

    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    settings.save(cfg, str(tmp_path / "settings.json"))
    env = dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
               REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
               REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
               REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_AUDIO_BACKEND="null",
               REALHIRES_NO_ANIMATION="1")
    body = f"""
LIB = {json.dumps(lib)}
S = LIB["songs"]
import tkinter as tk
from realhires import player_gui
root = tk.Tk()
root.geometry("1280x800")
def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)

def wait(cond, then, timeout=60.0, what="", start=None):
    start = start or time.monotonic()
    if cond():
        return root.after(50, then)
    assert time.monotonic() - start < timeout, "timed out: " + what
    root.after(100, lambda: wait(cond, then, timeout, what, start))

def settle(n=3):
    for _ in range(n):
        root.update()

def album(title):
    return next(a for a in app.albums if a["title"] == title)

def play(title, song):
    tracks = album(title)["tracks"]
    app.play_list(tracks, [t.path for t in tracks].index(S[song]), title)
    app.engine.pause()  # the 3-second songs must not end during the checks
    settle()

def cover_box(np):
    c = next(l for l in np.links if l[0] == "cover")
    return c[1], c[2], c[3], c[4]

def loaded():
    np = app.page("nowplaying")
    play("Northern Lights", "Glacier Song")
    app.show_page("nowplaying")
    settle()
    assert np.mode() == "halves" and np.kind == "synced", (np.mode(), np.kind)
    assert np.switch.value == "lyrics"

    # 1j: the current line stands level with the cover's centre
    lv = np.lyrics
    app.seek(0.85)  # Line number 4
    app.engine.pause()
    for _ in range(60):  # the scroll animates
        settle(1)
        time.sleep(0.01)
    assert lv.current == 4, lv.current
    x0, y0, x1, y1 = cover_box(np)
    cover_mid = np.art.winfo_rooty() + (y0 + y1) / 2
    line_mid = lv.winfo_rooty() + lv.tops[4] + lv.heights[4] / 2 - lv.canvasy(0)
    assert abs(line_mid - cover_mid) < 10, (line_mid, cover_mid)

    # 1j: Lyrics chosen again hides the lyrics; the switch stays above the centred cover with
    # no segment chosen; chosen again, the lyrics come back
    np.switch.choose("lyrics")
    settle()
    assert app.lyrics_hidden and np.mode() == "centred" and np.switch.value == ""
    assert np.switch.winfo_ismapped() and not np.lyrics_pane.winfo_ismapped()
    x0, y0, x1, y1 = cover_box(np)
    assert abs((x0 + x1) / 2 - np.art.winfo_width() / 2) < 1, "the cover in the middle"
    assert np.switch.winfo_rooty() + np.switch.winfo_height() <= np.art.winfo_rooty() + y0, "the switch above it"
    np.switch.choose("lyrics")
    settle()
    assert not app.lyrics_hidden and np.mode() == "halves" and np.switch.value == "lyrics"
    np.switch.choose("upnext")
    np.switch.choose("upnext")  # Up Next and Details always show their view
    settle()
    assert not app.lyrics_hidden and app.np_tab == "upnext" and np.switch.value == "upnext"
    np.switch.choose("lyrics")
    settle()

    # 1v: a song without lyrics: the cover in the middle, Get lyrics under the artist
    play("Northern Lights", "First Light")
    assert np.mode() == "nolyrics", np.mode()
    assert np.switch.winfo_ismapped() and not np.lyrics_pane.winfo_ismapped()
    assert np.np_get_btn.winfo_ismapped()
    x0, y0, x1, y1 = cover_box(np)
    assert abs((x0 + x1) / 2 - np.art.winfo_width() / 2) < 1, "the cover in the middle"
    b = np.np_get_btn
    assert b.winfo_y() > y1 + 50, (b.winfo_y(), y1)
    assert abs(b.winfo_x() + b.winfo_width() / 2 - np.art.winfo_width() / 2) < 2
    app.toggle_lyrics_wide()  # Lyrics only has no lyrics to fill the page with
    settle()
    assert np.mode() == "nolyrics"
    app.toggle_lyrics_wide()
    play("Northern Lights", "Glacier Song")
    assert np.mode() == "halves" and not np.np_get_btn.winfo_ismapped()

    # 1x: Shuffle on a page means "Songs in this list", whatever mode was on
    tracks = album("Northern Lights")["tracks"]
    for mode in ("album", "artist", "genre", "library", "off"):
        app.state.shuffle = mode
        app.play_list(tracks, 0, "Northern Lights", shuffle=True)
        app.engine.pause()
        assert app.state.shuffle == "songs", mode
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == {len(lib["songs"])} and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env, timeout=150)
