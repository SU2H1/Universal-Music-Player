"""Tag tools (2.5, docs/player-spec.md "11d"): the pattern language and the plans of
realhires/tagformat.py on real files made with FFmpeg (tags filled from file names, set
from a pattern, replaced, re-cased and numbered without changing the audio; a failure on
one file not stopping the others), renaming files from their tags (never onto another
file, " (2)" for a taken name, lyrics files following, the playing song left alone, a
failed rename putting everything back, a read-only folder, and the likes, playlists,
labels, queue, library index, play history, moods and saved results following), the All
Tags view (free fields of FLAC, Ogg and MP3 files; pictures and lyrics protected; other
formats shown only), and the Tk windows end to end (a subprocess, as test_player_gui.py's
tests; skipped without Tk or a display; locally: xvfb-run -a python -m pytest)."""

import json
import os
import shutil
import stat
import subprocess
import sys

import pytest

from player_library import make_library
from test_player_gui import _gui_available, _has_miniaudio, _has_mp3_encoder, run_script
from test_tagedit import _encoders, make, pcm
from realhires import embed, moods, musicbrainz, musiclib, playerstate, settings, store, tagedit, tagformat as tf
from realhires.playqueue import PlayQueue
from realhires.probe import probe
from realhires.settings import Settings
from realhires.verdict import analyze_file

needs_ffmpeg = pytest.mark.skipif(shutil.which("ffmpeg") is None, reason="ffmpeg not installed")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def test_rust_vectors_hold_pythons_answers(tmp_path):
    """python_tagformat.json is what gen_tagformat_vectors.py writes now."""
    out = tmp_path / "vectors.json"
    subprocess.run([sys.executable, os.path.join(ROOT, "rust", "tools", "gen_tagformat_vectors.py"), str(out)],
                   check=True, capture_output=True)
    kept = os.path.join(ROOT, "rust", "crates", "core", "tests", "python_tagformat.json")
    assert json.loads(out.read_text(encoding="utf-8")) == json.load(open(kept, encoding="utf-8")), \
        "run python3 rust/tools/gen_tagformat_vectors.py"


def test_the_pattern_language():
    tags = {"title": "don't stop", "artist": "AC/DC", "album": "Live", "album_artist": "Various", "track": "3/12",
            "date": "2004-05-28"}
    path = os.path.join("music", "Some Album", "03 song.flac")

    def fmt(pattern):
        return tf.format_value(pattern, tags, path)

    assert fmt("%track%. %artist% - %title%") == "3. AC/DC - don't stop"
    assert fmt("%ALBUM ARTIST%|%albumartist%|%album_artist%|%tracktotal%|%year%|%date%") == \
        "Various|Various|Various|12|2004|2004-05-28"
    assert fmt("%filename% in %folder%") == "03 song in Some Album"
    assert fmt("$num(%track%,2) $caps(%title%)") == "03 Don't Stop"
    assert fmt("$upper($left(%artist%,2))$right(%date%,3)") == "AC-28"
    assert fmt("$if2(%composer%,$lower(%album artist%))") == "various"      # an empty field gives the second part
    assert fmt("$replace(%artist%,/,', ')") == "AC, DC"                      # a quoted comma is text
    assert fmt("100%% $$ '%title%' it''s (a, b)") == "100% $ %title% it's (a, b)"
    assert fmt("$upper(a (b, c) d)") == "A (B, C) D"                         # brackets that pair up stay text
    assert fmt("$trim(  x  )|$num(x,2)|$num(007,2)|$left(日本語,2)") == "x|x|07|日本"
    # a broken pattern says what is wrong in a full sentence
    for pattern, start in (("%title", "The pattern has a % without its partner"), ("%nope%", "There is no field %nope%."),
                           ("$nope(x)", "There is no function $nope()."), ("$upper(x", "$upper( is never closed"),
                           ("$num(x)", "$num() takes 2 parts"), ("$num(x,y)", "The second part of $num() must be"),
                           ("it's", "The pattern has an apostrophe"), ("$ 5", "A $ must be followed by a function")):
        with pytest.raises(tf.PatternError) as e:
            tf.compile_pattern(pattern)
        assert str(e.value).startswith(start) and str(e.value).endswith("."), (pattern, str(e.value))


def test_file_names_are_read_with_a_pattern():
    def read(pattern, *parts):
        return tf.parse_name(pattern, os.path.join("m", *parts))

    assert read("%track%. %artist% - %title%", "01. Jean-Michel Jarre - Oxygène - Part 4.flac") == \
        {"track": "01", "artist": "Jean-Michel Jarre", "title": "Oxygène - Part 4"}   # fields take as little as fits
    assert read("%title% (%year%)", "Song (live) (2004).flac") == {"title": "Song (live)", "year": "2004"}
    assert read("%artist%/%album%/%disc%-%track% %title%", "Band", "Record", "2-07 Name.mp3") == \
        {"disc": "2", "track": "07", "title": "Name", "album": "Record", "artist": "Band"}
    assert read("%skip% - %title%", "junk - Real Title.flac") == {"title": "Real Title"}
    assert read("%track% - %title%", "No Number.flac") is None        # the name does not fit
    assert read("%track% %title%", "twelve songs.flac") is None       # a track number is digits
    assert read("%artist%/%title%", "x.flac") == {"artist": "m", "title": "x"}
    assert tf.parse_name("%artist%/%album%/%title%", os.path.join("m", "x.flac")) is None   # no folder left to read
    for pattern, start in (("%title%%artist%", "%title% and %artist% need some text between them"),
                           ("%title% %title%", "%title% is in the pattern twice"), ("$upper(%title%)", "A pattern that reads"),
                           ("%filename%", "%filename% cannot be read from a file name"), ("text", "The pattern holds no field"),
                           ("", "Write a pattern"), ("%title%/", "Write the pattern of a name on both sides")):
        with pytest.raises(tf.PatternError) as e:
            tf.compile_name_pattern(pattern)
        assert str(e.value).startswith(start), (pattern, str(e.value))


def test_safe_file_names_cases_and_replacing():
    assert tf.safe_file_name('AC/DC: "Live"?') == "AC_DC_ _Live__"
    assert tf.safe_file_name("...Baby One More Time") == "_..Baby One More Time"   # not hidden, nothing lost
    assert tf.safe_file_name("song. . ") == "song" and tf.safe_file_name(" a\tb\nc ") == "a b c"
    assert [tf.safe_file_name(n) for n in ("con", "NUL.x", "com1", "LPT9", "COM10", "console")] == \
        ["con_", "NUL_.x", "com1_", "LPT9_", "COM10", "console"]
    assert tf.safe_file_name("..") == "" and tf.safe_file_name("  ") == ""
    long = tf.safe_file_name("日本語" * 100)
    assert len(long.encode("utf-8")) <= tf.MAX_FILE_STEM and long == "日本語" * 22
    assert tf.title_case("don't stop 'til you get enough") == "Don't Stop 'Til You Get Enough"
    assert tf.title_case("AC/DC live in the USA") == "AC/DC Live In The USA"      # all-capitals words stay
    assert tf.title_case("HELLO WORLD") == "Hello World"                          # unless everything is capitals
    assert tf.sentence_case("HELLO WORLD. THE END? YES") == "Hello world. The end? Yes"
    assert tf.sentence_case("live in the USA") == "Live in the USA"
    assert tf.title_case("夜に駆ける") == "夜に駆ける" and tf.title_case("οδυσσέας") == "Οδυσσέας"
    assert tf.change_case("upper", "straße") == "STRASSE" and tf.change_case("lower", "ΟΔΥΣΣΕΥΣ") == "οδυσσευς"
    assert tf.replace_text("Rock and rock", "ROCK", "Pop") == "Pop and Pop"
    assert tf.replace_text("Rock and rock", "rock", "Pop", match_case=True) == "Rock and Pop"
    assert tf.replace_text("Rock and Roll", "rock", "Pop", whole=True) == "Rock and Roll"
    assert tf.replace_text("ROCK", "rock", "Pop", whole=True) == "Pop"
    assert tf.replace_text("Straße", "STRASSE", "Road", whole=True) == "Road"     # as casefold() compares


def _tags(path):
    return tf.read_item(str(path)).tags


@needs_ffmpeg
def test_tags_are_filled_set_replaced_cased_and_numbered_without_touching_the_audio(tmp_path):
    enc = _encoders()
    folder = tmp_path / "Some Band" / "The Album"
    folder.mkdir(parents=True)
    kinds = [("flac", ["-c:a", "flac"]), ("m4a", ["-c:a", "aac"])]
    kinds += [("mp3", ["-c:a", "libmp3lame"])] if "libmp3lame" in enc else []
    kinds += [("ogg", ["-c:a", "libvorbis"])] if "libvorbis" in enc else []
    kinds += [("opus", ["-c:a", "libopus"])] if "libopus" in enc else []
    songs = [make(folder / f"{i:02d} - song number {i}.{ext}", args, {"title": "x", "genre": "ROCK music"})
             for i, (ext, args) in enumerate(kinds, start=1)]
    odd = make(folder / "no number here.flac", ["-c:a", "flac"], {"title": "kept"})
    broken = folder / "99 - broken.flac"
    broken.write_bytes(b"this is not a FLAC file")
    paths = songs + [odd, str(broken)]
    audio = {p: pcm(p) for p in songs + [odd]}
    cfg = Settings()
    skey = store.settings_key(cfg)
    st = store.open_store(cfg)
    st.put(analyze_file(songs[0], settings=cfg), skey)
    lib = musiclib.Library()
    lib.refresh(paths)

    def items():
        return [tf.read_item(p) for p in paths]

    # fill tags from file names: the folders give artist and album; a name that does not fit is skipped,
    # and the file that cannot be written is listed without stopping the others
    plans = tf.plan_from_names(items(), "%artist%/%album%/%track% - %title%")
    assert tf.plan_counts(plans) == (len(songs) + 1, 1, len(paths))
    assert plans[0].changes == {"title": "song number 1", "artist": "Some Band", "album": "The Album", "track": "1"}
    assert plans[0].before == {"title": "x", "artist": "", "album": "", "track": ""}
    assert plans[-2].skip == "The file's name does not fit the pattern." and not plans[-2].changed
    rows = tf.plan_rows(plans)
    assert ("change", songs[0], "title", "x", "song number 1") in rows
    assert ("skip", odd, "", "", "The file's name does not fit the pattern.") in rows
    seen = []
    out = tf.apply_tags(plans, cfg, lambda i, n, p: seen.append((i, n)))
    assert seen[0] == (0, len(songs) + 1) and seen[-1] == (len(songs) + 1, len(songs) + 1)
    assert [o.ok for o in out] == [True] * len(songs) + [False], [o.message for o in out]
    assert out[-1].path == str(broken) and out[-1].message.startswith("Could not save the information of 99 - broken.flac:")
    for i, p in enumerate(songs, start=1):
        t = _tags(p)
        assert (t["title"], t["artist"], t["album"], tf.current_value(t, "track")) == \
            (f"song number {i}", "Some Band", "The Album", str(i)), (p, t)
        assert t["genre"] == "ROCK music"            # the tags that were not changed stay
    assert _tags(odd)["title"] == "kept" and broken.read_bytes() == b"this is not a FLAC file"
    # nothing to do the second time
    assert tf.plan_counts(tf.plan_from_names(items()[:len(songs)], "%artist%/%album%/%track% - %title%"))[0] == 0

    good = len(songs)
    # set a field from a pattern
    plans = tf.plan_set_field(items()[:good], "album_artist", "$upper(%artist%)")
    assert all(p.changes == {"album_artist": "SOME BAND"} for p in plans)
    assert all(o.ok for o in tf.apply_tags(plans, cfg))
    # a pattern that gives nothing leaves the song alone; an empty pattern empties the field
    assert all(p.skip.startswith("The pattern gives nothing") for p in tf.plan_set_field(items()[:good], "title", "%composer%"))
    cleared = tf.plan_set_field(items()[:1], "genre", "")
    assert cleared[0].changes == {"genre": ""} and tf.apply_tags(cleared, cfg)[0].ok and "genre" not in _tags(songs[0])
    # find and replace, and change case
    plans = tf.plan_replace(items()[:good], tf.TEXT_FIELDS, "SONG NUMBER", "Track", match_case=False)
    assert plans[1].changes == {"title": "Track 2"} and all(o.ok for o in tf.apply_tags(plans, cfg))
    plans = tf.plan_case(items()[:good], ["title", "album_artist"], "title")
    assert plans[1].changes == {"album_artist": "Some Band"}, plans[1]     # "Track 2" is in Title Case already
    assert all(o.ok for o in tf.apply_tags(plans, cfg))
    # number the tracks, with the number of tracks and a disc
    plans = tf.plan_numbers(items()[:good], start=1, total=True, disc="1/2")
    assert plans[0].changes == {"track": f"1/{good}", "disc": "1/2"} and plans[0].before == {"track": "1", "disc": ""}
    assert all(o.ok for o in tf.apply_tags(plans, cfg))
    for i, p in enumerate(songs, start=1):
        t = _tags(p)
        assert (tf.current_value(t, "track"), tf.current_value(t, "disc")) == (f"{i}/{good}", "1/2"), (p, t)
        assert t["album_artist"] == "Some Band" and t["title"] == (f"Track {i}")
    assert tf.plan_counts(tf.plan_numbers(items()[:good], 1, True, "1/2")) == (0, 0, good)   # and now nothing is left to do
    with pytest.raises(tf.PatternError, match="Write the text to find"):
        tf.plan_replace(items(), ["title"], "", "x")
    assert tf.plan_numbers(items()[:1], 1, False, "one")[0].skip.startswith("The disc must be a number")

    # the audio is what it was, the saved result is kept and the library knows the new tags
    assert {p: pcm(p) for p in songs + [odd]} == audio
    again = st.lookup(songs[0], skey)
    assert again is not None and again.tags["title"] == "Track 1"
    st.close()
    by_path = {t.path: t for t in lib.tracks()}
    assert [(by_path[p].title, by_path[p].track, by_path[p].album_artist) for p in songs] == \
        [(f"Track {i}", i, "Some Band") for i in range(1, good + 1)]
    lib.close()


@needs_ffmpeg
def test_renaming_files_from_tags_loses_nothing_and_everything_follows(tmp_path):
    folder = tmp_path / "album"
    folder.mkdir()
    one = make(folder / "track1.flac", ["-c:a", "flac"], {"title": "Opening", "artist": "AC/DC", "track": "1"})
    two = make(folder / "track2.flac", ["-c:a", "flac"], {"title": "Opening", "artist": "AC/DC", "track": "2"})
    three = make(folder / "track3.flac", ["-c:a", "flac"], {"title": "Closing: The End?", "track": "3"})
    four = make(folder / "track4.flac", ["-c:a", "flac"], {"title": "Playing Now", "track": "4"})
    untitled = make(folder / "track5.flac", ["-c:a", "flac"], {"artist": "x"})
    (folder / "track1.lrc").write_text("[00:01.00] la\n", encoding="utf-8")
    (folder / "track1.txt").write_text("la\n", encoding="utf-8")
    (folder / "track3.lrc").write_text("[00:02.00] end\n", encoding="utf-8")
    (folder / "OPENING.FLAC").write_bytes(b"someone else's file")
    paths = [one, two, three, four, untitled]
    audio = {p: pcm(p) for p in paths}
    cfg = Settings()
    skey = store.settings_key(cfg)
    st = store.open_store(cfg)
    st.put(analyze_file(one, settings=cfg), skey)
    # what the app keeps under the paths
    lib = musiclib.Library()
    lib.refresh(paths)
    track = {t.path: t for t in lib.tracks()}
    assert lib.add_play(track[one], 1000.0, 60.0) and lib.add_play(track[three], 2000.0, 60.0)
    lib.db.execute("CREATE TABLE loudness (path TEXT PRIMARY KEY, gain REAL)")   # a table a later version adds
    lib.db.execute("INSERT INTO loudness VALUES (?, ?)", (one, -7.5))
    lib.db.commit()
    ms = moods.MoodStore()
    ms.put(one, 1, 2, moods.Mood(bpm=120))
    mb = musicbrainz.LookupLog()
    mb.mark(one, "filled", "release-1")
    state = playerstate.PlayerState()
    state.set_liked(one, True)
    state.set_disliked(three, True)
    pid = state.create_playlist("Road", [two, one, three], now=1.0)
    state.set_label("song", one, "#ff3b30")
    state.last_path = one
    queue = PlayQueue(library=[track[p].song() for p in paths], context=list(paths))
    queue.start(four)
    queue.play_next([one])

    items = [tf.read_item(p) for p in paths]
    existing = tf.folder_paths(paths)
    assert str(folder / "track1.lrc") in existing and str(folder / "OPENING.FLAC") in existing
    plans = tf.plan_rename(items, "%title%", existing, playing=four)
    # "Opening" is someone else's file (in any case of letters), so the first song is "Opening (2)" and the
    # second, which would get the same name, "Opening (3)"; signs a file name cannot hold become "_"
    assert plans[0].new_path == str(folder / "Opening (2).flac")
    assert plans[0].sidecars == [(str(folder / "track1.lrc"), str(folder / "Opening (2).lrc")),
                                 (str(folder / "track1.txt"), str(folder / "Opening (2).txt"))]
    assert plans[1].new_path == str(folder / "Opening (3).flac") and plans[1].sidecars == []
    assert plans[2].new_path == str(folder / "Closing_ The End_.flac")
    assert plans[3].skip == "This song is playing; a file is not renamed while it plays." and not plans[3].new_path
    assert plans[4].skip == "The pattern gives this song an empty name."
    assert tf.plan_counts(plans) == (3, 2, 5)
    assert ("side", one, "file", "track1.lrc", "Opening (2).lrc") in tf.plan_rows(plans)
    with pytest.raises(tf.PatternError, match="Write a pattern for the names"):
        tf.plan_rename(items, " ", existing)
    assert tf.plan_rename(items[:1], "%filename%", existing)[0].changed is False   # its own name: nothing to do

    # a file that appears under a planned name after the plan was made is never replaced: the third
    # song's lyrics file cannot follow, so the song is put back as it was
    (folder / "Closing_ The End_.lrc").write_text("appeared\n", encoding="utf-8")
    seen = []
    out = tf.rename_files(plans, lambda i, n, p: seen.append((i, n)), playing=lambda: four, cfg=cfg)
    assert seen == [(0, 3), (1, 3), (2, 3), (3, 3)]
    assert [(o.ok, os.path.basename(o.new_path)) for o in out] == \
        [(True, "Opening (2).flac"), (True, "Opening (3).flac"), (False, "track3.flac")], out
    assert out[2].message == "Could not rename track3.flac: a file called Closing_ The End_.lrc is already there."
    assert out[0].sidecars == plans[0].sidecars
    assert tf.rename_summary(out) == ("Renamed 2 of 3 files.", [out[2].message])
    names = sorted(os.listdir(folder))
    assert names == sorted(["Opening (2).flac", "Opening (2).lrc", "Opening (2).txt", "Opening (3).flac", "OPENING.FLAC",
                            "track3.flac", "track3.lrc", "Closing_ The End_.lrc", "track4.flac", "track5.flac"]), names
    assert (folder / "OPENING.FLAC").read_bytes() == b"someone else's file"
    assert (folder / "Closing_ The End_.lrc").read_text(encoding="utf-8") == "appeared\n"
    assert (folder / "Opening (2).lrc").read_text(encoding="utf-8") == "[00:01.00] la\n"
    new_one, new_two = out[0].new_path, out[1].new_path
    assert {p: pcm(p) for p in (new_one, new_two, three, four, untitled)} == \
        {new_one: audio[one], new_two: audio[two], three: audio[three], four: audio[four], untitled: audio[untitled]}

    # the song that plays is asked for again while renaming, and a name taken since then is not given
    late = tf.plan_rename([tf.read_item(four)], "%title%", tf.folder_paths([four]))
    assert late[0].new_path == str(folder / "Playing Now.flac")
    assert tf.rename_files(late, playing=lambda: four)[0].message == "track4.flac is playing, so it was not renamed."
    (folder / "Playing Now.flac").write_bytes(b"taken meanwhile")
    assert tf.rename_files(late)[0].message == "Could not rename track4.flac: a file called Playing Now.flac is already there."
    assert pcm(four) == audio[four] and (folder / "Playing Now.flac").read_bytes() == b"taken meanwhile"

    # the library index, the play history, the moods, the MusicBrainz log and the new table followed
    by_path = {t.path: t for t in lib.tracks()}
    assert new_one in by_path and one not in by_path and by_path[new_one].title == "Opening"
    assert (by_path[new_one].size, by_path[new_one].mtime_ns) == (track[one].size, track[one].mtime_ns)
    assert [p.path for p in lib.plays()] == [new_one, three]
    assert lib.db.execute("SELECT path, gain FROM loudness").fetchall() == [(new_one, -7.5)]
    assert ms.get(one) is None and ms.get(new_one).bpm == 120
    assert mb.status(one) == "" and mb.status(new_one) == "filled"
    assert lib.refresh([new_one, new_two, three, four, untitled]) and lib.rename_path(one, one) == 0
    ms.close()
    mb.close()
    lib.close()
    # the saved quality check result followed the file (it is not found again as a moved file)
    found = st.lookup(new_one, skey)
    assert found is not None and found.saved.get("moved_from") is None and found.verdict == analyze_file(
        new_one, settings=cfg).verdict
    assert st.db.execute("SELECT count(*) FROM results WHERE path=?", (one,)).fetchone()[0] == 0
    assert st.rename_path(one, new_one) == 0 and st.rename_path(new_one, new_one) == 0
    st.close()
    # likes, dislikes, playlists, colour labels, the last song and the queue follow in the app
    for o in out:
        if o.new_path != o.path:
            assert state.rename_path(o.path, o.new_path)
            assert queue.rename_path(o.path, o.new_path)
    assert not state.rename_path(three, three) and not state.rename_path(str(folder / "nope.flac"), "x")
    assert state.liked == [new_one] and state.disliked == [three]
    assert state.playlist(pid)["songs"] == [new_two, new_one, three]
    assert state.label_of("song", new_one) == "#ff3b30" and state.label_of("song", one) is None
    assert state.last_path == new_one
    again = playerstate.PlayerState.from_json(json.loads(json.dumps(state.to_json())))
    assert again.playlist(pid)["songs"] == [new_two, new_one, three] and again.liked == [new_one]
    assert queue.current == four and queue.up_next()[0] == new_one and one not in queue.up_next()
    assert queue.next() == new_one


@needs_ffmpeg
def test_a_failed_rename_leaves_everything_as_it_was(tmp_path, monkeypatch):
    folder = tmp_path / "locked"
    folder.mkdir()
    song = make(folder / "a.flac", ["-c:a", "flac"], {"title": "New Name"})
    (folder / "a.lrc").write_text("la\n", encoding="utf-8")
    before = sorted(os.listdir(folder))
    plans = tf.plan_rename([tf.read_item(song)], "%title%", tf.folder_paths([song]))
    assert plans[0].new_path == str(folder / "New Name.flac") and len(plans[0].sidecars) == 1
    # a folder that cannot be written (where the system enforces it: not for root, not on Windows)
    os.chmod(folder, stat.S_IRUSR | stat.S_IXUSR)
    try:
        if not os.access(folder, os.W_OK):
            out = tf.rename_files(plans)
            assert not out[0].ok and out[0].new_path == song, out
            assert out[0].message.startswith("Could not rename a.flac: ") and out[0].message.endswith(".")
            assert sorted(os.listdir(folder)) == before
    finally:
        os.chmod(folder, stat.S_IRWXU)
    # the same through a file system that refuses: the song was moved, its lyrics file cannot follow
    real = tf.move_file
    calls = []

    def refusing(src, dst):
        calls.append((os.path.basename(src), os.path.basename(dst)))
        if src.endswith(".lrc"):
            raise PermissionError(13, "Permission denied")
        real(src, dst)

    monkeypatch.setattr(tf, "move_file", refusing)
    out = tf.rename_files(plans)
    assert calls == [("a.flac", "New Name.flac"), ("a.lrc", "New Name.lrc"), ("New Name.flac", "a.flac")], calls
    assert (out[0].ok, out[0].new_path, out[0].message) == (False, song, "Could not rename a.flac: Permission denied.")
    assert sorted(os.listdir(folder)) == before
    monkeypatch.setattr(tf, "move_file", real)
    # where hard links cannot be made (FAT, some network drives) the name is looked for, then the file renamed
    def no_links(src, dst, **kw):
        raise OSError(1, "Operation not permitted")

    monkeypatch.setattr(os, "link", no_links, raising=False)
    other = folder / "other.flac"
    other.write_bytes(b"other")
    with pytest.raises(FileExistsError, match="a file called other.flac is already there"):
        tf.move_file(song, str(other))
    tf.move_file(song, str(folder / "moved.flac"))
    assert sorted(os.listdir(folder)) == ["a.lrc", "moved.flac", "other.flac"] and other.read_bytes() == b"other"
    # only the case of the letters changes: that is the file itself
    tf.move_file(str(folder / "moved.flac"), str(folder / "Moved.flac"))
    assert "Moved.flac" in os.listdir(folder)


def _png(tmp_path) -> bytes:
    out = tmp_path / "art" / "picture.png"     # not next to the songs, where it would be their folder image
    out.parent.mkdir()
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=32x32:d=1", "-frames:v", "1",
                    str(out)], check=True)
    return out.read_bytes()


@needs_ffmpeg
def test_all_tags_of_a_file_are_shown_and_free_fields_edited(tmp_path):
    enc = _encoders()
    cfg = Settings()
    cover = _png(tmp_path)
    kinds = [("flac", ["-c:a", "flac"], "vorbis")]
    kinds += [("ogg", ["-c:a", "libvorbis"], "vorbis")] if "libvorbis" in enc else []
    kinds += [("opus", ["-c:a", "libopus"], "vorbis")] if "libopus" in enc else []
    kinds += [("v3.mp3", ["-c:a", "libmp3lame", "-id3v2_version", "3"], "id3"),
              ("v4.mp3", ["-c:a", "libmp3lame", "-id3v2_version", "4"], "id3")] if "libmp3lame" in enc else []
    for ext, args, kind in kinds:
        song = make(tmp_path / f"song.{ext}", args, {"title": "Old", "artist": "Art", "MOOD": "calm", "comment": "note"})
        assert all(o.ok for o in tagedit.set_cover([song], cover, "", cfg)), ext
        if ext == "flac" or ext.endswith("mp3"):
            embed.embed_lyrics(song, "[00:01.00] la", "la")
        audio = pcm(song)
        lib = musiclib.Library()
        lib.refresh([song])
        all_tags = tf.read_all_tags(song)
        assert all_tags.kind == kind and all_tags.writable, (ext, all_tags)
        kinds_of = {r.name.upper(): r.kind for r in all_tags.rows}
        free = all_tags.free()
        mood = next(i for i, r in enumerate(free) if r.name.upper() == "MOOD")
        assert free[mood].value == "calm", (ext, all_tags.rows)
        if kind == "vorbis":
            assert kinds_of["TITLE"] == "text" and all_tags.note == ""
            if ext == "flac":      # its cover is a block of its own, not a tag; its lyrics are comments
                assert kinds_of["LYRICS"] == kinds_of["UNSYNCEDLYRICS"] == "lyrics"
            else:
                assert kinds_of["METADATA_BLOCK_PICTURE"] == "picture"
        else:
            assert kinds_of["TIT2"] == "fixed" and kinds_of["APIC"] == "picture" and kinds_of["USLT"] == "lyrics"
            assert all_tags.note == tf.ID3_NOTE and all(r.name.upper() != "TITLE" for r in free)
        new = [(i, r.name, r.value) for i, r in enumerate(free)]
        new[mood] = (mood, free[mood].name, "bright and  loud")
        new.append((None, "My Field", " added   here "))
        # a view that is out of date, and a name that cannot be written, leave the file as it was
        stale = tf.write_all_tags(song, new, len(free) + 1, cfg)
        assert not stale.ok and "changed in the meantime" in stale.message
        bad = tf.write_all_tags(song, new + [(None, "", "x")], len(free), cfg)
        assert not bad.ok and bad.message == f"The tags of song.{ext} could not be saved: Give the field a name."
        assert tf.read_all_tags(song) == all_tags
        saved = tf.write_all_tags(song, new, len(free), cfg)
        assert saved.ok and saved.tags.get("title") == "Old", (ext, saved)
        after = tf.read_all_tags(song)
        got = {r.name.upper(): r.value for r in after.free()}
        assert got["MOOD"] == "bright and loud" and got["MY FIELD"] == "added here", (ext, got)
        assert [r.kind for r in after.rows if r.kind in ("picture", "lyrics")] == \
            [r.kind for r in all_tags.rows if r.kind in ("picture", "lyrics")]
        # removing: every free field but the new one goes; in a FLAC or Ogg file that is the title too
        keep = next(i for i, r in enumerate(after.free()) if r.name.upper() == "MY FIELD")
        assert tf.write_all_tags(song, [(keep, after.free()[keep].name, "added here")], len(after.free()), cfg).ok
        last = tf.read_all_tags(song)
        assert [(r.name.upper(), r.value) for r in last.free()] == [("MY FIELD", "added here")], (ext, last.rows)
        tags = probe(song).tags
        assert ("title" in tags) == (kind == "id3"), (ext, tags)     # MP3's title is a frame of its own, not a free field
        # the cover, the lyrics and the audio are what they were, and the library read the file again
        from realhires import covers

        assert covers.cover_source([song]).kind == "embedded", ext
        if ext == "flac" or ext.endswith("mp3"):
            assert embed.embedded_lyrics(song) == ("[00:01.00] la", "la")
        assert pcm(song) == audio, ext
        assert next(t for t in lib.tracks() if t.path == song).title == ("Old" if kind == "id3" else "")
        lib.close()
    # pictures and lyrics cannot be added as text, and a value of several lines is not typed over
    for name in ("METADATA_BLOCK_PICTURE", "lyrics", "UnsyncedLyrics", "coverart"):
        with pytest.raises(tagedit.TagError, match="is kept by the app itself"):
            tf.check_free_tag("vorbis", name, "x")
    assert tf.check_free_tag("vorbis", " replaygain_track_gain ", " -6.5  dB ") == ("REPLAYGAIN_TRACK_GAIN", "-6.5 dB")
    assert tf.check_free_tag("id3", " My   Field ", "x") == ("My Field", "x")
    comments = [b"COMMENT=one\ntwo", b"TITLE=t"]
    with pytest.raises(tagedit.TagError, match="several lines cannot be changed here"):
        tf.edit_vorbis(comments, [(0, "COMMENT", "typed over"), (1, "TITLE", "t")])
    assert tf.edit_vorbis(comments, [(1, "TITLE", "t")]) == [b"TITLE=t"]
    # other formats are written through FFmpeg, so their tags are shown but not changed
    for ext, args in (("m4a", ["-c:a", "aac"]), ("wav", ["-c:a", "pcm_s16le"])):
        song = make(tmp_path / f"other.{ext}", args, {"title": "Shown", "artist": "Art"})
        shown = tf.read_all_tags(song)
        assert (shown.kind, shown.writable) == ("other", False)
        assert shown.note.startswith(f"{ext.upper()} files are written through FFmpeg"), shown.note
        assert any(r.value == "Shown" for r in shown.rows) and all(r.kind == "fixed" for r in shown.rows)
        size = os.path.getsize(song)
        refused = tf.write_all_tags(song, [(None, "X", "y")], 0, cfg)
        assert not refused.ok and os.path.getsize(song) == size
    # a file that is not what its name says is shown as far as FFmpeg reads it
    junk = tmp_path / "junk.flac"
    junk.write_bytes(b"no flac")
    assert tf.read_all_tags(str(junk)).writable is False


# --------------------------------------------------------------- the Tk windows ---
def _env(tmp_path, music, **values):
    cfg = settings.Settings()
    cfg.library_folders = [music]
    cfg.theme = "Light"
    cfg.analyse_moods = False
    for k, v in values.items():
        setattr(cfg, k, v)
    settings.save(cfg, str(tmp_path / "settings.json"))
    return dict(os.environ, REALHIRES_SETTINGS=str(tmp_path / "settings.json"),
                REALHIRES_PLAYER=str(tmp_path / "player.json"), REALHIRES_LIBRARY=str(tmp_path / "library.sqlite"),
                REALHIRES_RESULTS=str(tmp_path / "results.sqlite"), REALHIRES_THEMES=str(tmp_path / "themes.json"),
                REALHIRES_COVERS=str(tmp_path / "covers"), REALHIRES_TABS=str(tmp_path / "tabs"),
                REALHIRES_AUDIO_BACKEND="null")


HELPERS = """
import tkinter as tk
from realhires import player_gui, player_pages, player_tagtools, tagformat, playerstate
from realhires.i18n import tr
player_gui.messagebox.askyesno = lambda *a, **k: True
player_gui.messagebox.showinfo = lambda *a, **k: None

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

def labels(m):
    return [m.entrycget(i, "label") for i in range(m.index("end") + 1) if m.type(i) != "separator"]

def invoke(m, label):
    m.invoke(next(i for i in range(m.index("end") + 1) if m.type(i) == "command" and m.entrycget(i, "label") == label))
    root.update()

def press(button):
    button.event_generate("<ButtonRelease-1>", x=5, y=5)
    root.update()

def table(tree):
    return [tuple(tree.item(i, "values")) for i in tree.get_children()]

def on_screen(win):
    win.update_idletasks()
    return (win.winfo_rootx() >= 0 and win.winfo_rooty() >= 0
            and win.winfo_rootx() + win.winfo_width() <= root.winfo_screenwidth()
            and win.winfo_rooty() + win.winfo_height() <= root.winfo_screenheight())

def inside(win, widget):
    win.update_idletasks()
    return (widget.winfo_ismapped() and widget.winfo_rootx() >= win.winfo_rootx()
            and widget.winfo_rooty() + widget.winfo_height() <= win.winfo_rooty() + win.winfo_height()
            and widget.winfo_rootx() + widget.winfo_width() <= win.winfo_rootx() + win.winfo_width())

def tags_of(path):
    return tagformat.read_item(path).tags

root = tk.Tk()
root.geometry("1024x740+0+0")  # the CI runners' 1024 x 768 screens
root.report_callback_exception = fail
app = player_gui.PlayerApp(root)
"""


@needs_ffmpeg
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
def test_tag_tools_and_all_tags_in_the_player(tmp_path):
    lib = make_library(tmp_path, seconds=2, mp3=_has_mp3_encoder())
    env = _env(tmp_path, lib["music"])
    body = f"""
S = {json.dumps(lib["songs"])}
""" + HELPERS + """
def song(title):
    return next(t for t in app.tracks if t.title == title)

def start():
    print("library", len(app.tracks), flush=True)
    app.show_page("songs")
    root.update()
    # every song menu, the album menu and a group's menu have Tag Tools…
    light = song("First Light")
    m = app.song_menu(light, rows=[t for t in app.tracks if t.album == "Northern Lights"], index=0)
    names = labels(m)
    assert names[names.index("Change Cover…") + 1:][:2] == ["Search Cover Online", "Tag Tools…"], names
    album = next(a for a in app.albums if a["title"] == "Northern Lights")
    names = labels(player_pages.album_menu(app, album))
    assert names[names.index("Change Cover…") + 1:][:2] == ["Search Cover Online", "Tag Tools…"], names
    assert "Tag Tools…" in labels(player_pages.group_menu(app, "genres", "Jazz"))
    assert "Tag Tools…" in labels(player_pages.group_menu(app, "artists", "June Harbor"))
    invoke(m, "Tag Tools…")
    w = app.tagtools_window
    assert w is not None and w.win.title() == "Tag Tools" and w.paths == [light.path]
    assert app.tag_tools([light]) is w            # one at a time
    wait(lambda: not w.busy, lambda: one_song(w), what="the song's tags")

def one_song(w):
    light = S["First Light"]
    assert on_screen(w.win) and inside(w.win, w.apply_b) and inside(w.win, w.close_b)
    # Fill tags from file names starts with the first pattern that fits the name ("01 First Light")
    assert w.op.get() == "names" and w.v["names_pattern"].get() == "%track% %title%", w.v["names_pattern"].get()
    assert table(w.tree) == [("01 First Light.flac", "", "", "No change")], table(w.tree)
    assert w.status.cget("text") == "0 of 1 files will change" and not w.apply_b.enabled
    # a broken pattern is explained, and nothing can be applied
    w.v["names_pattern"].set("%track% %title")
    w.replan()
    assert w.error_l.cget("text").startswith("The pattern has a % without its partner") and not w.apply_b.enabled
    assert table(w.tree) == [] and w.status.cget("text") == ""
    w.v["names_pattern"].set("%track% - %title%")
    w.replan()
    assert table(w.tree) == [("01 First Light.flac", "", "", "Skipped: The file's name does not fit the pattern.")]
    assert w.status.cget("text") == "0 of 1 files will change · 1 skipped"
    w.tree.selection_set(w.tree.get_children()[0])
    root.update()
    assert w.detail.cget("text") == "01 First Light.flac: Skipped: The file's name does not fit the pattern."
    # Change case, as it is typed: the preview follows once typing pauses
    w.set_op("case")
    w.v["case_mode"].set("upper")
    assert w._job is not None
    wait(lambda: w._job is None and table(w.tree) == [("01 First Light.flac", "Title", "First Light", "FIRST LIGHT")],
         lambda: apply_case(w), what="the preview after a pause")

def apply_case(w):
    assert w.status.cget("text") == "1 of 1 files will change" and w.apply_b.enabled
    press(w.apply_b)
    assert w.busy == "apply" and not w.close_b.enabled
    w.close()
    assert app.tagtools_window is w               # it cannot be closed while it writes
    wait(lambda: not w.busy and not app.library_busy(), lambda: cased(w), what="the case change")

def cased(w):
    light = S["First Light"]
    assert tags_of(light)["title"] == "FIRST LIGHT" and app.by_path[light].title == "FIRST LIGHT"
    assert w.summary.cget("text") == "Saved the information of 1 song.", w.summary.cget("text")
    assert table(w.tree) == [("01 First Light.flac", "", "", "No change")]    # read again: nothing left to do
    # the whole list instead of the one song
    assert list(w.scope_names) == ["This song", "All 4 songs of this list"]
    w.set_scope("listed")
    wait(lambda: not w.busy, lambda: whole_list(w), what="the list's tags")

def whole_list(w):
    assert len(w.paths) == 4
    w.set_op("set")
    w.v["set_field"].set("title")
    w.v["set_pattern"].set("$caps(%title%)")
    w.replan()
    assert table(w.tree)[0] == ("01 First Light.flac", "Title", "FIRST LIGHT", "First Light")
    assert w.status.cget("text") == "1 of 4 files will change"
    # Find and replace in all text fields, then only in one
    w.set_op("replace")
    w.v["find"].set("northern")
    w.v["replacement"].set("Southern")
    w.replan()
    assert [r[1:] for r in table(w.tree)] == [("Album", "Northern Lights", "Southern Lights")] * 4
    w.v["match_case"].set(True)
    w.replan()
    assert w.status.cget("text") == "0 of 4 files will change"
    w.v["match_case"].set(False)
    w.v["replace_in"].set("title")
    w.v["find"].set("")
    w.replan()
    assert w.error_l.cget("text") == "Write the text to find."
    # Number the tracks from 5 with the number of tracks, and a disc
    w.set_op("numbers")
    w.v["start"].set("5")
    w.v["total"].set(True)
    w.v["disc"].set("2")
    w.replan()
    rows = table(w.tree)
    assert rows[0] == ("01 First Light.flac", "Track", "1/4", "5/8") and rows[1] == ("01 First Light.flac", "Disc", "", "2")
    assert w.status.cget("text") == "4 of 4 files will change"
    w.v["start"].set("x")
    w.replan()
    assert w.error_l.cget("text") == "Write the number to start at, such as 1." and not w.apply_b.enabled
    w.v["start"].set("1")
    w.v["disc"].set("")
    w.v["total"].set(False)
    w.replan()
    assert w.status.cget("text") == "0 of 4 files will change"
    # set the title back and apply it for the list
    w.set_op("set")
    assert w.apply() is True
    wait(lambda: not w.busy and not app.library_busy(), lambda: rename(w), what="the title set back")

def rename(w):
    assert tags_of(S["First Light"])["title"] == "First Light"
    # what the app keeps under the songs' paths
    glacier, light, sun, drift = S["Glacier Song"], S["First Light"], S["Midnight Sun"], S["Polar Drift"]
    app.toggle_like(glacier)
    app.new_playlist([glacier, light], name="Road")
    app.set_label("song", glacier, "#34c759")
    # a play, the mood, the loudness and a saved quality check result of Midnight Sun
    from realhires import moods, replaygain, store
    from realhires.verdict import analyze_file
    st = os.stat(sun)
    assert app.lib.add_play(app.by_path[sun], time.time() - 600, 60.0)
    ms = moods.MoodStore()
    ms.put(sun, st.st_size, st.st_mtime_ns, moods.Mood(bpm=123, mood="Calm"))
    ms.close()
    app.moods[sun] = moods.Mood(bpm=123, mood="Calm")
    loud = replaygain.Measured(-14.5, -1.0, 2.0)
    ls = replaygain.LoudnessStore()
    ls.put(sun, st.st_size, st.st_mtime_ns, loud)
    ls.close()
    with app._loud_lock:
        app.loudness[sun] = loud
    rs = store.open_store(app.cfg)
    assert rs.put(analyze_file(sun, settings=app.cfg), store.settings_key(app.cfg))
    rs.close()
    album = [app.by_path[p] for p in (light, glacier, sun, drift)]
    app.play_list(album, 3, "Northern Lights")          # Polar Drift plays
    wait(lambda: app.current == drift and app.engine.active, lambda: rename_plan(w, glacier, light, sun, drift),
         what="the song playing")

def rename_plan(w, glacier, light, sun, drift):
    app.play_pause()                                    # paused, so the short song stays the current one
    root.update()
    assert app.current == drift
    app.queue_songs([glacier], first=True)
    assert os.path.exists(os.path.splitext(glacier)[0] + ".lrc")
    w.set_op("rename")
    w.v["rename_pattern"].set("$num(%track%,2) - %artist% - %title%")
    w.replan()
    rows = table(w.tree)
    assert rows[0] == ("01 First Light.flac", "File name", "01 First Light.flac", "01 - Aurora Fields - First Light.flac")
    assert ("02 Glacier Song.flac", "File name", "02 Glacier Song.lrc", "02 - Aurora Fields - Glacier Song.lrc") in rows
    assert rows[-1] == ("04 Polar Drift.flac", "", "", "Skipped: This song is playing; a file is not renamed while it plays.")
    assert w.status.cget("text") == "3 of 4 files will change · 1 skipped"
    # Properties and All Tags of Midnight Sun are open while it is renamed
    app.edit_info([app.by_path[sun]])
    player_tagtools.open_all_tags(app, app.by_path[sun])
    press(w.apply_b)
    wait(lambda: not w.busy and not app.library_busy(), lambda: renamed(w, glacier, light, sun, drift), what="renaming")

def renamed(w, glacier, light, sun, drift):
    folder = os.path.dirname(glacier)
    new = {p: os.path.join(folder, n) for p, n in ((light, "01 - Aurora Fields - First Light.flac"),
           (glacier, "02 - Aurora Fields - Glacier Song.flac"), (sun, "03 - Aurora Fields - Midnight Sun.flac"))}
    names = sorted(os.listdir(folder))
    assert names == sorted([os.path.basename(p) for p in new.values()] + ["02 - Aurora Fields - Glacier Song.lrc",
                                                                         "04 Polar Drift.flac", "cover.png"]), names
    assert w.summary.cget("text") == "Renamed 3 files.", w.summary.cget("text")
    assert w.paths == [new[light], new[glacier], new[sun], drift]
    assert table(w.tree)[-1][3].startswith("Skipped: This song is playing")
    # the playing song goes on, and the queue knows the next one under its new name
    assert app.current == drift and app.queue.up_next()[0] == new[glacier]
    assert app.engine._next_path == os.path.abspath(new[glacier])    # the gapless next song too
    # likes, the playlist, the colour label and the library follow
    assert app.is_liked(new[glacier]) and not app.is_liked(glacier)
    pid = app.state.playlists[0]["id"]
    assert app.state.playlists[0]["songs"] == [new[glacier], new[light]]
    assert [t.display_title for t in app.playlist_tracks(pid)] == ["Glacier Song", "First Light"]
    assert not any(getattr(t, "missing", False) for t in app.playlist_tracks(pid))
    assert app.label_of("song", new[glacier]) == "#34c759"
    assert set(new.values()) <= set(app.by_path) and not {glacier, light, sun} & set(app.by_path)
    saved = playerstate.load()
    assert saved.liked == [new[glacier]] and saved.playlists[0]["songs"] == [new[glacier], new[light]]
    # the play history, the mood, the loudness and the saved result of Midnight Sun follow it too
    from realhires import moods, replaygain, store
    assert app.recently_played()[0] == new[sun] and sun not in app.recently_played()
    assert app.moods.get(new[sun]).bpm == 123 and sun not in app.moods
    assert app.by_path[new[sun]].mood.bpm == 123
    assert app.loudness_of(new[sun])[0].lufs == -14.5 and sun not in app.loudness
    ms, ls, rs = moods.MoodStore(), replaygain.LoudnessStore(), store.open_store(app.cfg)
    assert ms.get(new[sun]).bpm == 123 and ms.get(sun) is None
    assert ls.get(new[sun]).lufs == -14.5 and ls.get(sun) is None
    found = rs.lookup(new[sun], store.settings_key(app.cfg))
    assert found is not None and found.saved["moved_from"] is None
    ms.close(); ls.close(); rs.close()
    # the open Properties and All Tags windows go on with the new name
    assert app.edit_window.paths == [new[sun]] and app.alltags_window.path == new[sun]
    assert app.alltags_window.file_l.cget("text") == "03 - Aurora Fields - Midnight Sun.flac"
    app.alltags_window.close()
    app.edit_window.close()
    # nothing is left to rename, except the song that still plays
    assert w.status.cget("text") == "0 of 4 files will change · 1 skipped"
    w.close()
    assert app.tagtools_window is None
    # Tag Tools from an album's menu: its songs in track order, no choice of a list
    album = next(a for a in app.albums if a["title"] == "City Rain")
    invoke(player_pages.album_menu(app, album), "Tag Tools…")
    w2 = app.tagtools_window
    assert w2.listed is None and [os.path.basename(p)[:2] for p in w2.paths] == ["01", "02", "03"]
    assert w2.heading.cget("text") == "City Rain" and w2.op.get() == "rename"      # the session remembers
    wait(lambda: not w2.busy, lambda: properties(w2), what="the album's tags")

def properties(w2):
    assert len(table(w2.tree)) == 3 + 1     # three songs and the lyrics file of Umbrella Weather
    w2.close()
    # Properties: All Tags… for one song, Tag Tools… for its songs
    kettle = song("Blue Kettle")
    e = app.edit_info([kettle])
    wait(lambda: e.ready, lambda: properties2(e, kettle), what="Properties")

def properties2(e, kettle):
    assert len(e.tool_bs) == 2 and [b.text for b in e.tool_bs] == ["All Tags…", "Tag Tools…"]
    assert all(inside(e.win, b) for b in e.tool_bs + [e.save_b, e.cancel_b, e.acquire_b]) and on_screen(e.win)
    press(e.tool_bs[1])
    assert app.tagtools_window is not None and app.tagtools_window.paths == [kettle.path]
    app.tagtools_window.close()
    press(e.tool_bs[0])
    a = app.alltags_window
    assert a is not None and a.win.title() == "All Tags" and a.path == kettle.path
    wait(lambda: a.tags is not None, lambda: all_tags(e, a, kettle), what="every tag")

def all_tags(e, a, kettle):
    assert on_screen(a.win) and all(inside(a.win, b) for b in (a.add_b, a.edit_b, a.remove_b, a.save_b, a.close_b))
    rows = {r[0].upper(): r[1] for r in table(a.tree)}
    assert rows["TITLE"] == "Blue Kettle" and rows["COMPOSER"] == "Lena Frost", rows
    assert not a.save_b.enabled and a.add_b.enabled and not a.edit_b.enabled and not a.remove_b.enabled
    a.add("mood", "calm and  blue")
    assert table(a.tree)[-1] == ("MOOD", "calm and blue") and a.save_b.enabled
    title = next(i for i, r in enumerate(a.work) if r[1].upper() == "TITLE")
    a.tree.selection_set(str(title))
    root.update()
    assert a.edit_b.enabled and a.remove_b.enabled
    a.edit(title, a.work[title][1], "Blue Kettle (Live)")
    composer = next(i for i, r in enumerate(a.work) if r[1].upper() == "COMPOSER")
    a.remove(composer)
    try:
        a.add("x=y", "v")
        raise AssertionError("a name with = was taken")
    except Exception as exc:
        assert str(exc).startswith("A field's name can hold plain letters"), exc
    press(a.save_b)
    wait(lambda: not a.saving and a.outcome is not None and not app.library_busy() and a.work == a.initial,
         lambda: all_tags_saved(e, a, kettle), what="saving every tag")

def all_tags_saved(e, a, kettle):
    assert a.outcome.ok, a.outcome.message
    tags = tags_of(kettle.path)
    assert tags["title"] == "Blue Kettle (Live)" and "composer" not in tags, tags
    rows = {r[0].upper(): r[1] for r in table(a.tree)}
    assert rows["MOOD"] == "calm and blue" and "COMPOSER" not in rows and not a.save_b.enabled
    assert app.by_path[kettle.path].title == "Blue Kettle (Live)"
    a.close()
    assert app.alltags_window is None
    # the Properties window read the song again
    wait(lambda: e.vars["title"].get() == "Blue Kettle (Live)" and e.vars["composer"].get() == "",
         lambda: album_properties(e), what="Properties reading the song again")

def album_properties(e):
    e.close()
    album = next(a for a in app.albums if a["title"] == "City Rain")
    e2 = app.edit_album_info(album)
    assert [b.text for b in e2.tool_bs] == ["Tag Tools…"]     # All Tags… is for one song
    e2.close()
    mp3 = next((t for t in app.tracks if t.path.endswith(".mp3")), None)
    if mp3 is None:
        return finish()
    a = player_tagtools.open_all_tags(app, mp3)
    wait(lambda: a.tags is not None, lambda: mp3_tags(a), what="an MP3's tags")

def mp3_tags(a):
    assert a.tags.kind == "id3" and a.note.cget("text").startswith("In MP3 files the free fields (TXXX)")
    kinds = {r[1]: r[3] for r in a.work}
    assert kinds["TIT2"] == "fixed" and a.add_b.enabled
    shown = [r[0] for r in table(a.tree)]
    assert "TIT2 (Title)" in shown and "TPE1 (Artist)" in shown and "TIT2" not in shown, shown   # the frames' fields
    a.tree.selection_set(str(next(i for i, r in enumerate(a.work) if r[1] == "TIT2")))
    root.update()
    assert not a.edit_b.enabled and not a.remove_b.enabled     # a frame of its own: shown only
    a.add("My Field", "its value")
    a.save()
    wait(lambda: not a.saving and a.outcome is not None and a.work == a.initial, lambda: mp3_saved(a), what="the MP3's tags")

def mp3_saved(a):
    assert a.outcome.ok, a.outcome.message
    assert ("My Field", "its value") in table(a.tree)
    a.close()
    finish()

def finish():
    print("OK", flush=True)
    root.destroy()

wait(lambda: len(app.tracks) == len(S) and not app.library_busy(), start, what="the library")
root.mainloop()
"""
    log = run_script(tmp_path, body, env)
    assert "library" in log


@needs_ffmpeg
@pytest.mark.skipif(not _has_miniaudio(), reason="miniaudio not installed")
@pytest.mark.skipif(not _gui_available(), reason="needs Tkinter and a display")
def test_tag_tools_in_japanese(tmp_path):
    lib = make_library(tmp_path, seconds=2, mp3=False)
    env = _env(tmp_path, lib["music"], language="日本語")
    body = f"""
S = {json.dumps(lib["songs"])}
""" + HELPERS + """
def start():
    album = next(a for a in app.albums if a["title"] == "Northern Lights")
    m = player_pages.album_menu(app, album)
    assert "タグツール…" in labels(m), labels(m)
    invoke(m, "タグツール…")
    w = app.tagtools_window
    assert w.win.title() == "タグツール"
    wait(lambda: not w.busy, lambda: shown(w), what="the tags")

def shown(w):
    assert on_screen(w.win) and inside(w.win, w.apply_b) and inside(w.win, w.close_b)
    assert w.apply_b.text == "適用" and w.close_b.text == "閉じる"
    w.set_op("case")
    w.v["case_mode"].set("upper")
    w.replan()
    assert table(w.tree)[0] == ("01 First Light.flac", "タイトル", "First Light", "FIRST LIGHT")
    assert w.status.cget("text") == "4ファイル中4ファイルが変更されます", w.status.cget("text")
    w.set_op("names")
    w.v["names_pattern"].set("%track% - %title%")
    w.replan()
    assert table(w.tree)[0][3] == "スキップ：ファイル名がパターンに合いません。", table(w.tree)[0]
    w.v["names_pattern"].set("%title")
    w.replan()
    assert "%" in w.error_l.cget("text") and not w.error_l.cget("text").startswith("The pattern"), w.error_l.cget("text")
    for op in player_tagtools.OPS:      # every operation's options fit the window
        w.set_op(op)
        root.update()
        assert inside(w.win, w.apply_b) and inside(w.win, w.frames[op]), op
        assert not w.help.cget("text").startswith(("Fields", "The songs", "Title Case")), w.help.cget("text")
    w.close()
    kettle = next(t for t in app.tracks if t.title == "Blue Kettle")
    e = app.edit_info([kettle])
    wait(lambda: e.ready, lambda: properties(e, kettle), what="Properties")

def properties(e, kettle):
    assert [b.text for b in e.tool_bs] == ["すべてのタグ…", "タグツール…"]
    assert all(inside(e.win, b) for b in e.tool_bs + [e.save_b, e.cancel_b, e.acquire_b]) and on_screen(e.win)
    press(e.tool_bs[0])
    a = app.alltags_window
    assert a.win.title() == "すべてのタグ"
    wait(lambda: a.tags is not None, lambda: done(a), what="every tag")

def done(a):
    assert on_screen(a.win) and all(inside(a.win, b) for b in (a.add_b, a.edit_b, a.remove_b, a.save_b, a.close_b))
    assert a.add_b.text == "追加…" and a.save_b.text == "保存"
    print("OK", flush=True)
    root.destroy()

wait(lambda: len(app.tracks) == len(S) and not app.library_busy(), start, what="the library")
root.mainloop()
"""
    run_script(tmp_path, body, env)
