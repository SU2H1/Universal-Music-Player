#!/usr/bin/env python3
"""Write rust/crates/core/tests/python_layout.json: the Python answers of
realhires/layout.py (2.5, a layout of your own) for the Rust port to match
(layout_vectors.rs; the change cases start from `base`, `rename_tab` from `renamed`): the tables and messages, cleaning messy layouts, which keys are
entries, the default lists, the merge rule (`arrange()`, with hand-made and random
cases), the shown entries, every change (move, move_to, set_shown, set_value,
set_order, rename_tab), the start page, and layout files (the text written, and what
reading texts gives, errors included).

Run it after changing realhires/layout.py (tests/test_layout_25.py checks that the file
is current; it passes another output path).
"""

import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)

from realhires import layout as L  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "rust", "crates", "core", "tests", "python_layout.json")

rng = random.Random(25)

AV_SIDEBAR = L.sidebar_entries(["18c0a", "18c0b", "18c0c"], ["Hi-Res", "Jazz", "日本の歌"])
AV_LIBRARY = L.library_entries(["Hi-Res", "Jazz", "日本の歌"])

messy = [
    None, [], "x", 3, {},
    {"sidebar_order": ["stats", "library", "stats", "nonsense", 3, None, "playlist:", "playlist:p1", "tab:", "tab:Jazz",
                       "quality", "settings", "head:tabs", "head:nope", "x" * 301, "tab:" + "y" * 296],
     "sidebar_hidden": ["library", "settings", "quality", "quality", "songs", "head:history", "zzz", "tab:Jazz",
                        "new_tab", "playlist:p1", 7],
     "sidebar_side": "right", "sidebar_width": 251.5, "bar": "bottom", "library_order": ["stats", "songs", "library",
                                                                                         "head:library", "tab:Jazz",
                                                                                         "playlist:p1", "quality"],
     "library_hidden": ["folders", "folders", "settings", "tab:Jazz", ""], "cover": "right", "rows": "compact",
     "start": "playlist:p1", "unknown": {"a": 1}},
    {"sidebar_side": "middle", "sidebar_width": "300", "bar": "left", "cover": 1, "rows": None, "start": "settings"},
    {"sidebar_width": True}, {"sidebar_width": 10}, {"sidebar_width": 9999}, {"sidebar_width": 252.5},
    {"sidebar_width": 253.5}, {"sidebar_width": float("nan")}, {"sidebar_width": float("inf")},
    {"sidebar_width": -float("inf")}, {"sidebar_width": 1e300}, {"sidebar_width": -5}, {"sidebar_width": 200},
    {"sidebar_order": "songs", "library_order": {"a": 1}, "sidebar_hidden": "quality"},
    {"start": "last"}, {"start": "quality"}, {"start": "head:library"}, {"start": "new_tab"}, {"start": "tab:Jazz"},
    {"start": "library"}, {"start": 5}, {"start": "albums"},
    {"sidebar_order": ["k%d" % i for i in range(10)] + ["tab:t%d" % i for i in range(600)]},
    {"library_hidden": ["tab:z", "tab:a", "tab:é", "tab:Z", "songs"]},
]
clean = [{"in": m, "out": L.clean_layout(m)} for m in messy]

key_values = ["library", "head:library", "head:x", "songs", "quality", "settings", "new_playlist", "new_tab",
              "playlist:", "playlist:a", "tab:", "tab:b", "stats", "playlists", "moods", "foryou", "", 3, None,
              "x" * 300, "tab:" + "x" * 296, "tab:" + "x" * 297, "Library", "played", "recent"]
keys = [{"key": k, "sidebar": L.sidebar_key(k), "library": L.library_key(k), "page": L.page_key(k),
         "heading": isinstance(k, str) and L.is_heading(k), "name": L.entry_name(k) if isinstance(k, str) else "",
         "last": L.clean_last(k)} for k in key_values]

entry_cases = [([], []), (["a", "b"], ["T1"]), (["a", "a", "", "b"], ["T1", "T1", "", "T2"]),
               (["18c0a"], ["Hi-Res", "Jazz", "日本の歌"])]
entries = [{"playlists": p, "tabs": t, "sidebar": L.sidebar_entries(p, t), "library": L.library_entries(t)}
           for p, t in entry_cases]

arr_cases = [
    ([], ["a", "b", "c"]), (["c", "b", "a"], ["a", "b", "c"]), (["b"], ["a", "b", "c"]),
    (["c", "a"], ["a", "b", "c", "d"]), (["x", "c", "y"], ["a", "b", "c"]), (["a", "a", "b"], ["a", "b"]),
    (["d", "a"], ["a", "b", "c", "d", "e"]), ([], []), (["a"], []), (["b", "c"], ["a", "b", "c"]),
    (["c", "b"], ["a", "a", "b", "c"]),
]
letters = [chr(ord("a") + i) for i in range(12)]
for _ in range(60):
    avail = rng.sample(letters, rng.randint(0, len(letters)))
    pool = avail + ["x", "y", "z"]
    order = [rng.choice(pool) for _ in range(rng.randint(0, 14))] if pool else []
    arr_cases.append((order, avail))
arrange = [{"order": o, "available": a, "out": L.arrange(o, a)} for o, a in arr_cases]

layouts = [
    L.default_layout(),
    {"sidebar_hidden": ["tab:Hi-Res", "tab:Jazz", "tab:日本の歌", "new_tab"]},
    {"sidebar_hidden": ["songs", "folders", "albums", "artists", "album_artists", "genres", "years", "composers",
                        "moods", "quality"]},
    {"sidebar_order": ["head:history", "stats", "library", "head:library", "albums"],
     "sidebar_hidden": ["head:library", "played"]},
    {"sidebar_order": list(reversed(AV_SIDEBAR)), "library_order": list(reversed(AV_LIBRARY)),
     "library_hidden": ["stats", "tab:Jazz"]},
    {"sidebar_hidden": [k for k in AV_SIDEBAR if k != "library"]},
    {"library_hidden": [k for k in AV_LIBRARY]},
    {"sidebar_order": ["head:tabs", "head:history", "stats"], "sidebar_hidden": ["new_tab", "tab:Hi-Res"]},
]
shown = [{"layout": lay, "sidebar_rows": L.rows(lay, "sidebar", AV_SIDEBAR),
          "library_rows": L.rows(lay, "library", AV_LIBRARY),
          "sidebar": L.shown_sidebar(lay, AV_SIDEBAR), "foot": L.shown_foot(lay),
          "library": L.shown_library(lay, AV_LIBRARY)} for lay in layouts]

base = {"sidebar_order": ["stats", "albums"], "library_order": ["stats"], "sidebar_hidden": ["moods"]}
changes = []
for part, av in (("sidebar", AV_SIDEBAR), ("library", AV_LIBRARY)):
    for key in (av[0], av[3], av[-1], "tab:Jazz", "missing", "library", "settings"):
        for delta in (-1, 1, -100, 100, 0, 2):
            changes.append({"op": "move", "part": part, "key": key, "n": delta,
                            "out": L.move(base, part, av, key, delta)})
        for index in (-3, 0, 1, 5, len(av) - 1, len(av), 999):
            changes.append({"op": "move_to", "part": part, "key": key, "n": index,
                            "out": L.move_to(base, part, av, key, index)})
        for on in (False, True):
            changes.append({"op": "set_shown", "part": part, "key": key, "shown": on,
                            "out": L.set_shown(base, part, key, on)})
    changes.append({"op": "set_order", "part": part, "keys": ["tab:Jazz", "songs", "songs", "bad"],
                    "out": L.set_order(base, part, ["tab:Jazz", "songs", "songs", "bad"])})
for name, value in (("sidebar_side", "right"), ("sidebar_side", "up"), ("sidebar_width", 300), ("sidebar_width", 12),
                    ("sidebar_width", 299.5), ("sidebar_width", "wide"), ("bar", "bottom"), ("bar", "side"),
                    ("cover", "right"), ("rows", "compact"), ("rows", "tiny"), ("start", "last"),
                    ("start", "playlist:18c0a"), ("start", "settings"), ("start", "tab:Jazz")):
    changes.append({"op": "set_value", "name": name, "value": value,
                    "out": L.set_value(base, name, value)})
renamed = {"sidebar_order": ["tab:Jazz", "stats", "tab:Bebop"], "sidebar_hidden": ["tab:Jazz"],
           "library_order": ["tab:Rock", "tab:Jazz"], "library_hidden": ["tab:Jazz", "tab:Bebop"], "start": "tab:Jazz"}
for old, new in (("Jazz", "Bebop"), ("Jazz", "Jazz"), ("", "x"), ("Rock", "Pop"), ("Nope", "X")):
    changes.append({"op": "rename_tab", "old": old, "new": new,
                    "out": L.rename_tab(renamed, old, new)})

start = {"choices": L.start_choices(AV_SIDEBAR), "pages": []}
for st in ("library", "last", "albums", "playlist:18c0a", "playlist:gone", "tab:Jazz", "tab:Gone", "quality",
           "settings"):
    for last in ("", "stats", "playlist:18c0b", "playlist:gone", "settings", "quality", "head:tabs", "tab:Hi-Res"):
        lay = {"start": st}
        start["pages"].append({"layout": lay, "last": last, "out": L.start_page(lay, last, AV_SIDEBAR)})

texts_in = [
    L.layout_text(layouts[3]),
    L.layout_text(layouts[4]),
    "﻿" + L.layout_text(L.default_layout()),
    "not json", "[]", "{}", '{"format": "universal-music-player-layout", "version": 1}',
    '{"format": "universal-music-player-layout", "version": 1, "layout": []}',
    '{"format": "universal-music-player-layout", "version": 2, "layout": {}}',
    '{"format": "universal-music-player-layout", "version": 0, "layout": {}}',
    '{"format": "universal-music-player-layout", "version": true, "layout": {}}',
    '{"format": "universal-music-player-layout", "version": 1.0, "layout": {}}',
    '{"format": "universal-music-player-layout", "version": "1", "layout": {}}',
    '{"format": "universal-music-player-theme", "version": 1, "layout": {}}',
    '{"format": "universal-music-player-layout", "version": 1, "layout": {"bar": "bottom", "rows": "compact", '
    '"sidebar_width": 333, "start": "last", "extra": 1}}',
]
texts = []
for t in texts_in:
    try:
        texts.append({"text": t, "layout": L.parse_layout(t), "error": None})
    except L.LayoutError as exc:
        texts.append({"text": t, "layout": None, "error": str(exc)})
written = [{"layout": lay, "text": L.layout_text(lay)} for lay in layouts + [messy[5]]]

data = {
    "format": L.FORMAT, "version": L.VERSION, "max_file_bytes": L.MAX_FILE_BYTES, "max_entries": L.MAX_ENTRIES,
    "max_key": L.MAX_KEY, "widths": [L.SIDEBAR_MIN_WIDTH, L.SIDEBAR_WIDTH, L.SIDEBAR_MAX_WIDTH],
    "sides": list(L.SIDES), "bar_places": list(L.BAR_PLACES), "cover_sides": list(L.COVER_SIDES),
    "row_sizes": list(L.ROW_SIZES), "side_labels": L.SIDE_LABELS, "bar_labels": L.BAR_LABELS,
    "cover_labels": L.COVER_LABELS, "row_labels": L.ROW_LABELS, "start_last_label": L.START_LAST_LABEL,
    "sidebar": [list(e) for e in L.SIDEBAR], "foot": [list(e) for e in L.FOOT], "library": [list(e) for e in L.LIBRARY],
    "always": list(L.ALWAYS), "keys_order": list(L.KEYS), "messages": list(L.FIXED_MESSAGES),
    "default": L.default_layout(), "clean": clean, "keys": keys, "entries": entries, "arrange": arrange,
    "available_sidebar": AV_SIDEBAR, "available_library": AV_LIBRARY, "shown": shown, "base": base,
    "renamed": renamed, "changes": changes,
    "start": start, "texts": texts, "written": written,
}
with open(OUT, "w", encoding="utf-8") as fh:
    json.dump(data, fh, ensure_ascii=False, separators=(",", ":"))
    fh.write("\n")
print(f"wrote {OUT}")
