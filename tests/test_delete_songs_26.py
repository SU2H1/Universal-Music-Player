"""2.6, item 1ab: Deleting songs and Remove from Library (docs/player-spec.md, "1ab").

Delete Song… and Delete Album… move the files to the Recycle Bin or Trash (never for good)
with each song's own lyrics files, and a song folder left empty; the library forgets the
songs, their likes, dislikes and colour labels go, playlists show them as missing, the play
history stays; the song playing is let go of and playback moves on.  Remove from Library
keeps the file and hides the song until Settings → Library brings it back.

Every test here moves files into a test trash folder (`$REALHIRES_TRASH`, set for every
test by conftest.py) or into a freedesktop trash under the test's own folder, never into
this computer's real Trash.  The Rust app's tests are `trash::tests`, `delete_vectors.rs`,
`musiclib::tests::hidden_songs_and_forgotten_songs` and
`player::tests::delete_26_delete_song_album_and_remove_from_library`."""

import errno
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import time

import pytest

from realhires import embed, musiclib, playerstate, trash
from realhires.musiclib import Track
from realhires.playqueue import PlayQueue, Song

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}$")


def write(path, text="x") -> str:
    os.makedirs(os.path.dirname(str(path)), exist_ok=True)
    with open(path, "w", encoding="utf-8") as fh:
        fh.write(text)
    return os.path.abspath(str(path))


def info_of(folder, name) -> dict:
    with open(os.path.join(str(folder), "info", name + ".trashinfo"), encoding="utf-8") as fh:
        text = fh.read()
    lines = text.split("\n")
    assert lines[0] == "[Trash Info]" and text.endswith("\n"), text
    return dict(line.split("=", 1) for line in lines[1:] if line)


def test_the_trash_info_text_names_and_lyrics_files():
    assert trash.encode_path("/home/a b/Ünï 日本.flac") == "/home/a%20b/%C3%9Cn%C3%AF%20%E6%97%A5%E6%9C%AC.flac"
    assert trash.encode_path("/m/100% #1?.flac") == "/m/100%25%20%231%3F.flac"
    assert trash.encode_path("/m/A-z_0.9~/x") == "/m/A-z_0.9~/x", "unreserved characters and / stay"
    assert trash.deletion_date(2026, 12, 3, 4, 5, 6) == "2026-12-03T04:05:06"
    assert trash.info_text("/x%20y", "2026-12-03T04:05:06") == \
        "[Trash Info]\nPath=/x%20y\nDeletionDate=2026-12-03T04:05:06\n"
    assert [trash.trash_name("a.flac", n) for n in (1, 2, 3)] == ["a.flac", "a.flac.2", "a.flac.3"]
    assert trash.info_path_value("/media/usb/Music/a b.flac", "/media/usb") == "Music/a%20b.flac"
    assert trash.info_path_value("/media/usbstick/a.flac", "/media/usb") == "/media/usbstick/a.flac"
    names = ["01 A.flac", "01 A.lrc", "01 A.txt", "02 B.flac", "02 B.mp3", "02 B.lrc", "cover.jpg"]
    assert trash.own_sidecars("01 A.flac", names, ["01 A.flac"]) == ["01 A.lrc", "01 A.txt"]
    assert trash.own_sidecars("02 B.flac", names, ["02 B.flac"]) == [], "the MP3 beside it shares the lyrics"
    assert trash.own_sidecars("02 B.flac", names, ["02 B.flac", "02 B.mp3"]) == ["02 B.lrc"]
    assert trash.left_empty([]) and trash.left_empty([".DS_Store", "Thumbs.db", "desktop.ini"])
    assert not trash.left_empty(["cover.jpg"])
    assert trash.bin_name(windows=True) == "Recycle Bin" and trash.bin_name(windows=False) == "Trash"


def test_the_test_trash_keeps_files_of_one_name_apart(tmp_path):
    folder = os.environ[trash.TRASH_ENV]
    assert folder and str(tmp_path) in folder, "conftest.py points every test at its own trash"
    song = write(tmp_path / "Music" / "Album" / "01 Song.flac", "one")
    before = time.time()
    first = trash.move_to_trash(song)
    assert first == os.path.join(folder, "files", "01 Song.flac") and not os.path.exists(song)
    info = info_of(folder, "01 Song.flac")
    want = trash.encode_path(song.replace(os.sep, "/") if os.sep != "/" else song)
    assert info["Path"] == want and DATE.match(info["DeletionDate"]), info
    days = {time.strftime("%Y-%m-%d", time.localtime(t)) for t in (before, time.time())}
    assert info["DeletionDate"][:10] in days, (info, days)
    write(song, "two")
    second = trash.move_to_trash(song)
    assert second == os.path.join(folder, "files", "01 Song.flac.2")
    with open(first, encoding="utf-8") as a, open(second, encoding="utf-8") as b:
        assert (a.read(), b.read()) == ("one", "two")
    assert info_of(folder, "01 Song.flac.2")["Path"] == want
    with pytest.raises(FileNotFoundError):
        trash.move_to_trash(song)
    assert not os.path.exists(os.path.join(folder, "info", "01 Song.flac.3.trashinfo"))
    album = os.path.dirname(song)
    assert trash.move_to_trash(album) == os.path.join(folder, "files", "Album") and not os.path.exists(album)


@pytest.mark.skipif(os.name != "posix", reason="the freedesktop.org Trash is for Linux and other Unix systems")
def test_the_freedesktop_trash_at_home_and_on_another_drive(tmp_path, monkeypatch):
    """The freedesktop.org layout as Linux uses it, under the test's folder: the home trash
    for a file on the home's file system, else the top directory's .Trash/$uid (sticky, no
    link) or .Trash-$uid with a relative Path=, else a refusal in a full sentence."""
    monkeypatch.delenv(trash.TRASH_ENV)
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "xdg"))
    song = write(tmp_path / "Music" / "a b.flac")
    went = trash._freedesktop(song, None)
    home = tmp_path / "xdg" / "Trash"
    assert went == str(home / "files" / "a b.flac") and not os.path.exists(song)
    assert info_of(home, "a b.flac")["Path"] == trash.encode_path(song)
    assert stat.S_IMODE(os.stat(home / "info").st_mode) == 0o700
    # a file on another drive: the drive's own trash, Path= relative to its top directory
    drive = tmp_path / "drive"
    monkeypatch.setattr(trash, "_device", lambda p: -5)
    monkeypatch.setattr(trash, "topdir", lambda p: str(drive))
    other = write(drive / "Music" / "x.flac")
    went = trash._freedesktop(other, None)
    own = drive / f".Trash-{os.getuid()}"
    assert went == str(own / "files" / "x.flac")
    assert info_of(own, "x.flac")["Path"] == "Music/x.flac"
    # a shared .Trash with the sticky bit: .Trash/$uid
    drive2 = tmp_path / "drive2"
    (drive2 / ".Trash").mkdir(parents=True)
    os.chmod(drive2 / ".Trash", 0o1777)
    monkeypatch.setattr(trash, "topdir", lambda p: str(drive2))
    third = write(drive2 / "y.flac")
    assert trash._freedesktop(third, None) == str(drive2 / ".Trash" / str(os.getuid()) / "files" / "y.flac")
    # without the sticky bit it is not used
    drive3 = tmp_path / "drive3"
    (drive3 / ".Trash").mkdir(parents=True)
    os.chmod(drive3 / ".Trash", 0o777)
    monkeypatch.setattr(trash, "topdir", lambda p: str(drive3))
    fourth = write(drive3 / "z.flac")
    assert trash._freedesktop(fourth, None) == str(drive3 / f".Trash-{os.getuid()}" / "files" / "z.flac")
    # a drive where no trash can be made: refused, the file stays
    drive4 = tmp_path / "drive4"
    write(drive4 / f".Trash-{os.getuid()}", "a file, not a folder")
    monkeypatch.setattr(trash, "topdir", lambda p: str(drive4))
    fifth = write(drive4 / "w.flac")
    with pytest.raises(trash.TrashError) as err:
        trash._freedesktop(fifth, None)
    assert str(err.value) == trash.NO_TRASH and os.path.exists(fifth)


def test_rust_vectors_hold_pythons_answers(tmp_path):
    out = tmp_path / "delete.json"
    subprocess.run([sys.executable, os.path.join(ROOT, "rust", "tools", "gen_delete_vectors.py"), str(out)],
                   check=True, capture_output=True)
    committed = os.path.join(ROOT, "rust", "crates", "core", "tests", "python_delete.json")
    with open(out, encoding="utf-8") as a, open(committed, encoding="utf-8") as b:
        assert json.load(a) == json.load(b), "run rust/tools/gen_delete_vectors.py"


def test_both_versions_make_the_same_hidden_table():
    """The hidden list is the table `hidden` of library.sqlite, which both apps share."""
    with open(os.path.join(ROOT, "rust", "crates", "core", "src", "musiclib.rs"), encoding="utf-8") as fh:
        rust = fh.read()
    table = re.search(r'const HIDDEN_TABLE: &str = "(.*?);";', rust).group(1)
    assert table == musiclib._HIDDEN_TABLE


def test_hidden_songs_and_forgotten_songs_in_the_index(tmp_path):
    lib = musiclib.Library(str(tmp_path / "library.sqlite"))
    for name, title in (("a", "Zed"), ("b", "Alpha"), ("c", "Mid")):
        lib.put(Track(path=f"/m/{name}.flac", title=title, added=5))
    lib.db.commit()
    hide = ["/m/a.flac", "/m/b.flac", "/m/gone.flac", "/m/a.flac"]
    assert lib.hide(hide, now_ns=7) == 3 and lib.hide(hide[:1], now_ns=8) == 0
    assert [t.path for t in lib.tracks()] == ["/m/c.flac"]
    assert [t.path for t in lib.hidden()] == ["/m/b.flac", "/m/gone.flac", "/m/a.flac"], "by title"
    assert lib.hidden()[0].title == "Alpha"
    lib.rename_path("/m/a.flac", "/m/a2.flac")
    assert lib.hidden_paths() == ["/m/a2.flac", "/m/b.flac", "/m/gone.flac"], "the hidden list follows a rename"
    assert lib.unhide(["/m/b.flac", "/m/none.flac"]) == 1
    assert [t.path for t in lib.tracks()] == ["/m/b.flac", "/m/c.flac"]
    c = next(t for t in lib.tracks() if t.path == "/m/c.flac")
    assert lib.add_play(c, 1_700_000_000.0, 60.0)
    assert lib.forget(["/m/c.flac", "/m/a2.flac"]) == 3, "two tracks and a hidden row"
    assert [t.path for t in lib.tracks()] == ["/m/b.flac"] and lib.hidden_paths() == ["/m/gone.flac"]
    assert len(lib.plays()) == 1, "the play history stays"
    lib.close()


def test_a_deleted_song_leaves_the_queue_and_the_player_state():
    songs = [Song(path=f"/q/{n}.flac", title=str(n), album="A", track=n) for n in range(1, 7)]
    q = PlayQueue(songs, [s.path for s in songs], seed=1)
    q.start("/q/2.flac")
    q.next()
    q.add_to_queue(["/q/5.flac", "/q/1.flac"])
    # two in the library and in the list, one queued, one before the current song and one after it
    assert q.forget(["/q/2.flac", "/q/5.flac"]) == 7
    assert q.current == "/q/3.flac" and q.pos == 0 and q.up_next() == ["/q/1.flac", "/q/4.flac", "/q/6.flac"]
    # the song playing stays the current one until the player moves on, then goes too
    q.forget(["/q/3.flac"])
    assert q.current == "/q/3.flac" and q.next() == "/q/1.flac"
    q.forget(["/q/3.flac"])
    assert q.order[:q.pos + 1] == ["/q/1.flac"] and q.previous() is None
    assert "/q/3.flac" not in q.context and "/q/3.flac" not in [s.path for s in q.library]
    st = playerstate.PlayerState.from_json({"liked": ["/m/a.flac"], "disliked": ["/m/b.flac"],
                                            "labels": {"song": {"/m/a.flac": "#ff3b30"}},
                                            "playlists": [{"id": "p", "name": "P", "created": 1.0,
                                                           "songs": ["/m/a.flac"]}],
                                            "last": {"path": "/m/a.flac", "position": 3.0}})
    assert st.forget_song("/m/a.flac") and not st.forget_song("/m/x.flac")
    assert st.liked == [] and st.labels == {} and st.last_path == "" and st.disliked == ["/m/b.flac"]
    assert st.playlists[0]["songs"] == ["/m/a.flac"], "a playlist shows it as missing"


def test_deleting_songs_takes_their_own_lyrics_and_folders_left_empty(tmp_path):
    folder = os.environ[trash.TRASH_ENV]
    root = tmp_path / "Music"
    album = root / "Artist" / "Album"
    for n in ("01 A.flac", "01 A.lrc", "01 A.txt", "02 B.flac", "02 B.mp3", "02 B.lrc", "cover.jpg"):
        write(album / n, n)
    single = root / "Single"
    only = write(single / "Only.flac")
    write(single / ".DS_Store")
    loose = write(root / "Loose.flac")
    a, b = str(album / "01 A.flac"), str(album / "02 B.flac")
    out = trash.delete_songs([a, b, only, loose, a], [str(root)])
    assert out.moved == [a, b, only, loose] and out.refused == []
    assert out.sidecars == [str(album / "01 A.lrc"), str(album / "01 A.txt")], "02 B.lrc stays with 02 B.mp3"
    assert out.folders == [str(single)], "a library folder itself is never moved"
    assert sorted(os.listdir(album)) == ["02 B.lrc", "02 B.mp3", "cover.jpg"]
    assert root.is_dir() and not single.exists()
    files = sorted(os.listdir(os.path.join(folder, "files")))
    assert files == ["01 A.flac", "01 A.lrc", "01 A.txt", "02 B.flac", "Loose.flac", "Only.flac", "Single"]
    # nothing to move when the song is gone already: the library forgets it all the same
    again = trash.delete_songs([a], [str(root)])
    assert again.moved == [a] and again.refused == []


def test_songs_the_system_refuses_are_named_and_the_others_go(tmp_path):
    a, b = write(tmp_path / "Music" / "A" / "a.flac"), write(tmp_path / "Music" / "A" / "b.flac")

    def move(path):
        if path == a:
            raise OSError(errno.EROFS, "Read-only file system", path)
        return trash.move_to_trash(path)

    out = trash.delete_songs([a, b], [str(tmp_path / "Music")], move=move)
    assert out.moved == [b] and out.refused == [(a, "Read-only file system")]
    assert os.path.exists(a) and not os.path.exists(b) and out.folders == []


def test_a_song_the_player_holds_is_let_go_of_first(tmp_path):
    """On Windows a file the engine's FFmpeg has open cannot be moved: the refusal asks the
    release hooks (the engines' since 2.5) to let go of it, then the move is tried again."""
    song = write(tmp_path / "Music" / "A" / "held.flac")
    held = {"on": True, "asked": 0, "taken_up": 0}

    def hook(path):
        if path != song or not held["on"]:
            return None
        held["on"] = False
        held["asked"] += 1
        return lambda: held.__setitem__("taken_up", held["taken_up"] + 1)

    check = embed.add_in_use_check(lambda p: p == song and held["on"])
    hook_id = embed.add_release_hook(hook)
    try:
        out = trash.delete_songs([song], [str(tmp_path / "Music")])
    finally:
        embed.remove_in_use_check(check)
        embed.remove_release_hook(hook_id)
    assert out.moved == [song] and held == {"on": False, "asked": 1, "taken_up": 1}
    assert not os.path.exists(song) and out.folders == [os.path.dirname(song)]


def test_the_texts_have_their_japanese():
    from realhires import i18n

    i18n.set_language("日本語")
    try:
        for text in ("Delete Song…", "Delete Album…", "Remove from Library", "Hidden songs", "Bring Back",
                     trash.RECYCLE_BIN, trash.TRASH):
            assert i18n.tr(text) != text, text
        for text in trash.MESSAGES:
            assert i18n.tr_text(text) != text, text
    finally:
        i18n.set_language("English")


def _gui():
    from test_player_gui import _gui_available, _has_miniaudio
    return _gui_available() and _has_miniaudio()


@needs_ffmpeg
@pytest.mark.skipif(not _gui(), reason="needs Tkinter, miniaudio and a display")
def test_deleting_and_removing_songs_in_the_player(tmp_path):
    """The Tk player at 1024 x 768 with the null audio backend: the song and album menus,
    the question naming the songs, deleting the song playing (playback moves on, its lyrics
    go, the library forgets it, its like and label go, the playlist shows it as missing,
    the history keeps it), the Delete key, Delete Album… emptying the album's folder and
    leaving its page, a refused song named in a message, Remove from Library and Settings
    → Library's Bring Back."""
    from player_library import make_library
    from test_player_gui import run_script

    lib = make_library(tmp_path, seconds=4, mp3=False)
    from realhires import settings

    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    cfg.analyse_moods = False
    cfg.theme = "Light"
    settings.save(cfg, str(tmp_path / "settings.json"))
    bin_folder = str(tmp_path / "trash")
    env = dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
               REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
               REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
               REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_AUDIO_BACKEND="null",
               REALHIRES_NO_ANIMATION="1", REALHIRES_TRASH=bin_folder)
    body = f"""
LIB = {json.dumps(lib)}
BIN = {bin_folder!r}
import errno
import tkinter as tk
from realhires import player_delete, player_gui, trash
from realhires.player_pages import album_menu
root = tk.Tk()
root.geometry("1024x700")
def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)
root.report_callback_exception = fail
asked, warned, answer = [], [], [True]
player_delete.messagebox.askyesno = lambda title, text, **k: (asked.append((title, text)), answer[0])[1]
player_delete.messagebox.showwarning = lambda title, text, **k: warned.append((title, text))
app = player_gui.PlayerApp(root)
SONGS = LIB["songs"]

def wait(cond, then, timeout=60.0, what="", start=None):
    start = start or time.monotonic()
    if cond():
        return root.after(50, then)
    assert time.monotonic() - start < timeout, "timed out: " + what
    root.after(100, lambda: wait(cond, then, timeout, what, start))

def labels(m):
    return [m.entrycget(i, "label") for i in range(m.index("end") + 1) if m.type(i) not in ("separator", "tearoff")]

def invoke(m, text):
    i = next(i for i in range(m.index("end") + 1) if m.type(i) not in ("separator", "tearoff")
             and m.entrycget(i, "label") == text)
    m.invoke(i)

def album(title):
    return next(a for a in app.albums if a["title"] == title)

STATE = {{}}

def loaded():
    glacier = SONGS["Glacier Song"]
    app.toggle_like(glacier)
    app.toggle_like(SONGS["First Light"])
    app.set_label("song", glacier, "#ff3b30")
    pid = app.new_playlist([glacier, SONGS["First Light"]], name="Keep", open_page=False)
    STATE["pid"] = pid
    m = app.song_menu(app.by_path[glacier])
    assert labels(m)[-2:] == ["Remove from Library", "Delete Song…"], labels(m)
    am = album_menu(app, album("Northern Lights"))
    assert "Remove from Library" in labels(am) and "Delete Album…" in labels(am), labels(am)
    nl = album("Northern Lights")
    app.play_list(nl["tracks"], 1, "Northern Lights")  # Glacier Song
    wait(lambda: app.engine.playing and app.engine.position() > 1.3, playing, what="playback")

def playing():
    glacier = SONGS["Glacier Song"]
    assert app.current == glacier
    invoke(app.song_menu(app.by_path[glacier]), "Delete Song…")
    title, text = asked[-1]
    assert title == "Delete Song" and "Glacier Song" in text and trash.bin_name() in text, asked
    # the player let go of it at once and moved on to the next song, still playing
    assert app.current == SONGS["Midnight Sun"] and app.engine.playing, app.current
    assert glacier not in app.queue.order and glacier not in app.queue.up_next()
    wait(lambda: app.delete_last is not None, deleted, what="the deletion")

def deleted():
    glacier = SONGS["Glacier Song"]
    lrc = os.path.splitext(glacier)[0] + ".lrc"
    assert app.delete_last.moved == [glacier] and app.delete_last.sidecars == [lrc], app.delete_last
    assert not os.path.exists(glacier) and not os.path.exists(lrc)
    folder = os.path.dirname(glacier)
    assert os.path.exists(os.path.join(folder, "cover.png")), "the cover stays"
    files = os.listdir(os.path.join(BIN, "files"))
    assert sorted(files) == sorted([os.path.basename(glacier), os.path.basename(lrc)]), files
    assert glacier not in app.by_path and glacier not in [t.path for t in app.lib.tracks()]
    assert not app.is_liked(glacier) and app.is_liked(SONGS["First Light"])
    assert app.label_of("song", glacier) is None
    rows = app.playlist_tracks(STATE["pid"])
    assert [getattr(r, "missing", False) for r in rows] == [True, False], "shown as missing"
    assert glacier in [p.path for p in app.lib.plays()], "the play history stays"
    assert len(app.page("library").newest) >= 1
    # the Delete key in a song list asks too (answered No: nothing happens)
    answer[0] = False
    app.open_album(album("City Rain"))
    root.update()
    table = app.page("album").table
    assert "<Key-Delete>" in table.canvas.bind(), table.canvas.bind()
    table.select(0)
    n = len(asked)
    table._delete_key()
    assert len(asked) == n + 1 and "Umbrella Weather" in asked[-1][1], asked[-1]
    assert os.path.exists(SONGS["Umbrella Weather"]) and app.delete_last.moved == [glacier]
    # Delete Album… from the album page's "…" menu: the folder left empty goes too
    answer[0] = True
    small = album("Small Hours")
    STATE["small"] = os.path.dirname(small["tracks"][0].path)
    os.remove(os.path.join(STATE["small"], "cover.png"))
    app.open_album(small)
    root.update()
    assert app.page_name == "album"
    app.delete_last = None
    invoke(album_menu(app, small), "Delete Album…")
    title, text = asked[-1]
    assert title == "Delete Album" and "Small Hours" in text and "Blue Kettle" in text and "Porch Lamp" in text
    wait(lambda: app.delete_last is not None, album_gone, what="the album")

def album_gone():
    small = STATE["small"]
    assert not os.path.exists(small) and app.delete_last.folders == [small], app.delete_last
    assert os.path.isdir(os.path.join(BIN, "files", "Small Hours"))
    assert "Small Hours" not in [a["title"] for a in app.albums]
    assert app.page_name != "album", "its page was left"
    # a song the system refuses is named in a message, the other still goes
    taxi, train = SONGS["Taxi Lights"], SONGS["Last Train Home"]
    real = trash.move_to_trash
    def move(path, now=None):
        if path == taxi:
            raise OSError(errno.EROFS, "Read-only file system", path)
        return real(path, now)
    trash.move_to_trash = move
    app.delete_last = None
    assert app.delete_songs([app.by_path[taxi], app.by_path[train]], confirm=False)
    wait(lambda: app.delete_last is not None, refused, what="the refusal")

def refused():
    taxi, train = SONGS["Taxi Lights"], SONGS["Last Train Home"]
    assert warned and "Taxi Lights" in warned[-1][1] and "Read-only file system" in warned[-1][1], warned
    assert "Last Train Home" not in warned[-1][1]
    assert os.path.exists(taxi) and not os.path.exists(train)
    assert taxi in app.by_path and train not in app.by_path
    # Remove from Library: the file stays, the song is hidden until Settings brings it back
    carrier = SONGS["Carrier Wave"]
    invoke(app.song_menu(app.by_path[carrier]), "Remove from Library")
    assert os.path.exists(carrier) and carrier not in app.by_path
    assert app.lib.hidden_paths() == [carrier]
    app.show_page("settings", group="Library")
    root.update()
    page = app.page("settings")
    assert list(page.hidden_buttons) == [carrier], page.hidden_buttons
    page.hidden_buttons[carrier].command()
    wait(lambda: carrier in app.by_path and not app.library_busy(), back, what="Bring Back")

def back():
    assert app.lib.hidden_paths() == []
    root.update()
    page = app.page("settings")
    assert page.hidden_buttons == {{}}
    print("OK")
    root.destroy()

wait(lambda: len(app.tracks) == 11 and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)
