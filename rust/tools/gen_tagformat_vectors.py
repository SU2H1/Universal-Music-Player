#!/usr/bin/env python3
"""Write rust/crates/core/tests/python_tagformat.json: the Python answers of
realhires/tagformat.py (2.5, Tag Tools) for the Rust port to match
(tagformat_vectors.rs): the pattern language, reading file names, safe file names, the
case functions, find and replace, every plan of the Tag Tools window, the rename plan,
the All Tags rows and edits, and `PlayQueue.rename_path()`.

Run it after changing realhires/tagformat.py (tests/test_tagtools_25.py checks that the
file is current; it passes another output path):

    python3 rust/tools/gen_tagformat_vectors.py
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)

from realhires import embed, tagformat as tf  # noqa: E402
from realhires.playqueue import PlayQueue, Song  # noqa: E402
from realhires.tagedit import TagError  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "rust", "crates", "core", "tests",
                                                          "python_tagformat.json")

SONG = {"title": "don't stop  the music", "artist": "AC/DC", "album": "Live at the USA", "album_artist": "Various",
        "track": "3/12", "disc": "1", "date": "2004-05-28", "genre": "Rock", "composer": "", "disctotal": "2"}
BARE = {"title": "  ", "track": "A1", "date": "Spring"}
GREEK = {"title": "ΟΔΥΣΣΕΥΣ ΣΟΦΟΣ", "artist": "Ελένη", "album": "straße", "track": "007", "date": "1999"}
JAPAN = {"title": "夜に駆ける", "artist": "ＹＯＡＳＯＢＩ", "album": "ＴＨＥ　ＢＯＯＫ", "track": "1", "tracktotal": "7",
         "date": "2021-01-06"}
PATH = "/music/Some Band/2004 - The Album/03 - don't stop.flac"

# ---------------------------------------------------------------- patterns ---
PATTERNS = [
    "", "plain text, (with) brackets", "%title%", "%TITLE% / %Album Artist% / %album_artist% / %albumartist%",
    "%track%. %artist% - %title%", "%tracknumber%/%tracktotal% %discnumber%/%disctotal%",
    "%year% %date% %genre% [%composer%]", "%filename% in %folder%", "$upper(%title%)", "$lower(%artist% X)",
    "$caps(%title%)", "$trim(  %genre%  )|", "$num(%track%,2)", "$num(%track%,0)", "$num(%disc%, 3 )",
    "$num(%title%,4)|$num(,2)|$num(x7,2)|$num(12abc,5)|$num( 0042 ,1)", "$num(%track%,9999)",
    "$left(%title%,5)|$left(%title%,0)|$left(%title%,999)", "$right(%date%,5)|$right(%date%,0)|$right(%date%,99)",
    "$replace(%artist%,/,-)", "$replace(%title%,  , )", "$replace(%title%,,x)", "$replace(%album%, ,)",
    "$replace(%artist%,'/',', ')", "$if2(%composer%,%artist%)", "$if2(%title%,none)", "$if2( ,empty)",
    "$upper($left($replace(%artist%,/,),3))$num($right(%date%,2),4)", "$caps($if2(%composer%,$lower(%ALBUM%)))",
    "100%% $$5 it''s 'quoted %title% $upper(x), (y)' end", "$upper(a (b, c) d)", "$upper('a) b, c')",
    "$UPPER(x)$Lower(Y)", "$upper()", "$if2(,)", "(%track%) [%year%], done", "$left(日本語のタイトル,3)$right(日本語,1)",
    "$upper(straße ǆ ﬁ)", "$lower(ΟΔΥΣΣΕΥΣ İ)", "$caps(%artist% and the USA)", "%title%%artist%", "$trim(　x )",
]
formats = []
for pattern in PATTERNS:
    for tags in (SONG, BARE, GREEK, JAPAN):
        formats.append({"pattern": pattern, "tags": tags, "path": PATH, "out": tf.format_value(pattern, tags, PATH)})
formats.append({"pattern": "%filename%|%folder%", "tags": {}, "path": "song", "out": tf.format_value(
    "%filename%|%folder%", {}, "song")})
formats.append({"pattern": "%filename%|%folder%", "tags": {}, "path": "/a.b/.hidden.tar.gz",
                "out": tf.format_value("%filename%|%folder%", {}, "/a.b/.hidden.tar.gz")})

BAD = ["%title", "%", "%foo%", "%  %", "%skip%", "$foo(x)", "$upper(x", "$upper(x,y)", "$num(%track%)",
       "$num(%track%,x)", "$num(%track%,%disc%)", "$num(1,12345)", "$left(x,-1)", "$replace(a,b)", "$if2(a)",
       "it's", "$ x", "$upper x", "$", "$(x)", "$upper($lower(x)", "$num(x,)", "$right(x,１)", "a 'b"]
format_errors = []
for pattern in BAD:
    try:
        tf.compile_pattern(pattern)
        format_errors.append({"pattern": pattern, "error": None})
    except tf.PatternError as exc:
        format_errors.append({"pattern": pattern, "error": str(exc)})

# ------------------------------------------------------ reading file names ---
NAME_PATTERNS = ["%track%. %artist% - %title%", "%track% %title%", "%track% - %title%", "%title%",
                 "%artist% - %title%", "%title% (%year%)", "%artist%/%album%/%track% %title%",
                 "%album artist%/%year% - %album%/%track% - %title%", "%skip%/%album%/%disc%-%track% %title%",
                 "[%genre%] %title% by %composer%", "%track%_%skip%_%title%", "%date% %title%", "'%'%title%'%'",
                 "%title% $$%skip%", "Some Band/%skip%/%title%", "%title%.%skip%", "%artist%-%title%",
                 "%TRACK% %Title%", "%disc%.%track% %title%"]
NAME_PATHS = ["/music/Some Band/2004 - The Album/03 - don't stop.flac", "/m/01. Jean-Michel Jarre - Oxygène - Part 4.mp3",
              "/m/Song (live) (2004).flac", "/m/Band/Record/07 Some Song.opus", "/m/A/B/1-03 Name.flac",
              "/m/x/[Jazz] Blue by Ann Lee.ogg", "/m/12_ab_cd_ef.flac", "/m/2004-05-28 Dated.flac", "/m/%percent%.flac",
              "/m/Cheap $5.flac", "song.flac", "/song.flac", "/m/  spaced  -  out  .flac", "/m/a - .flac", "/m/ - b.flac",
              "/m/12345 long.flac", "/m/夜に駆ける - ＹＯＡＳＯＢＩ.flac", "/m/éé - éa - éé.flac", "/m/2.5 mix.flac",
              "/m/1.2 x.flac", "/m/.hidden - file.flac", "/m/no extension"]
names = []
for pattern in NAME_PATTERNS:
    for path in NAME_PATHS:
        names.append({"pattern": pattern, "path": path, "out": tf.parse_name(pattern, path)})
NAME_BAD = ["", "/", "%title%/", "/%title%", "a//%title%", "%title%%artist%", "%title% - %title%", "%filename%",
            "%folder%/%title%", "%nope%", "$upper(%title%)", "plain", "%skip%", "%skip% - %skip%", "%title", "it's %title%",
            "%tracktotal% %title%"]
name_errors = []
for pattern in NAME_BAD:
    try:
        tf.compile_name_pattern(pattern)
        name_errors.append({"pattern": pattern, "error": None})
    except tf.PatternError as exc:
        name_errors.append({"pattern": pattern, "error": str(exc)})

# ------------------------------------------------------------- file names ---
SAFE = ["AC/DC: Live?", "...Baby One More Time", ".", "..", "", "   ", "con", "CON", "Con.live", "nul", "NUL.txt.bak",
        "com1", "COM0", "LPT9", "lpt10", "aux ", "prn .x", "a\tb\nc\r\nd", "trailing. . ", " leading", "a<b>c:d\"e/f\\g|h?i*j",
        "x" * 300, "日本語" * 40, "é" * 150, "tab\x00nul\x1fend\x7f", "a  b   c", "Señor  Coconut", "名前：テスト？", "~$temp",
        "song.", "x" * 199 + ". end", "😀" * 60, "a" * 198 + "😀", ".hidden", "..two", "normal name (2)"]
safe = [[s, tf.safe_file_name(s)] for s in SAFE]

# ------------------------------------------------------------------ case ---
CASE = ["hello world", "HELLO WORLD", "Hello World", "don't stop 'til you get enough", "DON'T STOP", "AC/DC live in the USA",
        "AC/DC", "rock 'n' roll", "'quoted' words", "a.m. radio. the end! yes? no", "well-known_song (live) [remix]",
        "ΟΔΥΣΣΕΥΣ ΣΟΦΟΣ", "οδυσσέας σοφός", "straße-fest", "STRASSE ß", "ǆungla", "ﬁne ﬂow", "日本語 title", "夜に駆ける",
        "ｆｕｌｌ　ｗｉｄｔｈ ＡＢＣ", "привет мир. ПОКА", "2pac 1st 3RD", "mr. brightside", "U.S.A. today", "e.g. this", "",
        "   ", "x", "X", "i", "İstanbul iş", "ça va? oui! non", "l'amour d'été", "‘smart’ “quotes”", "one…two", "a&b+c=d",
        "MiXeD cAsE wORDS", "The BEST of a-ha", "ÉCOLE", "école ÉCOLE", "...baby one more time", "what?! really", "1. first",
        "x. y", "tab\tseparated\nlines"]
case = [[s, tf.title_case(s), tf.sentence_case(s), tf.change_case("upper", s), tf.change_case("lower", s)] for s in CASE]

# ------------------------------------------------------- find and replace ---
REPLACE = [("Rock and Roll", "rock", "Pop", False, False), ("Rock and Roll", "rock", "Pop", True, False),
           ("Rock and rock", "rock", "Pop", True, False), ("Rock", "ROCK", "Pop", False, True),
           ("Rock", "ROCK", "Pop", True, True), ("Rock ", "rock", "Pop", False, True), ("aaa", "aa", "b", False, False),
           ("aaa", "aa", "b", True, False), ("Straße STRASSE strasse", "strasse", "X", False, False),
           ("Straße STRASSE strasse", "ß", "ss", True, False), ("STRASSE", "straße", "X", False, True),
           ("ﬁnal ﬁx", "FI", "f", False, False), ("abc", "", "x", False, False), ("abc", "b", "", False, False),
           ("feat. X (feat. Y)", "FEAT.", "ft.", False, False), ("日本語のタイトル", "の", " no ", False, False),
           ("İstanbul", "i", "I", False, False), ("ΟΔΥΣΣΕΥΣ", "σ", "s", False, False), ("a.b.c", ".", " ", True, False),
           ("x", "xx", "y", False, False), ("Sßs", "ss", "-", False, False), ("ss", "ß", "!", False, False)]
replace = [{"value": v, "find": f, "replacement": r, "match_case": mc, "whole": w,
            "out": tf.replace_text(v, f, r, mc, w)} for v, f, r, mc, w in REPLACE]

# ---------------------------------------------------------------- the tags ---
RAW = [
    [["TITLE", "A"], ["ARTIST", "B"], ["track", "3/12"], ["DISC", "1"], ["DISCTOTAL", "02"]],
    [["title", " "], ["Title", "Second"], ["tracknumber", "03"], ["TRACKTOTAL", "12"], ["totaldiscs", "x"]],
    [["TRACK", "3"], ["TOTALTRACKS", "010"], ["TRACKTOTAL", "9"], ["disc", "2/3"], ["disctotal", "5"]],
    [["album_artist", "V"], ["date", "2001"], ["YEAR", "1999"], ["composer", "C"], ["genre", "G"], ["album", "Al"]],
    [],
]
song_tags = []
for raw in RAW:
    tags = tf.song_tags(raw)
    song_tags.append({"raw": raw, "out": tags, "track": tf.current_value(tags, "track"),
                      "disc": tf.current_value(tags, "disc")})

# --------------------------------------------------------------- the plans ---
ITEMS = [
    ("/m/Some Band/The Album/01 - first song.flac",
     {"title": "first song", "artist": "some band", "album": "THE ALBUM", "track": "1", "date": "2001-02-03"}),
    ("/m/Some Band/The Album/02 - Second Song.flac",
     {"title": "Second Song", "artist": "Some Band", "album": "The Album", "track": "2/9", "disc": "1"}),
    ("/m/Some Band/The Album/track three.mp3", {"title": "", "genre": "rock"}),
    ("/m/Some Band/The Album/04 - AC-DC live.ape", {"title": "x"}),
    ("/m/Some Band/The Album/05 - " + "long " * 250 + ".ogg", {"track": "5", "tracktotal": "9"}),
    ("/m/Other/7 - Seven (2010).m4a", {"title": "Seven", "date": "1999-12-31", "track": "07/09"}),
]


def items():
    return [tf.Item(p, dict(t)) for p, t in ITEMS]


def plan_json(plans):
    return [{"path": p.path, "changes": p.changes, "before": p.before, "skip": p.skip, "new_path": p.new_path,
             "sidecars": [list(s) for s in p.sidecars]} for p in plans]


plans = []


def add(op, args, make):
    try:
        got = make()
        plans.append({"op": op, "args": args, "out": plan_json(got), "rows": [list(r) for r in tf.plan_rows(got)],
                      "counts": list(tf.plan_counts(got))})
    except tf.PatternError as exc:
        plans.append({"op": op, "args": args, "error": str(exc)})


for pattern in ("%track% - %title%", "%artist%/%album%/%track% - %title%", "%skip% - %title% (%year%)", "%title%",
                "%track%", "%title", "%disc% - %title%"):
    add("names", {"pattern": pattern}, lambda: tf.plan_from_names(items(), pattern))
for target, pattern in (("album_artist", "%artist%"), ("title", "$caps(%title%)"), ("title", "%filename%"),
                        ("track", "$num(%track%,2)/9"), ("track", "%title%"), ("date", "%year%"), ("genre", ""),
                        ("composer", "%composer%"), ("album", "$upper(%album%"), ("nope", "x"), ("disc", "1/2"),
                        ("title", "x" * 1001)):
    add("set", {"field": target, "pattern": pattern}, lambda: tf.plan_set_field(items(), target, pattern))
for fields, find, repl, mc, whole in ((tf.TEXT_FIELDS, "song", "tune", False, False),
                                      (["title"], "Song", "Tune", True, False), (["artist", "album"], "the album", "X", False, True),
                                      (["track"], "/9", "/10", False, False), (["track"], "1", "x", False, False),
                                      (tf.TEXT_FIELDS, "", "x", False, False), (["date"], "2001", "01", False, False),
                                      (list(tf.FIELDS), "s", "", False, False)):
    add("replace", {"fields": list(fields), "find": find, "replacement": repl, "match_case": mc, "whole": whole},
        lambda: tf.plan_replace(items(), fields, find, repl, mc, whole))
for fields, mode in ((tf.TEXT_FIELDS, "title"), (["title", "album"], "sentence"), (["artist"], "upper"),
                     (tf.TEXT_FIELDS, "lower"), (["track", "date"], "upper"), ([], "title")):
    add("case", {"fields": list(fields), "mode": mode}, lambda: tf.plan_case(items(), fields, mode))
for start, total, disc in ((1, False, ""), (1, True, ""), (5, True, "2"), (0, False, "1/2"), (1, False, "x"),
                           (2, True, " 1 / 02 ")):
    add("numbers", {"start": start, "total": total, "disc": disc}, lambda: tf.plan_numbers(items(), start, total, disc))

EXISTING = [p for p, _ in ITEMS] + [
    "/m/Some Band/The Album/01 - first song.lrc", "/m/Some Band/The Album/01 - first song.txt",
    "/m/Some Band/The Album/02 - Second Song.LRC", "/m/Some Band/The Album/FIRST SONG.flac",
    "/m/Some Band/The Album/second song.lrc", "/m/Some Band/The Album/cover.jpg", "/m/Other/Seven.m4a",
    "/m/Other/Seven (2).m4a", "/m/Other/7 - Seven (2010).txt"]
renames = []
for pattern, playing in (("%title%", ""), ("%title%", ITEMS[1][0]), ("$num(%track%,2) - %title%", ""),
                         ("$num(%track%,2). $caps(%title%)", ""), ("%artist%: %title%?", ""), ("same", ""),
                         ("%composer%", ""), ("", ""), ("  ", ""), ("%title", ""), ("%filename%", ""),
                         ("$upper(%filename%)", ""), ("$if2(%title%,%filename%)", ITEMS[0][0])):
    try:
        got = tf.plan_rename(items(), pattern, EXISTING, playing)
        renames.append({"pattern": pattern, "playing": playing, "out": plan_json(got),
                        "rows": [list(r) for r in tf.plan_rows(got)], "counts": list(tf.plan_counts(got))})
    except tf.PatternError as exc:
        renames.append({"pattern": pattern, "playing": playing, "error": str(exc)})

summaries = []
for outcomes in ([], [(True, "")], [(True, ""), (True, "")], [(True, ""), (False, "Could not rename a.flac: no."),
                                                             (False, "Could not rename a.flac: no.")],
                 [(False, "b.flac is playing, so it was not renamed.")], [(True, "")] * 1234):
    out = [tf.RenameOutcome("/m/x", "/m/y", ok, msg) for ok, msg in outcomes]
    head, lines = tf.rename_summary(out)
    summaries.append({"outcomes": [list(o) for o in outcomes], "head": head, "lines": lines})

# ---------------------------------------------------------------- the queue ---
LIB = [Song(f"/m/{c}.flac", c.upper(), "Artist", "Album", "", "Rock", 1, i + 1) for i, c in enumerate("abcdef")]
queue = []
for old, new in (("/m/c.flac", "/m/03 c.flac"), ("/m/a.flac", "/m/z.flac"), ("/m/x.flac", "/m/y.flac"),
                 ("/m/b.flac", "/m/b.flac"), ("/m/d.flac", "/m/e.flac"), ("/m/f.flac", "/m/06 f.flac")):
    q = PlayQueue(library=[Song(**vars(s)) for s in LIB], context=[s.path for s in LIB], seed=7)
    q.start("/m/a.flac")
    q.play_next(["/m/f.flac", "/m/c.flac"])
    q.disliked = {"/m/c.flac"}
    q.remove_upcoming(q.up_next().index("/m/d.flac"))
    ok = q.rename_path(old, new)
    queue.append({"old": old, "new": new, "ok": ok, "current": q.current, "order": list(q.order), "queued": list(q.queued),
                  "context": list(q.context), "up_next": q.up_next(), "disliked": sorted(q.disliked),
                  "removed": sorted(q.removed), "library": [s.path for s in q.library]})

# ----------------------------------------------------------------- all tags ---
def hexed(items):
    return [b.hex() for b in items]


def row_json(rows):
    return [[r.name, r.value, r.kind] for r in rows]


PICTURE = b"METADATA_BLOCK_PICTURE=" + b"A" * 40
VORBIS = [
    [b"TITLE=A Song", b"artist=Some Band", b"Album Artist=V", PICTURE, b"LYRICS=[00:01.00] la\n[00:02.00] la",
     b"COMMENT=one\ntwo\r\nthree", b"REPLAYGAIN_TRACK_GAIN=-6.50 dB", b"MOOD=", b"novalue", b"=empty name",
     b"unsyncedlyrics=la la", b"NOTE=" + "ü".encode() * 1001, b"T\xff=bad \xff bytes", "名前=値".encode(),
     b"COVERART=xxxx", b"SPACED=  two  spaces  "],
    [],
    [b"A=1", b"A=2", b"B=3"],
]
EDITS = [
    [[0, "TITLE", "A Song"], [1, "artist", "Some Band"]],
    [[0, "TITLE", "Another Song"], [1, "artist", "Some Band"], [None, "my field", "  a   value "]],
    [[1, "artist", "Some Band"], [0, "TITLE", "A Song"]],
    [],
    [[None, "x=y", "v"]], [[None, "", "v"]], [[None, "é", "v"]], [[None, "lyrics", "v"]], [[None, "n", " "]],
    [[None, "n" * 65, "v"]], [[None, "n", "v" * 1001]], [[3, "COMMENT", "typed over"]], [[3, "COMMENT", "one …"]],
    [[9, "X", "y"], [None, "A", "1"], [None, "a", "2"]],
    [[2, "Album Artist", "V"], [2, "Album Artist", "V"], [0, "Title", "A Song"]],
]


def tried(make):
    try:
        return {"out": make()}
    except TagError as exc:
        return {"error": str(exc)}


vorbis = [{"comments": hexed(c), "rows": row_json(tf.vorbis_rows(c)),
           "edits": [dict(new=e, **tried(lambda: hexed(tf.edit_vorbis(list(c), [tuple(x) for x in e])))) for e in EDITS]}
          for c in VORBIS]


def frames_for(major):
    def text(fid, value):
        enc, raw, _ = embed._enc(value, major)
        return (fid, b"\x00\x00", bytes([enc]) + raw)

    def txxx(desc, value):
        enc, d, term = embed._enc(desc, major)
        return (b"TXXX", b"\x00\x00", bytes([enc]) + d + term + embed._enc(value, major)[1])

    return [text(b"TIT2", "A Song"), text(b"TPE1", "Some Band"), txxx("MOOD", "calm"),
            (b"APIC", b"\x00\x00", b"\x00image/png\x00\x03\x00PNGDATA"), txxx("replaygain_track_gain", "-6.50 dB"),
            (b"USLT", b"\x00\x00", embed._uslt("la la", major)), (b"COMM", b"\x00\x00", embed._uslt("a comment\nline 2", major)),
            (b"TXXX", b"\x00\x00", b"\x00latin \xe9\x00caf\xe9"), (b"TXXX", b"\x00\x00", b"\x00lines\x00one\ntwo"),
            (b"TXXX", b"\x00\x40" if major == 3 else b"\x00\x04", b"\x00packed\x00zz"),
            (b"TCON", b"\x00\x00", b"\x03Rock\x00Pop\x00"), (b"PRIV", b"\x00\x00", b"owner\x00\x01\x02\x03"),
            (b"TXXX", b"\x00\x00", b"\x02\x00B\x00E\x00\x00\x00b\x00e"), (b"WOAR", b"\x00\x00", b"http://example.invalid/"),
            (b"TLEN", b"\x00\x00", b""), txxx("", "no description"), txxx("日本語", "値 ♪")]


ID3_EDITS = [
    [[0, "MOOD", "calm"], [1, "replaygain_track_gain", "-6.50 dB"], [2, "latin é", "café"], [3, "lines", "one …"],
     [4, "BE", "be"], [5, "", "no description"], [6, "日本語", "値 ♪"]],
    [[0, "MOOD", "happy"], [None, " New  Field ", " its   value "], [6, "日本語", "値 ♪"]],
    [],
    [[None, "MOOD", "a"], [None, "MOOD", "b"]],
    [[0, "MOOD", "calm"], [None, "MOOD", "b"]],
    [[None, "", "v"]], [[None, "n", ""]], [[3, "lines", "typed"]], [[5, "", "changed"]], [[None, "ü" * 65, "v"]],
]
id3 = []
for major in (3, 4):
    fr = frames_for(major)
    id3.append({"major": major, "frames": [[f.decode("latin-1"), fl.hex(), b.hex()] for f, fl, b in fr],
                "rows": row_json(tf.id3_rows(major, fr)),
                "edits": [dict(new=e, **tried(lambda: [[f.decode("latin-1"), fl.hex(), b.hex()] for f, fl, b in
                                                      tf.edit_id3(major, list(fr), [tuple(x) for x in e])]))
                          for e in ID3_EDITS]})

kinds = [[p, tf.all_tags_kind(p), tf.other_note(p)] for p in ("/m/a.flac", "/m/a.OGG", "/m/a.opus", "/m/a.oga",
                                                               "/m/a.Mp3", "/m/a.m4a", "/m/a.wav", "/m/noext", "/m/a.wv")]

with open(OUT, "w", encoding="utf-8") as fh:
    json.dump({"formats": formats, "format_errors": format_errors, "names": names, "name_errors": name_errors,
               "safe": safe, "case": case, "replace": replace, "song_tags": song_tags,
               "items": [[p, t] for p, t in ITEMS], "plans": plans, "existing": EXISTING, "renames": renames,
               "summaries": summaries, "queue": queue, "vorbis": vorbis, "id3": id3, "kinds": kinds,
               "lists": {"fields": tf.FIELD_LIST, "functions": tf.FUNCTION_LIST, "name_fields": tf.NAME_FIELD_LIST,
                         "text_fields": list(tf.TEXT_FIELDS), "case_modes": list(tf.CASE_MODES),
                         "case_labels": [tf.CASE_LABELS[m] for m in tf.CASE_MODES], "id3_note": tf.ID3_NOTE,
                         "protected_note": tf.PROTECTED_NOTE, "id3_fields": tf.ID3_FIELDS}},
              fh, indent=0, ensure_ascii=False)
print(len(formats), "formats,", len(names), "names,", len(plans) + len(renames), "plans ->", OUT)
