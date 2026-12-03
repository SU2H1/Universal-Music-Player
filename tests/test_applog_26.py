"""The 2.6 to-do item 12, the error log (docs/player-spec.md, "12. An error log for finding
and fixing problems"): realhires/applog.py writes one file per day into logs/ in the data
folder, removes the oldest after 14 days or above 20 MB, hides keys and tokens, and the
failures of playback, the scan, Fix, the mood and loudness measurements and the network
services are written with their whole text; the CLI's --log FILE; and in the Tk player
Settings → Show Log… (the window that follows the log, its level filter, Copy and Open Log
Folder) and Copy Diagnostic Information, headless.  The Rust core is checked against
Python's answers by rust/crates/core/tests/applog_vectors.rs (python_applog.json); the
Rust app's test is `player::tests::log_26_show_log_and_copy_diagnostic_information`."""

import datetime
import json
import os
import re
import shutil
import subprocess
import sys
import threading

import pytest

from realhires import applog, moods, replaygain
from realhires.player import ManualOutput, Player, SongInfo

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")


@pytest.fixture
def logs(tmp_path):
    """The log written to tmp_path/logs for the test (nothing is written otherwise)."""
    where = str(tmp_path / "logs")
    applog.use_folder(where)
    yield where
    applog.stop()


def entries(where):
    return applog.read_entries(where, 10_000)


def junk(tmp_path, name="broken.flac"):
    path = tmp_path / name
    path.write_bytes(b"fLaC" + bytes(range(256)) * 40)
    return str(path)


# ------------------------------------------------------------------ the format ---
def test_rust_vectors_hold_pythons_answers(tmp_path):
    out = tmp_path / "applog.json"
    subprocess.run([sys.executable, os.path.join(ROOT, "rust", "tools", "gen_applog_vectors.py"), str(out)],
                   check=True, capture_output=True)
    committed = os.path.join(ROOT, "rust", "crates", "core", "tests", "python_applog.json")
    with open(out, encoding="utf-8") as a, open(committed, encoding="utf-8") as b:
        assert json.load(a) == json.load(b), "run rust/tools/gen_applog_vectors.py"


def test_an_entry_is_written_and_read_back_whole(logs):
    when = datetime.datetime(2026, 12, 2, 23, 46, 43, 123999)
    text = "first line\r\nsecond line\n\n    indented\tline\nlast"
    path = applog.log(applog.ERROR, "Play Back", text, now=when)
    assert path == os.path.join(logs, "2026-12-02.log")
    with open(path, encoding="utf-8") as f:
        raw = f.read()
    assert raw == ("2026-12-02 23:46:43.123 ERROR   play-back: first line\n    second line\n    \n"
                   "        indented\tline\n    last\n")
    (e,) = applog.parse(raw)
    assert (e.time, e.level, e.source) == ("2026-12-02 23:46:43.123", "ERROR", "play-back")
    assert e.message == "first line\nsecond line\n\n    indented\tline\nlast", "the whole text comes back"
    assert e.text() + "\n" == raw
    # an unknown level is INFO; a text far too long keeps its start and its end
    applog.log("DEBUG", "x", "y" * 70_000 + "END", now=when)
    last = entries(logs)[-1]
    assert last.level == "INFO" and last.message.endswith("END") and "characters left out" in last.message


def test_keys_tokens_and_the_authorization_header_are_never_written(logs):
    # the made-up secrets are put together at run time, so secret scanners do not take this
    # test for a leaked password
    pw, key, bearer, cookie, tok, word = (x + "9" for x in ("pw", "K12", "T45", "S78", "T00", "P11"))
    applog.error("lyrics", f"GET https://user:{pw}@lrclib.net/api/get?api_key={key}&track_name=Song failed\n"
                           f"Authorization: Bearer {bearer}\nCookie: session={cookie}\n"
                           f'{{"token": "{tok}", "pass' f'word": "{word}", "title": "Song"}}')
    with open(os.path.join(logs, applog.file_name(datetime.date.today())), encoding="utf-8") as f:
        raw = f.read()
    for secret in (pw, key, bearer, cookie, tok, word):
        assert secret not in raw.replace("password", ""), secret
    assert "track_name=Song" in raw and '"title": "Song"' in raw, "the rest stays"
    assert raw.count(applog.HIDDEN) == 6


def test_one_file_per_day_the_oldest_removed_after_14_days_or_above_20_mb(logs):
    os.makedirs(logs)
    today = datetime.date.today()
    for back in (20, 14, 13, 1):
        day = today - datetime.timedelta(days=back)
        with open(os.path.join(logs, applog.file_name(day)), "w") as f:
            f.write("x\n")
    with open(os.path.join(logs, "notes.txt"), "w") as f:
        f.write("not a log\n")
    applog.info("app", "today")
    names = sorted(os.listdir(logs))
    keep = [applog.file_name(today - datetime.timedelta(days=b)) for b in (13, 1, 0)]
    assert names == sorted(keep + ["notes.txt"]), "the days before the last 14 go, other files stay"
    # above 20 MB in all: the oldest go (never today's)
    for back in (3, 2):
        with open(os.path.join(logs, applog.file_name(today - datetime.timedelta(days=back))), "wb") as f:
            f.truncate(11 * 1024 * 1024)
    gone = applog.prune(logs, today)
    assert gone == [applog.file_name(today - datetime.timedelta(days=13)),
                    applog.file_name(today - datetime.timedelta(days=3))]
    assert applog.to_remove([(applog.file_name(today), 30 * 1024 * 1024)], today) == []
    # a new day starts a new file
    tomorrow = datetime.datetime.combine(today + datetime.timedelta(days=1), datetime.time(0, 0, 1))
    assert applog.log(applog.INFO, "app", "next day", now=tomorrow).endswith(applog.file_name(tomorrow.date()))


def test_nothing_is_written_until_a_program_asks(tmp_path):
    applog.stop()
    assert applog.error("scan", "x") is None and not os.path.exists(tmp_path / "logs")


# ------------------------------------------------- failures with their whole text ---
@needs_ffmpeg
def test_a_song_that_cannot_be_played_is_logged_with_ffmpegs_whole_output(tmp_path, logs):
    bad = junk(tmp_path)
    out = ManualOutput()
    p = Player(out)
    p.play(bad, info=SongInfo(bad, 44100, 2, 1.0))
    events = []
    for _ in range(500):
        out.pull(1000)
        events += p.poll()
        if any(e[0] == "error" for e in events):
            break
        threading.Event().wait(0.01)
    p.close()
    (err,) = [e for e in events if e[0] == "error"]
    (logged,) = [e for e in entries(logs) if e.source == "playback"]
    # 2.6 (1z): the app shows one sentence; the entry (whose time the event carries) holds
    # FFmpeg's own words, all of them
    assert logged.level == "ERROR" and logged.message.startswith(f"{os.path.abspath(bad)}: {err[2]}")
    assert err[3] == logged.time
    said = logged.message.split("\nFFmpeg said:\n", 1)[1]
    assert len(said.splitlines()) > 1 and "Error opening input file" in said, said


@needs_ffmpeg
def test_mood_and_loudness_failures_are_logged_with_their_whole_text(tmp_path, logs):
    from realhires.musiclib import Track

    bad = junk(tmp_path)
    st = os.stat(bad)
    track = Track(path=bad, size=st.st_size, mtime_ns=st.st_mtime_ns, duration=60.0)
    store = moods.MoodStore(str(tmp_path / "library.sqlite"))
    assert moods.run_analysis([track], store, pause=0) == (0, 1)
    store.close()
    (mood,) = [e for e in entries(logs) if e.source == "moods"]
    with pytest.raises(moods.MoodError) as exc:
        moods.analyse_file(bad, 60.0)
    # FFmpeg names its objects by their address: "@ 0x55d0..." on Linux, "@ 000001ff..." on Windows
    addresses = re.compile(r"@ (?:0x)?[0-9a-fA-F]+\]")
    assert mood.level == "ERROR"
    assert addresses.sub("@ ADDR]", mood.message) == addresses.sub("@ ADDR]", applog.clean_message(f"{bad} could not be analysed: {exc.value}"))
    assert "\n" in str(exc.value) or len(str(exc.value)) > 40, "FFmpeg's output is in it"
    if replaygain.meter().present:
        loud = replaygain.LoudnessStore(str(tmp_path / "library.sqlite"))
        assert replaygain.run_measurement([track], loud, pause=0)[2] == 1
        loud.close()
        (entry,) = [e for e in entries(logs) if e.source == "loudness"]
        assert entry.message.startswith(f"{bad} could not be measured: The song could not be measured: ")
        assert entry.message.count("\n") >= 1, "with the whole of FFmpeg's output"


@needs_ffmpeg
def test_a_fix_that_ffmpeg_refuses_is_logged_with_ffmpegs_whole_output(tmp_path, logs):
    from realhires import fix

    bad = junk(tmp_path)
    plan = fix.FixPlan(source=bad, target_rate=44100, target_bits=16, resample=False, output=str(tmp_path / "out.flac"),
                       codec="flac", sample_fmt="s16", replace_original=False, description="16/44.1")
    outcome = fix.run_fix(plan)
    assert not outcome.ok and outcome.message.startswith("FFmpeg failed: ")
    (entry,) = [e for e in entries(logs) if e.source == "fix"]
    assert entry.level == "ERROR" and entry.message.startswith(f"{bad} could not be converted: FFmpeg failed")
    assert outcome.message[len("FFmpeg failed: "):] in entry.message


def test_network_failures_and_retries_are_logged_without_the_users_details(logs):
    from realhires import coverart, lyrics, musicbrainz, places

    clock = [0.0]

    def busy(url, headers, timeout):
        assert "Authorization" not in headers
        return 503, {}, b""

    client = lyrics.LrclibClient("https://lrclib.example", transport=busy, min_interval=0, clock=lambda: clock[0],
                                 sleep=lambda s: clock.__setitem__(0, clock[0] + s))
    with pytest.raises(lyrics.LyricsError):
        client.request("/api/get", {"track_name": "Song"})
    mb = musicbrainz.MusicBrainzClient("https://mb.example", transport=lambda u, h, t: (400, {}, b'{"error": "bad"}'),
                                       min_interval=0, clock=lambda: clock[0], sleep=lambda s: None)
    with pytest.raises(musicbrainz.MusicBrainzError):
        mb.request("release", [("query", "x")])
    art = coverart.CoverArtClient("https://caa.example", download=lambda u, h, t, m: (500, {}, b""))
    with pytest.raises(coverart.CoverArtError):
        art.front("0000")
    geo = places.GeoClient("https://geo.example/json/?key=SECRETKEY", transport=lambda u, h, t: (403, {}, b""),
                           min_interval=0, clock=lambda: clock[0], sleep=lambda s: None)
    with pytest.raises(places.PlaceError):
        geo.lookup()
    got = entries(logs)
    by = {}
    for e in got:
        by.setdefault(e.source, []).append(e)
    assert [e.level for e in by["lyrics"]] == ["WARNING"] * 3 + ["ERROR"], "each retry, then the failure"
    assert "the server is busy; trying again in" in by["lyrics"][0].message
    assert by["lyrics"][-1].message.startswith("No answer from lrclib.example after 4 attempts")
    assert by["musicbrainz"][-1].message == "mb.example refused the request (HTTP 400: bad)."
    assert by["coverart"][-1].message == "caa.example could not send the picture (HTTP 500)."
    assert by["location"][-1].message == "geo.example refused the request (HTTP 403)."
    raw = "".join(open(os.path.join(logs, n), encoding="utf-8").read() for n in applog.log_files(logs))
    assert "SECRETKEY" not in raw


@pytest.mark.filterwarnings("ignore::pytest.PytestUnhandledThreadExceptionWarning")
def test_a_stopped_thread_and_a_vst_check_are_logged(tmp_path, logs):
    from realhires import vsthost

    applog.install_hooks()

    def boom():
        raise RuntimeError("the worker broke")

    t = threading.Thread(target=boom, name="worker-test")
    t.start()
    t.join()
    with pytest.raises(vsthost.VstError):
        vsthost.probe(str(tmp_path / "missing.dll"))
    got = entries(logs)
    (thread,) = [e for e in got if e.source == "thread"]
    assert thread.message.startswith("The thread worker-test stopped: Traceback") and "RuntimeError: the worker broke" \
        in thread.message
    (vst,) = [e for e in got if e.source == "vst"]
    assert vst.level == "WARNING" and "did not pass the check" in vst.message


def test_start_facts_and_diagnostic_information(logs):
    t = applog.start_app("USB DAC")
    t.join(30)
    (start,) = [e for e in entries(logs) if e.source == "app"]
    lines = start.message.split("\n")
    import platform

    from realhires import APP_NAME, __version__

    assert lines[0] == f"Started {APP_NAME} {__version__} (Python version on Python {platform.python_version()})"
    assert lines[1].startswith("System: ") and lines[2].startswith("FFmpeg: ") and lines[3] == "Sound output: USB DAC"
    applog.error("scan", "first\nsecond")
    text = applog.diagnostic_text("")
    assert text.startswith(f"{APP_NAME} {__version__} (") and "\nSystem: " in text and "\nFFmpeg: " in text
    assert "Sound output: System default" in text and f"Log folder: {applog.folder()}" in text
    assert "Last errors (1, the newest last):" in text and text.endswith("ERROR   scan: first\n    second\n")


# --------------------------------------------------------------------- the CLI ---
@needs_ffmpeg
def test_cli_log_file(tmp_path):
    os.makedirs(tmp_path / "music")
    bad = junk(tmp_path / "music")
    logfile = tmp_path / "out" / "run.log"
    env = dict(os.environ, PYTHONPATH=ROOT)
    proc = subprocess.run([sys.executable, "-m", "realhires", "--no-settings", "--no-cache", "-j", "1", "--log",
                           str(logfile), str(tmp_path / "music")], capture_output=True, text=True, env=env, cwd=ROOT)
    plain = subprocess.run([sys.executable, "-m", "realhires", "--no-settings", "--no-cache", "-j", "1",
                            str(tmp_path / "music")], capture_output=True, text=True, env=env, cwd=ROOT)
    assert proc.stdout.replace(str(logfile), "") == plain.stdout, "the terminal output stays the same"
    got = applog.parse(logfile.read_text(encoding="utf-8"))
    assert [e.source for e in got] == ["app", "scan"]
    assert got[0].message.startswith("Started ") and "(command line, Python version)" in got[0].message
    assert got[0].message.endswith("Arguments: --no-settings --no-cache -j 1 --log "
                                   f"{logfile} {tmp_path / 'music'}")
    assert got[1].level == "ERROR" and got[1].message.startswith(f"{bad} could not be analysed: ")
    # the Rust command-line tool writes the same entries (when it is built)
    rust = os.environ.get("REALHIRES_RUST_CLI") or os.path.join(ROOT, "rust", "target", "release",
                                                                 "realhires" + (".exe" if os.name == "nt" else ""))
    if os.path.isfile(rust):
        rlog = tmp_path / "rust.log"
        subprocess.run([rust, "--no-settings", "--no-cache", "-j", "1", "--log", str(rlog), str(tmp_path / "music")],
                       capture_output=True, text=True, env=env)
        rgot = applog.parse(rlog.read_text(encoding="utf-8"))
        assert [e.source for e in rgot] == ["app", "scan"]
        assert "(command line, Rust version)" in rgot[0].message
        assert [(e.level, e.source, e.message) for e in rgot[1:]] == [(e.level, e.source, e.message) for e in got[1:]]


# ---------------------------------------------------------- the Tk player's part ---
def _gui_ok():
    from test_player_gui import _gui_available, _has_miniaudio

    return _gui_available() and _has_miniaudio()


@pytest.mark.skipif(not _gui_ok(), reason="needs Tkinter, a display and miniaudio")
def test_show_log_and_copy_diagnostic_information_in_settings(tmp_path):
    from test_player_gui import run_script

    from realhires import settings

    cfg = settings.Settings()
    cfg.analyse_moods = False
    cfg.output_device = "Test Device"
    settings.save(cfg, str(tmp_path / "settings.json"))
    logs = tmp_path / "logs"
    env = dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
               REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
               REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
               REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_TABS=str(tmp_path / "tabs"),
               REALHIRES_LOGS=str(logs), REALHIRES_AUDIO_BACKEND="null", REALHIRES_NO_ANIMATION="1")
    body = r"""
import tkinter as tk
from realhires import applog, i18n, player_gui
from realhires.i18n import tr
root = tk.Tk()
root.geometry("1024x768+0+0")
def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)
root.report_callback_exception = fail
applog.use_folder()
applog.error("playback", "/music/a.flac: FFmpeg could not decode this file.\nFFmpeg said:\n[flac] invalid sync code")
applog.warning("lyrics", "/api/get: the server is busy; trying again in 1.0 s")
applog.info("vst", "The VST plugin /x.so passed the check: Gain by SU2H1")
app = player_gui.PlayerApp(root)
opened = []
app.folder_opener = opened.append

def press(b):
    b.event_generate("<Enter>")
    b.event_generate("<ButtonRelease-1>", x=4, y=4)

app.show_page("settings")
root.update()
page = app.pages["settings"]
# About, Show Log… and Copy Diagnostic Information under the group list, all on the screen
for b, text in ((page.about_btn, tr("About {app}", app=player_gui.APP_NAME)), (page.log_btn, "Show Log…"),
                (page.diag_btn, "Copy Diagnostic Information")):
    assert b.winfo_ismapped() and b.text == text, text
    assert b.winfo_rooty() + b.winfo_height() <= root.winfo_rooty() + root.winfo_height(), text
assert page.about_btn.winfo_rooty() < page.log_btn.winfo_rooty() < page.diag_btn.winfo_rooty()
# Copy Diagnostic Information
press(page.diag_btn)
root.update()
text = root.clipboard_get()
assert text.startswith(f"{player_gui.APP_NAME} {player_gui.__version__} (Python version") and "\nSystem: " in text
assert "\nFFmpeg: " in text and "Sound output: Test Device" in text and f"Log folder: {applog.folder()}" in text
assert "Last errors (1, the newest last):" in text and "[flac] invalid sync code" in text
assert page.diag_btn.text == tr("Copied"), "it says so for a moment"
# Show Log…: the entries as the files hold them, the newest last
press(page.log_btn)
root.update()
w = app.log_window
assert w is not None and w.win.winfo_ismapped() and w.win.title() == "Log"
shown = w.text.get("1.0", "end-1c")
assert shown == applog.entries_text(applog.read_entries()), shown
assert shown.count("\n") == 5 and "    FFmpeg said:" in shown
assert w.text.tag_ranges("ERROR") and w.text.tag_ranges("WARNING")
assert app.show_log() is w, "one window at a time"
# it follows the log as it grows (either app writes to the same files)
applog.error("scan", "/music/b.flac could not be analysed: ffmpeg decode failed: one\ntwo")
assert w.poll() == 1
assert w.text.get("1.0", "end-1c").endswith(
    "ERROR   scan: /music/b.flac could not be analysed: ffmpeg decode failed: one\n    two\n")
# the level filter
w.set_filter("Errors")
assert [ln[24:31].strip() for ln in w.text.get("1.0", "end-1c").splitlines() if ln[:4].isdigit()] == ["ERROR", "ERROR"]
w.set_filter("Warnings")
assert w.text.get("1.0", "end-1c").count("WARNING") == 1 and "INFO" not in w.text.get("1.0", "end-1c")
# Copy: the entries shown
copied = w.copy()
assert root.clipboard_get() == copied == applog.entries_text(applog.shown(applog.read_entries(), "Warnings"))
assert w.copy_b.text == tr("Copied")
w.set_filter("Everything")
# Open Log Folder
press(w.folder_b)
assert opened == [applog.folder()] and os.path.isdir(opened[0])
assert str(applog.folder()) in w.note.cget("text")
# Esc closes it, as its close button does
w.win.focus_force()
root.update()
w.win.event_generate("<Escape>")
root.update()
assert app.log_window is None and not w.win.winfo_exists()
w = app.show_log()
w.win.tk.eval(w.win.protocol("WM_DELETE_WINDOW"))
root.update()
assert app.log_window is None
# in Japanese
i18n.set_language("日本語")
w = app.show_log()
root.update()
assert w.win.title() == "ログ" and w.folder_b.text == "ログフォルダを開く"
w.close()
i18n.set_language("English")
app.quit()
print("OK")
"""
    run_script(tmp_path, body, env, timeout=180)
