"""2.6, item 1aa: Recently Added keeps the date a song was added (docs/player-spec.md,
"1aa").  The library index (library.sqlite) keeps a date added per song in the column
`added`: decided once, when the index first records the file, and kept when the file
changes (Properties, a new cover, Fix, a re-read) and when the app renames it.  An index of
2.5 or older is migrated once: its songs take the file's creation time where the system
records one, else its modification time.  Recently Added, the Date added column and a
tab's "Days since added" use it.  The Rust app's test is
`player::tests::date_added_26_recently_added_keeps_an_edited_album_in_its_place`; the shared
rule is checked by `rust/crates/core/tests/library_vectors.rs`."""

import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import time

import pytest

from realhires import musiclib, smarttabs, tagedit
from realhires import tagformat as tf
from realhires.musiclib import Track

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
S = 10 ** 9


def song(path, title: str, album: str, n: int) -> str:
    """A short FLAC file with tags."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"sine=frequency={220 * n}:duration=0.3",
                    "-c:a", "flac", "-metadata", f"title={title}", "-metadata", f"album={album}",
                    "-metadata", "album_artist=Test Artist", "-metadata", f"track={n}", str(path)], check=True)
    return os.path.abspath(str(path))


def keys(albums) -> list:
    return [a["key"] for a in albums]


def file_date(path: str) -> int:
    """What the migration gives a file now: its creation time where the system records one,
    else its modification time (never later than now)."""
    st = os.stat(path)
    return musiclib.date_added(musiclib.created_ns(st), st.st_mtime_ns, time.time_ns(), True)


def test_the_date_added_rule():
    now = 1_764_000_000 * S
    # a song that was in the library before the index knew its date: its file's times
    assert musiclib.date_added(now - 5, now - 9, now, True) == now - 5, "the creation time first"
    assert musiclib.date_added(0, now - 9, now, True) == now - 9, "else the modification time"
    assert musiclib.date_added(now + 7, now - 9, now, True) == now, "never later than now"
    assert musiclib.date_added(0, now + 7, now, True) == now
    assert musiclib.date_added(-3, -4, now, True) == now, "no time at all: now"
    # a song new to a library already read: the moment it is first seen
    assert musiclib.date_added(now - 5, now - 9, now, False) == now
    # Linux records no creation time for os.stat (and the Rust version does not read one there)
    st = os.stat(__file__)
    created = musiclib.created_ns(st)
    if sys.platform in ("win32", "darwin"):
        assert created > 0
    else:
        assert created == 0
    # added_of(): the date added, or the modification time for a track the index has not dated
    assert musiclib.added_of(Track("/a", mtime_ns=5, added=3)) == 3
    assert musiclib.added_of(Track("/a", mtime_ns=5)) == 5
    # a tab's "Days since added" counts from the date added, not from the last change
    t = Track("/a", mtime_ns=now, added=now - 30 * 86400 * S)
    ctx = smarttabs.context([], [], now / S)
    assert smarttabs.field_value("added_days", t, ctx) == pytest.approx(30.0)


def test_rust_vectors_hold_pythons_answers():
    """`python_library.json` (rust/tools/gen_player_vectors.py) holds what this Python gives,
    and the Rust core keeps the same version, columns and rule."""
    with open(os.path.join(ROOT, "rust", "crates", "core", "tests", "python_library.json"), encoding="utf-8") as fh:
        data = json.load(fh)
    assert data["library_version"] == musiclib.LIBRARY_VERSION == 3
    assert data["reread_below"] == musiclib.REREAD_BELOW == 2
    for c in data["date_added"]:
        assert musiclib.date_added(c["created"], c["mtime"], c["now"], c["from_file"]) == c["added"], c
    r = data["recently_added"]
    tracks = [Track.from_json(t) for t in r["tracks"]]
    albums = musiclib.albums(tracks)
    assert keys(albums) == r["albums"]
    assert [musiclib.added_of(t) for t in tracks] == r["added_of"]
    assert [musiclib.album_added(a) for a in albums] == r["album_added"]
    assert keys(musiclib.recently_added(albums)) == r["recent"]
    assert [musiclib._track_json(t) for t in tracks[:3]] == r["data"]
    with open(os.path.join(ROOT, "rust", "crates", "core", "src", "musiclib.rs"), encoding="utf-8") as fh:
        rust = fh.read()
    assert f"pub const LIBRARY_VERSION: i64 = {musiclib.LIBRARY_VERSION};" in rust
    assert f"pub const REREAD_BELOW: i64 = {musiclib.REREAD_BELOW};" in rust
    table = re.search(r'"CREATE TABLE IF NOT EXISTS tracks \((.*?)\);', rust, re.S).group(1)
    want = "path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, data TEXT, added INTEGER"
    assert re.sub(r"\\\s*", "", table) == want


@needs_ffmpeg
def test_an_album_edited_in_properties_keeps_its_place_in_recently_added(tmp_path):
    music = tmp_path / "Music"
    older = [song(music / "Older" / f"0{n} Song {n}.flac", f"Song {n}", "Older", n) for n in (1, 2)]
    lib = musiclib.Library()
    # the library's first reading dates its songs by their files
    first = {t.path: t for t in lib.refresh(older)}
    assert {p: first[p].added for p in older} == {p: file_date(p) for p in older}
    time.sleep(0.05)
    # an album that comes later is dated when it is first seen
    newer = [song(music / "Newer" / f"0{n} Tune {n}.flac", f"Tune {n}", "Newer", n) for n in (1, 2)]
    before = time.time_ns()
    tracks = lib.refresh(older + newer)
    after = time.time_ns()
    by_path = {t.path: t for t in tracks}
    assert all(before <= by_path[p].added <= after for p in newer)
    assert all(by_path[p].added == first[p].added for p in older)
    assert [a["title"] for a in musiclib.recently_added(musiclib.albums(tracks))] == ["Newer", "Older"]
    added = {p: by_path[p].added for p in older + newer}
    lib.close()

    # Properties writes the older album's tags (and a new cover): its files change, its date added does not
    time.sleep(0.05)
    outcomes = tagedit.save_tags(older, {"genre": "Glacial", "date": "2001"})
    assert all(o.ok for o in outcomes), [o.message for o in outcomes]
    png = tmp_path / "cover.png"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=32x32:d=1", "-frames:v", "1",
                    str(png)], check=True)
    assert all(o.ok for o in tagedit.set_cover(older, png.read_bytes(), "image/png"))
    lib = musiclib.Library()
    tracks = lib.refresh(older + newer)
    by_path = {t.path: t for t in tracks}
    assert all(by_path[p].genre == "Glacial" for p in older)
    assert {p: by_path[p].added for p in older + newer} == added
    # by the files' modification times the edited album would now be the newest (2.5's order) ...
    assert min(by_path[p].mtime_ns for p in older) > max(added[p] for p in newer)
    albums = musiclib.albums(tracks)
    by_mtime = sorted(albums, key=lambda a: max(t.mtime_ns for t in a["tracks"]), reverse=True)
    assert [a["title"] for a in by_mtime] == ["Older", "Newer"]
    # ... but Recently Added keeps it in its place
    assert [a["title"] for a in musiclib.recently_added(albums)] == ["Newer", "Older"]
    # the column in library.sqlite and the track's JSON say the same
    rows = dict(lib.db.execute("SELECT path, added FROM tracks").fetchall())
    assert rows == added
    for p, data in lib.db.execute("SELECT path, data FROM tracks"):
        assert json.loads(data)["added"] == added[p]

    # Library.update_file() (lyrics embedded, Fix) and put() keep it too
    lib.update_file(older[0])
    t = next(x for x in lib.tracks() if x.path == older[0])
    t.added = 1  # what a caller passes for a song the index has does not count
    lib.put(t)
    assert t.added == added[older[0]]
    lib.db.commit()
    lib.close()

    # a file the app renames (Tag Tools) takes its date added along
    plans = tf.plan_rename([tf.read_item(newer[0])], "%title% (renamed)", tf.folder_paths([newer[0]]))
    out = tf.rename_files(plans)
    assert out[0].ok, out[0].message
    moved = out[0].new_path
    assert moved != newer[0] and os.path.exists(moved)
    lib = musiclib.Library()
    files = [p if p != newer[0] else moved for p in older + newer]
    by_path = {t.path: t for t in lib.refresh(files)}
    assert newer[0] not in by_path and by_path[moved].added == added[newer[0]]
    # and so does Library.rename_path() by itself
    os.rename(moved, newer[0])
    assert lib.rename_path(moved, newer[0]) >= 1
    by_path = {t.path: t for t in lib.refresh(older + newer)}
    assert {p: by_path[p].added for p in older + newer} == added
    lib.close()


def _old_index(path: str, rows, version: str) -> None:
    """A library.sqlite as 2.5 (or older) left it: no `added` column."""
    db = sqlite3.connect(path)
    db.execute("CREATE TABLE tracks (path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, data TEXT)")
    db.execute("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT)")
    db.execute("INSERT INTO meta VALUES ('version', ?)", (version,))
    for t in rows:
        data = {k: v for k, v in t.to_json().items() if k != "added"}
        db.execute("INSERT INTO tracks VALUES (?, ?, ?, ?)",
                   (t.path, t.size, t.mtime_ns, json.dumps(data, ensure_ascii=False, sort_keys=True)))
    db.commit()
    db.close()


def test_an_old_index_is_migrated_once(tmp_path, monkeypatch):
    db_path = str(tmp_path / "old.sqlite")
    monkeypatch.setenv("REALHIRES_LIBRARY", db_path)
    one, two = tmp_path / "one.flac", tmp_path / "two.flac"
    one.write_bytes(b"one")
    two.write_bytes(b"two")
    past = 1_600_000_000 * S
    os.utime(one, ns=(past, past))
    gone = str(tmp_path / "gone.flac")
    rows = [Track(str(one), title="Kept title", size=3, mtime_ns=past),
            Track(str(two), title="Two", size=3, mtime_ns=os.stat(two).st_mtime_ns),
            Track(gone, title="Gone", size=9, mtime_ns=past - 5 * S)]
    _old_index(db_path, rows, "2")
    want = {str(one): file_date(str(one)), str(two): file_date(str(two)), gone: past - 5 * S}
    lib = musiclib.Library()
    cols = [r[1] for r in lib.db.execute("PRAGMA table_info(tracks)")]
    assert cols == ["path", "size", "mtime_ns", "data", "added"]
    assert lib.db.execute("SELECT value FROM meta WHERE key = 'version'").fetchone()[0] == "3"
    got = {t.path: t for t in lib.tracks()}
    # the songs stay in the index (not read again: the title the index had is still there)
    assert got[str(one)].title == "Kept title" and set(got) == set(want)
    assert {p: t.added for p, t in got.items()} == want
    if musiclib.created_ns(os.stat(one)) == 0:  # Linux: the modification time
        assert got[str(one)].added == past
    for p, data in lib.db.execute("SELECT path, data FROM tracks"):
        assert json.loads(data)["added"] == want[p]
    lib.close()
    # once: opening it again changes nothing, also after the files change
    os.utime(one, ns=(past + 9 * S, past + 9 * S))
    lib = musiclib.Library()
    assert {t.path: t.added for t in lib.tracks()} == want
    lib.close()
    # a fresh index has the same columns
    fresh = musiclib.Library(str(tmp_path / "fresh.sqlite"))
    assert [r[1] for r in fresh.db.execute("PRAGMA table_info(tracks)")] == cols
    fresh.close()
    # an index older than version 2 is still read again (its songs lack the composer)
    _old_index(str(tmp_path / "v1.sqlite"), rows, "1")
    v1 = musiclib.Library(str(tmp_path / "v1.sqlite"))
    assert v1.tracks() == []
    v1.close()


def _gui():
    from test_player_gui import _gui_available, _has_miniaudio
    return _gui_available() and _has_miniaudio()


@needs_ffmpeg
@pytest.mark.skipif(not _gui(), reason="needs Tkinter, miniaudio and a display")
def test_recently_added_in_the_player_keeps_an_edited_album_in_its_place(tmp_path):
    """The Tk player: the Library page's newest albums, the Recently Added page and the Date
    added column follow the date added, so an album edited in Properties stays where it was,
    and a song renamed by the app keeps its date."""
    from player_library import make_library
    from test_player_gui import run_script

    lib = make_library(tmp_path, seconds=1, mp3=False)
    from realhires import settings

    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    cfg.analyse_moods = False
    settings.save(cfg, str(tmp_path / "settings.json"))
    env = dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
               REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
               REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
               REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_AUDIO_BACKEND="null",
               REALHIRES_NO_ANIMATION="1")
    fresh = os.path.join(lib["music"], "Fresh Paint", "Wet Walls")
    body = f"""
LIB = {json.dumps(lib)}
FRESH = {fresh!r}
import subprocess
import tkinter as tk
from realhires import player_gui, player_pages, player_tagtools, tagedit
from realhires import tagformat as tf
root = tk.Tk()
root.geometry("1024x700")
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

def titles(albums):
    return [a["title"] for a in albums]

def shown():
    app.show_page("library")
    settle()
    newest = titles(app.page("library").newest)
    app.show_page("recent")
    settle()
    page = titles(app.page("recent").albums)
    return newest, page

def loaded():
    # an album copied into the library after its first reading is dated when it is first seen
    os.makedirs(FRESH, exist_ok=True)
    for n in (1, 2):
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=330:duration=0.5",
                        "-c:a", "flac", "-metadata", "title=Coat " + str(n), "-metadata", "album=Wet Walls",
                        "-metadata", "artist=Fresh Paint", "-metadata", "track=" + str(n),
                        os.path.join(FRESH, "0" + str(n) + " Coat.flac")], check=True)
    app.refresh_library()
    wait(lambda: not app.library_busy() and len(app.tracks) == 13, fresh_in, what="the new album")

STATE = {{}}

def fresh_in():
    newest, page = shown()
    assert newest[0] == page[0] == "Wet Walls", (newest, page)
    assert newest == page[:len(newest)] and len(page) == 5, (newest, page)
    STATE["order"] = page
    STATE["added"] = {{t.path: t.added for t in app.tracks}}
    assert all(STATE["added"].values())
    # Properties writes the tags of an older album
    paths = [t.path for a in app.albums if a["title"] == "Northern Lights" for t in a["tracks"]]
    STATE["edited"] = paths
    STATE["mtime"] = {{t.path: t.mtime_ns for t in app.tracks}}
    time.sleep(0.05)
    out = tagedit.save_tags(paths, {{"genre": "Glacial", "date": "2002"}})
    assert all(o.ok for o in out), [o.message for o in out]
    app.tags_saved(paths)
    wait(lambda: not app.library_busy() and all(app.by_path[p].genre == "Glacial" for p in paths), edited,
         what="the edited album")

def edited():
    newest, page = shown()
    assert page == STATE["order"], (page, STATE["order"])
    assert newest == page[:len(newest)]
    for p in STATE["edited"]:
        t = app.by_path[p]
        assert t.mtime_ns != STATE["mtime"][p] and t.added == STATE["added"][p]
        assert player_pages.track_sort(t, "added")[0] == t.added
    assert {{t.path: t.added for t in app.tracks}} == STATE["added"]
    # a song the app renames (Tag Tools) keeps its date added
    first = os.path.join(FRESH, "01 Coat.flac")
    plans = tf.plan_rename([tf.read_item(first)], "%title% renamed", tf.folder_paths([first]))
    out = tf.rename_files(plans)
    assert out[0].ok, out[0].message
    STATE["renamed"] = (first, out[0].new_path)
    player_tagtools.paths_renamed(app, [(first, out[0].new_path)])  # as the Tag Tools window does
    wait(lambda: not app.library_busy() and out[0].new_path in app.by_path, renamed, what="the renamed song")

def renamed():
    old, new = STATE["renamed"]
    assert app.by_path[new].added == STATE["added"][old] and old not in app.by_path
    newest, page = shown()
    assert page == STATE["order"], (page, STATE["order"])
    print("OK")
    root.destroy()

wait(lambda: len(app.tracks) == 11 and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)
