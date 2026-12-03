"""2.6, item 1z: a playback error says what went wrong in a sentence (docs/player-spec.md,
"1z").  The classification (`realhires/playerror.py`, the same in Rust through
`python_playerror.json`), FLAC files of several kinds that play to their end, normal stops
that are never errors, songs that cannot be played (one sentence, FFmpeg's whole output in
the log), and in the Tk player the LCD's sentence, whose click opens Show Log at its entry.
The Rust app's tests are `audio::tests::playback_errors_26_flac_kinds_normal_stops_and_failures_in_a_sentence`
and `player::tests::playback_errors_26_a_sentence_in_the_lcd_opens_its_log_entry`."""

import json
import os
import shutil
import struct
import subprocess
import sys
import time

import numpy as np
import pytest

from realhires import applog, player, playerror as pe
from realhires.player import ManualOutput, Player, PlayerError

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")

# what FFmpeg 8 (the BtbN build the packages bundle) printed for a FLAC file it read no audio
# from; the user's LCD showed the middle of the line with "Task finished with error"
FFMPEG8 = (
    "[af#0:0 @ 0x559ae23fad40] Cannot determine format of input 0:0 after EOF\n"
    "[af#0:0 @ 0x559ae23fad40] Task finished with error: Invalid data found when processing input\n"
    "[aost#0:0/pcm_f32le @ 0x559ae23fa580] [enc:pcm_f32le @ 0x559ae23fab00] Could not open encoder before EOF\n"
    "[aost#0:0/pcm_f32le @ 0x559ae23fa580] Task finished with error: Invalid argument\n"
    "[out#0/f32le @ 0x559ae23f9980] Nothing was written into output file, because at least one of its streams "
    "received no packets.")
USERS_LINE = "[aost#0:0/pcm_f32le @ 000002d18ef69d40] Task finished with error: Invalid argument"


# ------------------------------------------------------------- classification ---
def test_every_kind_has_one_short_sentence():
    assert pe.KINDS == ("missing", "locked", "unsupported", "damaged", "device", "no-output", "ffmpeg")
    for kind in pe.KINDS:
        s = pe.sentence(kind)
        assert s.startswith("This song could not be played: ") and s.endswith(".") and len(s) < 75, s
    assert pe.sentence("nonsense") == pe.SENTENCES[pe.FFMPEG] == "This song could not be played: FFmpeg could not read it."


def test_classification_reads_what_ffmpeg_and_the_sound_output_said():
    c = pe.classify
    assert c(FFMPEG8) == pe.DAMAGED                      # the earlier lines say why
    assert c(USERS_LINE) == pe.FFMPEG                    # alone it names no cause
    assert c(USERS_LINE, exists=False) == pe.MISSING     # the file is gone, whatever FFmpeg said
    assert c("[in#0 @ 0x1] Error opening input: No such file or directory") == pe.MISSING
    assert c("Error opening input: Permission denied") == pe.LOCKED
    assert c("The process cannot access the file because it is being used by another process.") == pe.LOCKED
    assert c("Stream map '0:a:0' matches no streams.") == pe.UNSUPPORTED
    assert c("[aist#0:0/dsd_lsbf @ 0x1] Decoder (codec dsd_lsbf) not found for input stream #0:0") == pe.UNSUPPORTED
    assert c("[flac @ 0x1] invalid residual\n[flac @ 0x1] decode_frame() failed") == pe.DAMAGED
    # FFmpeg 8's FLAC frame threads: "patches welcome" because damage glued two frames together
    assert c("[flac @ 0x1] frame threads need one FLAC frame per packet\n"
             "Decoding error: Not yet implemented in FFmpeg, patches welcome") == pe.DAMAGED
    assert c("Error opening input: Input/output error") == pe.FFMPEG
    assert c("") == pe.FFMPEG
    # only ASCII letters are folded, as in Rust (a long s or a Kelvin sign stays what it is)
    assert c("PERMISSION DENIED") == pe.LOCKED and c("permiſsion denied") == pe.FFMPEG
    # the sound output
    assert c("No audio output device was found.", stage=pe.STAGE_DEVICE) == pe.NO_OUTPUT
    assert c("Sound output needs the miniaudio package, which is not installed (pip install miniaudio).",
             stage=pe.STAGE_DEVICE) == pe.NO_OUTPUT
    assert c("No sound output device could be opened (Device busy).", stage=pe.STAGE_DEVICE) == pe.DEVICE
    assert c("No such file or directory", stage=pe.STAGE_DEVICE) == pe.DEVICE
    # FFmpeg itself could not be run: the file is not to blame
    assert c("[Errno 2] No such file or directory: '/x/ffmpeg'", stage=pe.START) == pe.FFMPEG


def test_the_log_entry_holds_the_whole_output():
    text = pe.log_text("/m/a.flac", pe.DAMAGED, FFMPEG8 + "\n\n")
    assert text == "/m/a.flac: This song could not be played: the file is damaged.\nFFmpeg said:\n" + FFMPEG8
    assert pe.log_text("/m/a.flac", pe.MISSING, "  ") == "/m/a.flac: This song could not be played: the file is missing."
    assert pe.log_text("/m/a.flac", pe.DEVICE, "busy", pe.STAGE_DEVICE).endswith("\nThe sound output said:\nbusy")
    assert pe.log_text("/m/a.flac", pe.FFMPEG, "os error 2", pe.START).endswith("\nFFmpeg could not be started:\nos error 2")


def test_rust_vectors_hold_pythons_answers(tmp_path):
    out = tmp_path / "playerror.json"
    subprocess.run([sys.executable, os.path.join(ROOT, "rust", "tools", "gen_playerror_vectors.py"), str(out)],
                   check=True, capture_output=True)
    committed = os.path.join(ROOT, "rust", "crates", "core", "tests", "python_playerror.json")
    with open(out, encoding="utf-8") as a, open(committed, encoding="utf-8") as b:
        assert json.load(a) == json.load(b), "run rust/tools/gen_playerror_vectors.py"


def test_the_sentences_have_their_japanese():
    from realhires import i18n

    i18n.set_language("日本語")
    try:
        for kind in pe.KINDS:
            ja = i18n.tr_text(pe.sentence(kind))
            assert ja.startswith("この曲を再生できませんでした："), ja
    finally:
        i18n.set_language("English")


# ------------------------------------------------------------------ the engine ---
def tone(path, seconds=1.0, rate=44100, extra=()):
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i",
                    f"sine=frequency=440:sample_rate={rate}:duration={seconds}", "-ac", "2", *extra, str(path)],
                   check=True)
    return str(path)


def flac_kinds(tmp_path):
    """FLAC files of the kinds 1z asks to test: 16- and 24-bit, high rates, an embedded
    cover, an ID3v2 tag or large padding in front of the audio, and one cut short."""
    s24 = ("-sample_fmt", "s32", "-bits_per_raw_sample", "24")
    kinds = {"16-bit 44.1 kHz": tone(tmp_path / "16-44.flac", extra=("-sample_fmt", "s16")),
             "24-bit 96 kHz": tone(tmp_path / "24-96.flac", rate=96000, extra=s24),
             "24-bit 192 kHz": tone(tmp_path / "24-192.flac", rate=192000, extra=s24)}
    base = kinds["16-bit 44.1 kHz"]
    png = tmp_path / "cover.png"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=600x600", "-frames:v", "1",
                    str(png)], check=True)
    cover = tmp_path / "cover.flac"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", base, "-i", str(png), "-map", "0", "-map", "1", "-c", "copy",
                    "-disposition:v", "attached_pic", str(cover)], check=True)
    kinds["embedded cover"] = str(cover)
    with open(base, "rb") as f:
        data = f.read()
    frame = b"TIT2" + struct.pack(">I", 6) + b"\x00\x00\x03Title"
    size = len(frame) + 4096
    syncsafe = bytes([(size >> 21) & 0x7F, (size >> 14) & 0x7F, (size >> 7) & 0x7F, size & 0x7F])
    (tmp_path / "id3.flac").write_bytes(b"ID3\x04\x00\x00" + syncsafe + frame + b"\x00" * 4096 + data)
    kinds["ID3 tag in front"] = str(tmp_path / "id3.flac")
    # the metadata blocks again, with 4 MB of PADDING (in front of the audio)
    pos, blocks = 4, []
    while True:
        last, typ, ln = data[pos] & 0x80, data[pos] & 0x7F, int.from_bytes(data[pos + 1:pos + 4], "big")
        blocks.append((typ, data[pos + 4:pos + 4 + ln]))
        pos += 4 + ln
        if last:
            break
    blocks = [b for b in blocks if b[0] != 1] + [(1, b"\0" * (4 << 20))]
    out = b"fLaC" + b"".join(bytes([typ | (0x80 if i == len(blocks) - 1 else 0)]) + len(body).to_bytes(3, "big")
                             + body for i, (typ, body) in enumerate(blocks))
    (tmp_path / "padding.flac").write_bytes(out + data[pos:])
    kinds["large padding"] = str(tmp_path / "padding.flac")
    (tmp_path / "cut.flac").write_bytes(data[:len(data) // 2])
    kinds["cut short"] = str(tmp_path / "cut.flac")
    return kinds


@pytest.fixture()
def logs(tmp_path):
    folder = tmp_path / "logs"
    applog.use_folder(str(folder))
    yield str(folder)
    applog.stop()


def playback_entries(logs, under):
    return [e for e in applog.read_entries(logs) if e.source == "playback" and e.message.startswith(str(under))]


def play_to_end(path, info=None, limit=30.0):
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.play(path, info=info)
    got, events, end = [], [], time.monotonic() + limit
    while time.monotonic() < end:
        got.append(out.pull(2000))
        events += p.poll()
        if any(e[0] in ("finished", "error") for e in events):
            break
    p.close()
    return np.concatenate(got), events


@needs_ffmpeg
def test_flac_files_of_every_kind_play_to_their_end(tmp_path, logs):
    for kind, path in flac_kinds(tmp_path).items():
        got, events = play_to_end(path)
        assert events == [("finished", os.path.abspath(path))], (kind, events)
        assert np.abs(got).max() > 0.05, f"{kind}: heard"
    assert playback_entries(logs, tmp_path) == []


@needs_ffmpeg
def test_normal_stops_are_never_errors(tmp_path, logs):
    long = tone(tmp_path / "long.flac", 3.0)
    short = tone(tmp_path / "short.flac", 0.5)
    out = ManualOutput()
    p = Player(out)
    events = []
    p.play(long)
    p.play(short)          # another song at once, before the first sample
    p.seek(0.2)            # a seek at once
    out.pull(2000)
    events += p.poll()
    p.seek(1.5)
    p.play(long, 1.0)      # a skip
    out.pull(4000)
    p.set_next(short)      # the next song prepared, then quitting while it plays
    out.pull(4000)
    events += p.poll()
    p.stop()
    p.play(long)
    out.pull(2000)
    events += p.poll()
    p.close()
    time.sleep(0.3)        # (a decoder thread that would still report)
    events += p.poll()
    assert all(e[0] != "error" for e in events), events
    assert playback_entries(logs, tmp_path) == []


@needs_ffmpeg
def test_a_song_that_cannot_be_played_says_why_and_logs_ffmpegs_whole_output(tmp_path, logs):
    junk = tmp_path / "junk.flac"
    junk.write_bytes(b"this is not audio, only text" * 100)
    _, events = play_to_end(str(junk))
    (kind, path, message, entry), = events
    assert kind == "error" and message == pe.sentence(pe.DAMAGED) and entry
    logged = applog.read_entries(logs)
    i = applog.find_entry(logged, entry, "playback")
    assert i is not None and logged[i].level == "ERROR"
    head = f"{junk}: {message}\nFFmpeg said:\n"
    assert logged[i].message.startswith(head) and len(logged[i].message.splitlines()) > 3, logged[i].message
    # FFmpeg's words reach the log, never the sentence
    assert "pcm_f32le" not in message and "Invalid" not in message
    # the same file, its length known from the library: FFmpeg's decode says the same
    _, events = play_to_end(str(junk), info=player.SongInfo(str(junk), 44100, 2, 3.0))
    assert events[0][2] == pe.sentence(pe.DAMAGED), events
    # a file that is gone: no FFmpeg output to keep
    _, events = play_to_end(str(tmp_path / "gone.flac"))
    assert events[0][2] == pe.sentence(pe.MISSING)
    entry = applog.find_entry(applog.read_entries(logs), events[0][3], "playback")
    assert applog.read_entries(logs)[entry].message == f"{tmp_path / 'gone.flac'}: {pe.sentence(pe.MISSING)}"
    # a file without audio
    video = tmp_path / "video.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=d=1", "-frames:v", "5", str(video)],
                   check=True)
    _, events = play_to_end(str(video))
    assert events[0][2] == pe.sentence(pe.UNSUPPORTED), events


@needs_ffmpeg
def test_ffmpeg_that_cannot_start_and_a_refusing_sound_device(tmp_path, logs, monkeypatch):
    a = tone(tmp_path / "a.flac", 0.5)
    info = player.SongInfo(a, 44100, 2, 0.5)
    monkeypatch.setattr(player, "tool", lambda name: str(tmp_path / "no-such-ffmpeg"))
    _, events = play_to_end(a, info=info)
    assert events[0][2] == pe.sentence(pe.FFMPEG), events
    i = applog.find_entry(applog.read_entries(logs), events[0][3], "playback")
    assert "\nFFmpeg could not be started:\n" in applog.read_entries(logs)[i].message
    monkeypatch.undo()

    class Refusing(ManualOutput):
        def __init__(self, why):
            super().__init__()
            self.why = why

        def open(self, *args, **kwargs):
            raise PlayerError(self.why)

    for why, kind in (("No sound output device could be opened (Device busy).", pe.DEVICE),
                      ("Sound output needs the miniaudio package, which is not installed (pip install miniaudio).",
                       pe.NO_OUTPUT)):
        p = Player(Refusing(why))
        p.play(a, info=info)
        for _ in range(500):
            if p._events:
                break
            time.sleep(0.01)
        events = p.poll()
        p.close()
        assert events[0][:3] == ("error", a, pe.sentence(kind)), events
        i = applog.find_entry(applog.read_entries(logs), events[0][3], "playback")
        assert applog.read_entries(logs)[i].message.endswith(f"\nThe sound output said:\n{why}")


# ---------------------------------------------------------------- the Tk app ---
from test_player_gui import _gui_available, _has_miniaudio, run_script  # noqa: E402


@needs_ffmpeg
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
def test_the_lcd_shows_a_sentence_and_its_click_opens_the_log_entry(tmp_path):
    from player_library import make_library

    lib = make_library(tmp_path, seconds=3, mp3=False)
    from realhires import settings

    cfg = settings.Settings()
    cfg.library_folders = [lib["music"]]
    cfg.analyse_moods = False
    settings.save(cfg, str(tmp_path / "settings.json"))
    env = dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
               REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
               REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
               REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_LOGS=str(tmp_path / "logs"),
               REALHIRES_AUDIO_BACKEND="null", REALHIRES_NO_ANIMATION="1")
    body = f"""
LIB = {json.dumps(lib)}
S = LIB["songs"]
import tkinter as tk
from realhires import applog, i18n, player_gui, playerror as pe
applog.use_folder()
for i in range(300):  # earlier entries, so the window has to scroll to the one it opens
    applog.info("app", "an earlier entry %d" % i)
root = tk.Tk()
root.geometry("1024x740")
def fail(exc, val, tb):
    import traceback
    traceback.print_exception(exc, val, tb)
    os._exit(1)
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
state = {{}}

def wait(cond, then, timeout=60.0, what="", start=None):
    start = start or time.monotonic()
    if cond():
        return root.after(50, then)
    assert time.monotonic() - start < timeout, "timed out: " + what
    root.after(50, lambda: wait(cond, then, timeout, what, start))

def texts(canvas):
    return [canvas.itemcget(i, "text") for i in canvas.find_all() if canvas.type(i) == "text"]

def shows(canvas, sentence, whole=False):
    # the whole sentence, else its cause alone, else as much of the cause as fits: at 1024 x 768
    # the LCD has about 90 pixels for its texts, and its title is cut with "…" too
    full, cause = i18n.tr_text(sentence), i18n.tr_text(pe.cause_of(sentence))
    return any(t in (full, cause) or (not whole and len(t) > 5 and t.endswith("…") and cause.startswith(t[:-1]))
               for t in texts(canvas))

def loaded():
    broken, nxt = S["Taxi Lights"], S["Last Train Home"]
    state["broken"], state["next"] = broken, nxt
    with open(broken, "wb") as f:  # damaged after it was indexed: FFmpeg reads no audio from it
        f.write(b"this is not audio, only text" * 200)
    app.play_list([app.track(broken), app.track(nxt)], 0, "Test")
    wait(lambda: app.error, errored, what="the error", timeout=30)

def errored():
    lcd = app.bar.lcd
    sentence = pe.sentence(pe.DAMAGED)
    assert app.error == sentence, app.error
    assert app.error_entry, "logged, with the entry's time"
    assert shows(lcd, sentence), (texts(lcd), lcd.geo["text"])
    assert not any("Task finished" in t or "pcm_f32le" in t for t in texts(lcd)), texts(lcd)
    # the tooltip: the whole sentence, and what a click opens
    assert lcd.error_tip.show() == sentence + "\\nShow Log…"
    lcd.error_tip.hide()
    # its entry: FFmpeg's whole output
    logged = applog.read_entries()
    i = applog.find_entry(logged, app.error_entry, "playback")
    assert i is not None and logged[i].message.startswith(state["broken"] + ": " + sentence + "\\nFFmpeg said:\\n")
    for i in range(300):  # and later ones, so it is in the middle
        applog.info("app", "a later entry %d" % i)
    # a click on the sentence: Show Log at that entry, marked and in view
    x0, y0, x1, y1 = lcd.geo["error"]
    x, y = int((x0 + x1) / 2), int((y0 + y1) / 2)
    lcd.event_generate("<Motion>", x=x, y=y)
    assert str(lcd.cget("cursor")) == "hand2" and lcd.hover == "error"
    lcd.event_generate("<ButtonPress-1>", x=x, y=y)
    lcd.event_generate("<ButtonRelease-1>", x=x, y=y)
    w = app.log_window
    assert w is not None and w.mark == (app.error_entry, "playback") and w.marked is not None, w and w.mark
    root.update()
    first = w.text.tag_ranges("mark")[0]
    assert w.text.get(first, str(first) + " lineend").endswith(sentence)
    assert w.text.bbox(first) is not None, "in view"
    assert w.text.yview()[0] > 0.1 and w.text.yview()[1] < 0.999, w.text.yview()
    # Copy still copies the entries shown, the marked one among them
    assert logged[i].message.split("\\n")[0] in w.copy()
    w.close()
    # in Japanese, the LCD translates the sentence when it is drawn
    i18n.set_language("日本語")
    lcd.redraw()
    assert shows(lcd, sentence) and any(t.startswith("ファイルが") for t in texts(lcd)), texts(lcd)
    assert lcd.error_tip.show() == "この曲を再生できませんでした：ファイルが破損しています。\\nログを表示…"
    lcd.error_tip.hide()
    i18n.set_language("English")
    # a wider window: the cause (or the whole sentence) is shown whole
    root.geometry("1500x800")
    root.update()
    lcd.redraw()
    if root.winfo_width() >= 1400:  # a 1024-pixel screen (the Windows runner) keeps the window narrower
        assert shows(lcd, sentence, whole=True), (texts(lcd), lcd.geo["text"])
    state["t"] = time.monotonic()
    wait(lambda: app.current == state["next"] and app.engine.playing, after_error, what="the next song")

def after_error():
    # the next song plays after the 2 s the sentence is shown, as before
    assert time.monotonic() - state["t"] > 0.5 and not app.error
    app.engine.pause()
    print("OK")
    app.quit()

wait(lambda: len(app.tracks) == {len(lib["songs"])} and not app.library_busy(), loaded, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env, timeout=150)
