"""2.5: writing a song the player has open.  FFmpeg keeps the song it decodes open while
it waits for the buffer to empty (a paused song: for as long as it is paused), and the
next song too once it is decoded for a gapless join.  On Windows such a file cannot be
replaced or renamed, so a refused write asks the engine to let go of it
(`embed.add_release_hook()`, `Player._release_file()`), and the song carries on as it
was afterwards.

Windows refuses by itself.  Elsewhere `embed.add_in_use_check()` makes the writes refuse
in the same way while any process has the file open (seen in /proc on Linux, with lsof
on macOS), so these tests show the whole path on every system."""

import os
import shutil
import subprocess
import sys
import time

import numpy as np
import pytest

from realhires import embed, tagedit, tagformat
from realhires.player import ManualOutput, Player
from realhires.probe import probe

pytestmark = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")


def song(path, seconds, rate=44100, seed=1, **tags):
    """Noise at -12 dBFS, as FLAC."""
    rng = np.random.default_rng(seed)
    x = rng.uniform(-0.25, 0.25, (int(rate * seconds), 2))
    cmd = ["ffmpeg", "-v", "error", "-y", "-f", "f64le", "-ar", str(rate), "-ac", "2", "-i", "-"]
    for k, v in tags.items():
        cmd += ["-metadata", f"{k}={v}"]
    subprocess.run(cmd + ["-c:a", "flac", str(path)], input=x.astype("<f8").tobytes(), check=True)
    return str(path)


def decoded(path):
    out = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-f", "f32le", "-ac", "2", "-"],
                         capture_output=True, check=True).stdout
    return np.frombuffer(out, "<f4").reshape(-1, 2)


def held_open(path: str) -> bool:
    """Whether any process has the file open (what makes Windows refuse a rename)."""
    target = os.path.realpath(path)
    if sys.platform.startswith("linux"):
        for pid in os.listdir("/proc"):
            if not pid.isdigit():
                continue
            fds = f"/proc/{pid}/fd"
            try:
                names = os.listdir(fds)
            except OSError:
                continue
            for fd in names:
                try:
                    if os.readlink(f"{fds}/{fd}") == target:
                        return True
                except OSError:
                    pass
        return False
    if sys.platform == "darwin" and shutil.which("lsof"):
        # (FFmpeg only: what the player has open, not an indexer that looks in)
        r = subprocess.run(["lsof", "-a", "-c", "ffmpeg", "-t", "--", target], capture_output=True, text=True)
        return bool(r.stdout.strip())
    return False


def can_see_holders() -> bool:
    return os.name == "nt" or sys.platform.startswith("linux") or (sys.platform == "darwin" and bool(shutil.which("lsof")))


@pytest.fixture
def windows_like(tmp_path):
    """Writes in `tmp_path` are refused while a process has the file open, as on Windows
    (which refuses by itself); yields the paths the release hooks were asked about."""
    asked = []
    hook = embed.add_release_hook(lambda p: asked.append(os.path.realpath(p)) or None)
    root = os.path.realpath(tmp_path)
    check = None
    if os.name != "nt":
        check = embed.add_in_use_check(lambda p: os.path.realpath(p).startswith(root) and held_open(p))
    yield asked
    embed.remove_release_hook(hook)
    if check is not None:
        embed.remove_in_use_check(check)


def wait_held(*paths):
    """Wait until FFmpeg has opened the files (it is started a moment before)."""
    if os.name == "nt" or not can_see_holders():
        time.sleep(1.0)
        return
    for path in paths:
        assert wait_for(lambda: held_open(path)), f"{path} was never opened"


def wait_for(cond, timeout=15.0):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if cond():
            return True
        time.sleep(0.01)
    return False


def take(out, n):
    """Exactly n frames (a pull gives at most what is buffered)."""
    got, have = [], 0
    while have < n:
        block = out.pull(min(1000, n - have))
        assert len(block), "nothing more came"
        got.append(block)
        have += len(block)
    return np.concatenate(got)


def pull_all(p, out, block=1000, limit=60.0):
    got, events, end = [], [], time.monotonic() + limit
    while time.monotonic() < end:
        got.append(out.pull(block))
        events += p.poll()
        if any(e[0] in ("finished", "error") for e in events):
            break
    return np.concatenate(got), events


def png(tmp_path):
    path = tmp_path / "cover.png"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=0xd02020:s=32x32",
                    "-frames:v", "1", str(path)], check=True)
    return path.read_bytes()


@pytest.mark.parametrize("paused", [True, False])
def test_the_loaded_song_gets_its_tags_and_cover_and_plays_on_where_it_was(tmp_path, windows_like, paused):
    a = song(tmp_path / "a.flac", 12.0, seed=1, title="Old title")
    b = song(tmp_path / "b.flac", 1.5, seed=2)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.play(a)
    p.set_next(b)
    first = take(out, 44100)
    if paused:
        p.pause()
    assert p.position() == pytest.approx(1.0)
    assert wait_for(lambda: p.decoding() == [a]), "FFmpeg waits with the song open"
    wait_held(a)

    done = tagedit.save_tags([a], {"title": "New title"})
    assert done[0].ok, done[0].message
    assert probe(a).tags.get("title") == "New title"
    got = tagedit.set_cover([a], png(tmp_path))
    assert got[0].ok, got[0].message
    if can_see_holders():
        assert os.path.realpath(a) in windows_like, "the write was refused and asked the player to let go"

    # the same song, at the same place, paused or playing as before
    assert p.current == a and p.active and p.paused is paused and p.playing is not paused
    assert p.position() == pytest.approx(1.0)
    assert wait_for(lambda: p.decoding() == [a]), "the song is taken up again"
    assert p.poll() == []
    if paused:
        assert len(out.pull(1000)) == 0 and p.position() == pytest.approx(1.0)
        p.resume()
    # it goes on from there, and the next song still follows without a gap
    rest, events = pull_all(p, out, block=999)
    ref = decoded(a)
    assert np.array_equal(first, ref[:44100])
    assert len(rest) == len(ref) - 44100 + len(decoded(b))
    assert np.allclose(rest[:len(ref) - 44100], ref[44100:], atol=1e-6)
    assert np.array_equal(rest[len(ref) - 44100:], decoded(b)), "the next song lost its gapless join"
    assert events == [("advanced", b), ("finished", b)]
    p.close()


def test_the_next_song_prepared_for_the_gapless_join_is_prepared_again(tmp_path, windows_like):
    a = song(tmp_path / "a.flac", 3.0, seed=3)
    b = song(tmp_path / "b.flac", 12.0, seed=4, title="Next")
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.play(a)
    p.set_next(b)
    first = take(out, 22050)
    # a ends within 10 s: FFmpeg has started for b already, and waits with it open
    assert wait_for(lambda: p.decoding() == [a, b]), p.decoding()
    wait_held(a, b)
    gen = p._gen
    done = tagedit.save_tags([b], {"title": "Next, changed"})
    assert done[0].ok, done[0].message
    if can_see_holders():
        assert os.path.realpath(b) in windows_like
    # the song heard was not touched (no restart); the next one is prepared again
    assert p._gen == gen and p.current == a and p.playing and p.position() == pytest.approx(0.5)
    assert wait_for(lambda: p.decoding() == [a, b]), p.decoding()
    rest, events = pull_all(p, out, block=777)
    got = np.concatenate([first, rest])
    ref = np.concatenate([decoded(a), decoded(b)])
    assert len(got) == len(ref) and np.array_equal(got, ref), "a gap or a lost sample between the songs"
    assert events == [("advanced", b), ("finished", b)]
    p.close()


def test_renaming_the_next_song_lets_go_of_it_and_it_follows_under_its_new_name(tmp_path, windows_like):
    a = song(tmp_path / "a.flac", 3.0, seed=5)
    b = song(tmp_path / "b.flac", 2.0, seed=6)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.play(a)
    p.set_next(b)
    first = take(out, 4410)
    assert wait_for(lambda: p.decoding() == [a, b]), p.decoding()
    wait_held(a, b)
    ref_b = decoded(b)
    moved = str(tmp_path / "02 b.flac")
    tagformat.move_file(b, moved)
    assert os.path.exists(moved) and not os.path.exists(b)
    if can_see_holders():
        assert os.path.realpath(b) in windows_like
    p.set_next(moved)  # what the window does after a rename (`paths_renamed()`)
    rest, events = pull_all(p, out, block=500)
    got = np.concatenate([first, rest])
    assert np.array_equal(got, np.concatenate([decoded(a), ref_b]))
    assert events == [("advanced", moved), ("finished", moved)]
    p.close()


@pytest.mark.skipif(not can_see_holders(), reason="cannot see which files are open here")
def test_a_file_put_in_place_in_steps_is_taken_up_once_it_is_back(tmp_path, windows_like):
    """As Fix does: the original moves away, the new file (another rate here) takes its
    place, and the song is taken up only then, read again."""
    a = song(tmp_path / "a.flac", 12.0, seed=7)
    new = song(tmp_path / "new.flac", 12.0, rate=48000, seed=8)
    out = ManualOutput()
    p = Player(out)
    p.set_volume(1.0)
    p.play(a)
    take(out, 44100)
    p.pause()
    assert wait_for(lambda: p.decoding() == [a])
    wait_held(a)
    backup = str(tmp_path / "backup.flac")
    with embed.Released() as rel:
        embed.retrying(lambda: shutil.move(a, backup), (a,), released=rel)
        assert p.decoding() == [] and p.current == a and p.paused
        embed.replace_retrying(new, a, released=rel)
        time.sleep(0.2)
        assert p.decoding() == [], "nothing reads the song until it is back"
    assert wait_for(lambda: p.decoding() == [a])
    assert p.current == a and p.paused and p.position() == pytest.approx(1.0)
    p.resume()
    got = take(out, 48000)
    assert out.opened[-1] == 48000 and p.duration == pytest.approx(12.0)
    assert np.allclose(got, decoded(a)[48000:96000], atol=1e-6)
    p.close()


def test_retrying_asks_the_hooks_once_and_gives_the_file_back_after_the_write(tmp_path):
    src, dst = tmp_path / "new.flac", tmp_path / "song.flac"
    src.write_bytes(b"new")
    dst.write_bytes(b"old")
    log, holding = [], [True]

    def hook(path):
        if os.path.realpath(path) != os.path.realpath(dst) or not holding[0]:
            return None
        log.append("let go")
        holding[0] = False
        return lambda: log.append("taken up: " + dst.read_bytes().decode())

    hid = embed.add_release_hook(hook)
    cid = embed.add_in_use_check(lambda p: os.path.realpath(p) == os.path.realpath(dst) and holding[0])
    try:
        embed.replace_retrying(str(src), str(dst))
        assert log == ["let go", "taken up: new"]
        # a write in steps gives the file back when its block ends
        log.clear()
        holding[0] = True
        other = tmp_path / "other.flac"
        other.write_bytes(b"other")
        with embed.Released() as rel:
            embed.replace_retrying(str(other), str(dst), released=rel)
            assert log == ["let go"]
        assert log == ["let go", "taken up: other"]
        # a refusal that is not "in use" (a real permission problem away from Windows) asks nobody
        log.clear()
        holding[0] = True

        def denied():
            raise PermissionError(13, "Permission denied")

        if os.name != "nt":
            with pytest.raises(PermissionError):
                embed.retrying(denied, (str(tmp_path / "elsewhere.flac"),))
            assert log == []
    finally:
        embed.remove_release_hook(hid)
        embed.remove_in_use_check(cid)
