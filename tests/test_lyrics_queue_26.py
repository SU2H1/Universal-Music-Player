"""2.6, item 1y: "Lyrics are being downloaded for the songs of the scan" no longer blocks
Get lyrics.  An app has one LRCLIB worker (realhires/lyricsqueue.py): the user's songs go
first, the scan's songs pause after the song in flight and carry on afterwards, through
the same client, never two requests at once; the scan's songs left count down to zero
whatever happens to them (saved, not found, skipped, failed, untagged, removed); × in the
player's sidebar stops only the lyrics, not the scan.  Against tests/test_lyrics.py's
FakeLrclib on 127.0.0.1, never lrclib.net."""

import os
import shutil
import threading
import time
from urllib.parse import parse_qs, urlsplit

import pytest

from realhires import lyrics
from realhires.lyricsqueue import LyricsQueue
from realhires.settings import Settings
from test_lyrics import FakeLrclib, lrclib, rec, tagged  # noqa: F401  (lrclib: the fixture)

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
SYNCED = "[00:01.00] la la"


def watch(fake: FakeLrclib) -> FakeLrclib:
    """Adds to a FakeLrclib: `order` (the track names asked for, as they arrive), `hold`
    (names whose request waits until they are taken out) and `fail` (names refused with
    HTTP 400, which makes the song FAILED at once)."""
    fake.order, fake.hold, fake.fail = [], set(), set()
    handler = fake.server.RequestHandlerClass
    answer = handler.do_GET

    def do_get(self):
        name = parse_qs(urlsplit(self.path).query).get("track_name", [""])[0]
        fake.order.append(name)
        end = time.monotonic() + 60
        while name in fake.hold and time.monotonic() < end:
            time.sleep(0.005)
        if name in fake.fail:
            return self._send(400, {"name": "Refused", "message": "refused on purpose", "statusCode": 400})
        return answer(self)

    handler.do_GET = do_get
    return fake


class Flight:
    """Wraps the clients' transport: how many requests were in flight at once (`most`),
    seen from the client's side, where an answer ends a request."""

    def __init__(self):
        self.lock = threading.Lock()
        self.busy = self.most = 0

    def wrap(self, real):
        def transport(url, headers, timeout):
            with self.lock:
                self.busy += 1
                self.most = max(self.most, self.busy)
            try:
                return real(url, headers, timeout)
            finally:
                with self.lock:
                    self.busy -= 1
        return transport


def until(cond, what, timeout=30.0):
    end = time.monotonic() + timeout
    while not cond():
        assert time.monotonic() < end, f"timed out waiting for {what}"
        time.sleep(0.01)


@pytest.fixture
def served(lrclib, monkeypatch):
    """The fake LRCLIB with `watch()`, and every client's transport counted by a Flight."""
    flight = Flight()
    monkeypatch.setattr(lyrics, "_urlopen", flight.wrap(lyrics._urlopen))
    lrclib.flight = flight
    return watch(lrclib)


def scan_songs(folder, fake):
    """The scan's songs: one found, one not found, one with an .lrc (skipped), one the server
    refuses (failed), one without tags, and one that is removed from the list."""
    folder.mkdir()
    band = dict(artist="Band", album="Scan")
    songs = [tagged(folder / "01 Alpha.flac", title="Alpha", **band),
             tagged(folder / "02 Beta.flac", title="Beta", **band),
             tagged(folder / "03 Gamma.flac", title="Gamma", **band),
             tagged(folder / "04 Broken.flac", title="Broken", **band),
             tagged(folder / "05 untagged.flac"),
             tagged(folder / "06 Gone.flac", title="Gone", **band)]
    (folder / "03 Gamma.lrc").write_text("[00:01.00] old\n", encoding="utf-8")
    fake.songs.append(rec("Alpha", artist="Band", album="Scan", synced=SYNCED))
    fake.fail.add("Broken")
    return songs


def mine(folder, *titles):
    folder.mkdir()
    return [tagged(folder / f"{t}.flac", title=t, artist="Me", album="Mine") for t in titles]


def settings_for(fake):
    cfg = Settings()
    cfg.lyrics_server = fake.url
    cfg.lyrics_search = False
    return cfg


@needs_ffmpeg
def test_the_users_songs_go_first_through_one_client_and_the_count_ends_at_zero(served, tmp_path):
    fake = served
    songs = scan_songs(tmp_path / "Scan", fake)
    u1, u2 = mine(tmp_path / "Mine", "Mine One", "Mine Two")
    cfg = settings_for(fake)
    clients = []

    def make(server):
        clients.append(server)
        return lyrics.LrclibClient(server)

    q = LyricsQueue(make_client=make)
    batch_events, job_events = [], []
    fake.hold.add("Alpha")
    b = q.new_batch(cfg, post=batch_events.append)
    for p in songs:
        assert q.add(b, p)
    assert not q.add(b, songs[0]), "a song is queued once"
    until(lambda: "Alpha" in fake.order, "Alpha's request")
    # the user's songs while Alpha is being looked up; a song taken off the list
    job = q.submit([u1, u2], cfg, post=job_events.append)
    assert q.remove(b, lambda p: p.endswith("06 Gone.flac")) == 1
    assert (b.total, b.done, b.left, b.paused) == (5, 0, 5, True)
    fake.hold.clear()
    until(lambda: not q.busy(), "the queue to empty")
    i = fake.order.index("Alpha")
    assert fake.order[i + 1:i + 3] == ["Mine One", "Mine Two"], fake.order
    assert sorted(fake.order[:i] + fake.order[i + 3:]) == ["Beta", "Broken"], fake.order  # Gamma skipped, no tags
    assert fake.flight.most == 1, "never two requests at once"
    assert clients == [fake.url], "one client for the user's songs and the scan's"
    assert (b.total, b.done, b.left, b.saved, b.not_found, b.paused) == (5, 5, 0, 1, 1, False)
    statuses = sorted(o.status for _, _, o in batch_events)
    assert statuses == sorted([lyrics.SYNCED, lyrics.NOT_FOUND, lyrics.SKIPPED, lyrics.FAILED, lyrics.NO_TAGS])
    assert [e[0] for e in job_events] == ["start", "done", "start", "done", "finished"]
    assert [e[1] for e in job_events[:4:2]] == [u1, u2] and job_events[-1] == ("finished", False)
    assert not job.stop.is_set()
    assert (tmp_path / "Scan" / "01 Alpha.lrc").read_text(encoding="utf-8") == SYNCED + "\n"
    q.close()


@needs_ffmpeg
def test_stop_ends_only_the_scans_lyrics_and_a_job_only_itself(served, tmp_path):
    fake = served
    songs = scan_songs(tmp_path / "Scan", fake)
    u1, u2, u3 = mine(tmp_path / "Mine", "Mine One", "Mine Two", "Mine Three")
    cfg = settings_for(fake)
    q = LyricsQueue()
    events = []
    fake.hold.add("Beta")
    b = q.new_batch(cfg, post=events.append)
    for p in songs:
        q.add(b, p)
    until(lambda: "Beta" in fake.order, "Beta's request")
    q.stop_batch(b)
    assert b.stopped and b.left == 1, "only the song in flight is left"
    assert not q.add(b, u1), "a stopped batch takes no songs"
    # a job stopped while its first song is in flight ends without its second song
    stop, job_events = threading.Event(), []
    fake.hold.add("Mine One")
    q.submit([u1, u2], cfg, stop=stop, post=job_events.append)
    fake.hold.discard("Beta")
    until(lambda: "Mine One" in fake.order, "Mine One's request")
    stop.set()
    fake.hold.clear()
    until(lambda: job_events[-1:] and job_events[-1][0] == "finished", "the stopped job")
    assert job_events[-1] == ("finished", True) and "Mine Two" not in fake.order
    # the queue goes on: a new job, and a new scan's batch
    done = []
    q.submit([u3], cfg, post=done.append)
    b2 = q.new_batch(cfg, post=events.append)
    q.add(b2, songs[1])  # Beta again
    until(lambda: not q.busy(), "the queue to empty")
    assert done[-1] == ("finished", False) and fake.order.count("Mine Three") == 1
    assert b.left == 0 and b2.left == 0 and b2.done == 1
    assert "Broken" not in fake.order, "nothing of the stopped batch after its song in flight"
    assert fake.flight.most == 1
    q.close()


# ----------------------------------------------------------------- the Tk player ---
def _gui_ok():
    from test_player_gui import _gui_available, _has_miniaudio
    return _gui_available() and _has_miniaudio()


@needs_ffmpeg
@pytest.mark.skipif(not _gui_ok(), reason="needs Tkinter, a display and miniaudio")
def test_get_lyrics_while_the_scan_downloads_lyrics_and_the_sidebar_stops_them(tmp_path):
    """The player: a scan with "Download lyrics while scanning", whose lyrics are held at
    their first song; the sidebar shows them on any page with ×; Get lyrics starts at once
    and goes first; the count ends at zero with songs skipped, failed and untagged; Get
    lyrics right after; × on another page stops the lyrics of a new scan, not the scan."""
    from test_player_gui import run_script
    from realhires import settings

    folder = tmp_path / "Scan"
    folder.mkdir()
    band = dict(artist="Band", album="Scan")
    for n, title in enumerate(("Alpha", "Beta", "Gamma", "Broken"), 1):
        tagged(folder / f"0{n} {title}.flac", title=title, **band)
    tagged(folder / "05 untagged.flac")
    (folder / "03 Gamma.lrc").write_text("[00:01.00] old\n", encoding="utf-8")
    u1, u2, u3 = mine(tmp_path / "Mine", "Mine One", "Mine Two", "Mine Three")
    cfg = settings.Settings()
    cfg.theme = "Light"
    cfg.jobs = 1  # the scan answers the songs in the list's order
    cfg.lyrics_while_scanning = True
    cfg.lyrics_search = False
    cfg.show_summary_popup = False
    cfg.analyse_moods = False
    settings.save(cfg, str(tmp_path / "settings.json"))
    env = dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
               REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
               REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_AUDIO_BACKEND="null",
               REALHIRES_LYRICS_INTERVAL="0", NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost")
    body = f"""
import tkinter as tk
from realhires import gui, lyrics, player_gui
from test_lyrics import FakeLrclib, rec
from test_lyrics_queue_26 import Flight, watch
fake = watch(FakeLrclib())
fake.songs.append(rec("Alpha", artist="Band", album="Scan", synced="[00:01.00] la la"))
fake.fail.add("Broken")
flight = Flight()
lyrics._urlopen = flight.wrap(lyrics._urlopen)
gui.LYRICS_SUMMARY_S = 1.5
SCAN, U1, U2, U3 = {str(folder)!r}, {u1!r}, {u2!r}, {u3!r}

def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)

def wait(cond, then, timeout=60.0, what="", start=None):
    start = start or time.monotonic()
    if cond():
        return root.after(50, then)
    assert time.monotonic() - start < timeout, "timed out: " + what
    root.after(50, lambda: wait(cond, then, timeout, what, start))

root = tk.Tk()
root.geometry("1024x740")
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
qc, side = app.qc, app.sidebar
qc.cfg.lyrics_server = fake.url
made = []
make = qc.lyrics_queue._make_client
qc.lyrics_queue._make_client = lambda server: made.append(server) or make(server)
fake.hold.add("Alpha")
qc._add_source(SCAN)
root.after(300, qc.start_scan)

def held():
    app.show_page("library")
    root.update()
    b = qc.scan_lyrics
    assert (b.total, b.left) == (5, 5), (b.total, b.left)
    assert qc.status_var.get().endswith("Lyrics: 0 saved, 0 not found, 5 to go"), qc.status_var.get()
    assert side.lyrics_row.winfo_ismapped() and side.lyrics_x.winfo_ismapped()
    assert side.lyrics_l.cget("text") == "Downloading lyrics: 0 of 5", side.lyrics_l.cget("text")
    # the row lies within the sidebar, at its bottom
    assert side.lyrics_row.winfo_rootx() + side.lyrics_row.winfo_width() <= side.winfo_rootx() + side.winfo_width()
    # Get lyrics right away: not refused, and the scan's songs wait for it
    d = app.get_lyrics([U1, U2])
    root.update()  # the window starts once Tk is idle
    assert d is not None and (d.running or d.outcomes), "the download started at once"  # (a fast runner may finish it already)
    assert "being downloaded" not in qc.status_var.get(), qc.status_var.get()
    print("Get lyrics started while the scan's lyrics were busy", flush=True)
    wait(lambda: "paused for your songs" in side.lyrics_l.cget("text"),
         lambda: (fake.hold.clear(), wait(lambda: not d.running and b.left == 0 and qc.queue.empty(),
                                          lambda: after(d), what="both downloads")),
         what="the paused text")

def after(d):
    b = qc.scan_lyrics
    i = fake.order.index("Alpha")
    assert fake.order[i + 1:i + 3] == ["Mine One", "Mine Two"], fake.order
    assert sorted(fake.order[:i] + fake.order[i + 3:]) == ["Beta", "Broken"], fake.order
    assert flight.most == 1, "never two requests at once"
    assert made == [fake.url], made
    assert (b.total, b.done, b.left, b.saved, b.not_found) == (5, 5, 0, 1, 1), (b.total, b.done, b.left)
    assert qc.status_var.get().endswith("Lyrics: 1 saved, 1 not found"), qc.status_var.get()
    assert len(d.outcomes) == 2
    root.update()
    wait(lambda: side.lyrics_l.cget("text") == "Lyrics: 1 saved, 1 not found", lambda: summary(d),
         what="the summary")

def summary(d):
    root.update()
    assert side.lyrics_row.winfo_ismapped() and not side.lyrics_x.winfo_ismapped(), "the summary has no ×"
    d.destroy()
    # Get lyrics at once after the scan, whose songs were skipped, failed and untagged
    d2 = app.get_lyrics([U3])
    root.update()
    assert d2 is not None and (d2.running or d2.outcomes)  # one song: a fast runner may finish it within update()
    wait(lambda: not d2.running, lambda: (d2.destroy(), second_scan()), what="Mine Three")

def second_scan():
    assert fake.order.count("Mine Three") == 1
    # x stops only the lyrics: a new scan whose lyrics are held at Beta, then x on another page
    fake.hold.add("Beta")
    qc.start_scan(force=True)
    wait(lambda: fake.order.count("Beta") == 2 and side.lyrics_x.winfo_ismapped(), press_x, what="Beta again")

def press_x():
    app.show_page("settings")
    root.update()
    scanner = qc.scanner
    side.lyrics_x.event_generate("<Button-1>", x=4, y=4)
    root.update()
    assert qc.scan_lyrics.stopped
    assert not scanner.stop_event.is_set(), "the scan goes on"
    assert not side.lyrics_x.winfo_ismapped() and side.lyrics_l.cget("text").startswith("Lyrics: ")
    fake.hold.clear()
    wait(lambda: not qc.scanning and qc.scan_lyrics.left == 0, ended, what="the second scan")

def ended():
    assert qc.status_var.get().startswith("Finished"), qc.status_var.get()
    assert fake.order.count("Broken") == 1, fake.order
    assert flight.most == 1
    wait(lambda: not side.lyrics_row.winfo_ismapped(), done, timeout=10, what="the row to go")

def done():
    print("OK")
    app.quit()

wait(lambda: not qc.scanning and qc.scan_lyrics is not None and qc.scan_lyrics.total == 5
     and "Alpha" in fake.order and side.lyrics_l.cget("text") == "Downloading lyrics: 0 of 5", held,
     what="the scan, Alpha's request and the sidebar's row")
root.mainloop()
"""
    run_script(tmp_path, body, env, timeout=180)
