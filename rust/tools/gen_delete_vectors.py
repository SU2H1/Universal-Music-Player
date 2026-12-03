#!/usr/bin/env python3
"""Write rust/crates/core/tests/python_delete.json: the Python answers of 2.6's item 1ab
(Deleting songs, Remove from Library) for the Rust port to match (delete_vectors.rs):

* realhires/trash.py's pure parts: the freedesktop.org ``.trashinfo`` text (``Path=``'s
  escaping, the deletion date, a top directory's relative path), the names taken in a
  trash folder, a song's own lyrics files, a folder left empty, and the fixed texts;
* ``PlayQueue.forget()``: deleted songs leaving the queue (the order before and after
  the current song, the queued songs, the list), with the moves around it;
* ``PlayerState.forget_song()``: a deleted song's like, dislike, colour label and last
  song.

Run it after changing them (tests/test_delete_songs_26.py checks that the file is current;
it passes another output path).
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)

from realhires import playerstate, trash  # noqa: E402
from realhires.playqueue import PlayQueue, Song  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "rust", "crates", "core", "tests", "python_delete.json")

paths = ["/home/mira/Music/Aurora Fields/Northern Lights/01 First Light.flac", "/m/a b/c.flac",
         "/m/日本語/歌.flac", "/m/Ünïcode – dash.mp3", "/m/100% #1?;+&=@$,[]{}|\\^`\"<>.flac",
         "/m/safe-._~/A-Z_a-z0-9.ogg", "/m/!*'().wav", "/m/tab\there", "relative/path.flac", "/", ""]
encode = [[p, trash.encode_path(p)] for p in paths]
dates = [[d, trash.deletion_date(*d)] for d in ((2026, 12, 3, 4, 5, 6), (1999, 1, 31, 23, 59, 59),
                                                 (2026, 2, 28, 0, 0, 0), (12, 1, 1, 9, 8, 7))]
info_texts = [[v, d, trash.info_text(v, d)] for v, d in (("/m/a%20b.flac", "2026-12-03T04:05:06"),
                                                         ("Music/x.flac", "1999-01-31T23:59:59"), ("", ""))]
names = [[n, k, trash.trash_name(n, k)] for n, k in (("a.flac", 0), ("a.flac", 1), ("a.flac", 2), ("a.flac", 10),
                                                     ("Album", 3), (".hidden", 2), ("歌.flac", 4))]
values = [[p, t, trash.info_path_value(p, t)] for p, t in (
    ("/media/usb/Music/a b.flac", "/media/usb"), ("/media/usb/Music/a b.flac", "/media/usb/"),
    ("/media/usb/Music/a.flac", "/media/other"), ("/media/usbstick/a.flac", "/media/usb"),
    ("/srv/m/歌.flac", "/"), ("/home/x/a.flac", None), ("/home/x/a.flac", ""), ("/media/usb", "/media/usb"))]
folder = ["01 A.flac", "01 A.lrc", "01 A.txt", "02 B.flac", "02 B.mp3", "02 B.lrc", "03 C.flac", "03 C.LRC",
          "03 C.lrc", "04 D.flac", "04 D.txt", "04 D.cue", "05 E.flac", "05 E.flac.lrc", ".hidden.flac", ".hidden.lrc",
          "06 F.flac", "06 F.TXT", "06 F.txt", "noext", "noext.lrc", "07 G.lrc", "08 H.txt.flac", "08 H.txt",
          "cover.jpg"]
sidecar_cases = [("01 A.flac", ["01 A.flac"]), ("02 B.flac", ["02 B.flac"]), ("02 B.flac", ["02 B.flac", "02 B.mp3"]),
                 ("02 B.mp3", ["02 B.mp3"]), ("03 C.flac", ["03 C.flac"]), ("04 D.flac", ["04 D.flac"]),
                 ("04 D.flac", ["04 D.flac", "04 D.cue"]), ("05 E.flac", ["05 E.flac"]),
                 (".hidden.flac", [".hidden.flac"]), ("06 F.flac", ["06 F.flac"]), ("noext", ["noext"]),
                 ("07 G.flac", ["07 G.flac"]), ("08 H.txt.flac", ["08 H.txt.flac"]), ("missing.flac", [])]
sidecars = [[n, folder, g, trash.own_sidecars(n, folder, g)] for n, g in sidecar_cases]
empties = [[ns, trash.left_empty(ns)] for ns in ([], [".DS_Store"], ["Thumbs.db", "desktop.ini", ".directory"],
                                                  ["THUMBS.DB"], ["cover.jpg"], [".DS_Store", "01 A.lrc"],
                                                  ["._.DS_Store"], ["ｔhumbs.db"])]

# the queue: songs deleted around the current one, then the player moving on
songs = [Song(path=f"/q/{album}/{n:02d}.flac", title=f"T{album}{n}", artist=f"Ar{album}", album=f"Al{album}",
              genre="G", disc=1, track=n) for album in "AB" for n in range(1, 7)]
everything = [s.path for s in songs]
forget_ops = ["next", "next", "play_next:9", "add:3", "forget:3,11", "next", "prev", "prev", "forget:1",
              "forget:0,2", "next", "move_on:4", "next", "forget:4,5,6", "set_shuffle:songs", "next", "auto",
              "forget:99", "set_repeat:album", "auto", "auto", "next"]
forget_runs = []
for shuffle in ("off", "songs", "library"):
    for repeat in ("off", "album"):
        q = PlayQueue(songs, everything[:8], shuffle=shuffle, repeat=repeat, seed=5, disliked={everything[6]})
        q.start(everything[2])
        steps = []
        for op in forget_ops:
            name, _, arg = op.partition(":")
            if name == "forget":
                picked = [everything[int(i)] if int(i) < len(everything) else "/q/none.flac" for i in arg.split(",")]
                result = q.forget(picked)
            elif name == "move_on":  # Delete Song… on the song playing: forget, next, forget again
                picked = [q.current] if q.current else []
                q.forget(picked)
                result = q.next()
                q.forget(picked)
            elif name == "next":
                result = q.next()
            elif name == "auto":
                result = q.next(auto=True)
            elif name == "prev":
                result = q.previous()
            elif name in ("play_next", "add"):
                picked = [everything[int(i)] for i in arg.split(",")]
                q.play_next(picked) if name == "play_next" else q.add_to_queue(picked)
                result = q.current
            elif name == "set_shuffle":
                q.set_shuffle(arg)
                result = q.current
            else:
                q.set_repeat(arg)
                result = q.current
            steps.append({"result": result, "current": q.current, "up_next": q.up_next(30), "queued": list(q.queued),
                          "pos": q.pos, "top": q.top, "inserted": sorted(q.inserted), "context": list(q.context),
                          "library": [s.path for s in q.library], "disliked": sorted(q.disliked),
                          "order": list(q.order)})
        forget_runs.append({"shuffle": shuffle, "repeat": repeat, "seed": 5, "disliked": [everything[6]],
                            "start": everything[2], "context": everything[:8], "steps": steps})

# the player state: a deleted song's like, dislike, colour label and last song go
state = {"liked": ["/m/a.flac", "/m/b.flac"], "disliked": ["/m/c.flac"],
         "playlists": [{"id": "p1", "name": "One", "created": 1.0, "songs": ["/m/b.flac", "/m/a.flac", "/m/c.flac"]}],
         "labels": {"song": {"/m/a.flac": "#ff3b30"}, "genre": {"/m/a.flac": "#007aff"}},
         "last": {"path": "/m/a.flac", "position": 12.5}}
forgets = []
for path in ("/m/a.flac", "/m/b.flac", "/m/c.flac", "/m/x.flac", ""):
    st = playerstate.PlayerState.from_json(state)
    forgets.append({"path": path, "changed": st.forget_song(path), "out": st.to_json()})

with open(OUT, "w", encoding="utf-8") as fh:
    json.dump({"encode": encode, "dates": dates, "info_texts": info_texts, "names": names, "values": values,
               "sidecars": sidecars, "empties": empties, "sidecar_exts": list(trash.SIDECAR_EXTS),
               "junk_names": list(trash.JUNK_NAMES), "messages": list(trash.MESSAGES),
               "bins": [trash.RECYCLE_BIN, trash.TRASH], "info_suffix": trash.INFO_SUFFIX,
               "songs": [s.__dict__ for s in songs], "forget_ops": forget_ops, "forget_runs": forget_runs,
               "state": state, "forgets": forgets}, fh, indent=0, ensure_ascii=False)
print(len(encode), "paths,", len(sidecars), "sidecar cases,", len(forget_runs), "queue runs,", len(forgets), "states")
