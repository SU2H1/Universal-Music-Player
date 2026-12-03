#!/usr/bin/env python3
"""Write rust/crates/core/tests/python_applog.json: the Python answers of
realhires/applog.py (2.6, item 12: the error log) for the Rust port to match
(applog_vectors.rs), so both apps write and read the same files: hidden secrets, cleaned
texts and sources, whole entries as written, parsed files, day file names, which files are
removed, the level filter, the start entry and Copy Diagnostic Information.

Run it after changing realhires/applog.py (tests/test_applog_26.py checks that the file
is current; it passes another output path).
"""

import datetime
import hashlib
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)

from realhires import applog  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "rust", "crates", "core", "tests", "python_applog.json")

REDACT = [
    "", "nothing secret here", "GET https://lrclib.net/api/get?track_name=Song&artist_name=A failed",
    "GET https://x.example/api?api_key=abc123&q=1 failed", "?key=K1;token=T2,sig=S3 end", "KEY=Upper&Token=x",
    "Authorization: Bearer abc.def-ghi", "  authorization:   Basic dXNlcjpwYXNz\nnext line",
    "Proxy-Authorization: Negotiate xyz", "X-Api-Key: 0123", "Cookie: a=1; b=2\nSet-Cookie: c=3",
    '{"token": "abc", "x": 1}', "{'password': 'p w', 'user': 'me'}", '{"api_key":"k", "token": 12345, "n": 2}',
    '"secret" : "unterminated\nline two"', "password=hunter2 rest", "passwd = spaced", "pwd=", "token=\"quoted value\"",
    "use Bearer abc.def now", "Bearer", "bearer  two-spaces", "Bearer\tno", "https://user:pw@host/path",
    "ftp://token@example.com", "https://host/a@b", "see https://@host", "mailto:me@example.com",
    "Unknown key: foo", "monkey=banana", "keys=1 key-id=2", "--api-key=abc --key abc", "x-api-key=v",
    "session=s1 sessionid=s2 client_secret=c3 private_key=p4 id_token=i5 refresh_token=r6 access_token=a7",
    "auth=a auth_token=b signature=c", "key==", "key=[hidden]", "Authorization: [hidden]",
    "日本語 token=値 キー", "token=日本語の値 次", "tab\ttoken=\tx", "a=b&c=d", "café key=été",
    "error: key: value (not a header)", "Api-Key: 42 and more", "path?key=a)b", "x='key'=v",
]

CLEAN = [
    "", "   ", "one line", "first\r\nsecond\rthird\n", "\n\n  leading and trailing  \n\t\n", "a\x00b\x07c\x1bd\x7fe",
    "tab\tkept", "lines\n\n\nwith blanks", "token=abc\r\nnext", "\x0bvertical\x0cfeed", "日本語\nテキスト",
    "trailing spaces on lines   \nsecond   ", "\u0085next-line\u2028sep",
]
LONG = ["x" * 70000, ("abc\n" * 20000) + "token=end", "é" * 65537, "y" * 65536]

SOURCES = ["playback", "Scan", "Play Back!", "", "---", "LRCLIB/api", "mood_analysis", "a" * 40, "-x-",
           "Ä", "  space  ", "ab-" + "c" * 40, "x9-Y8"]

FORMAT = [
    ("2026-12-02 23:46:43.123", "ERROR", "playback", "FFmpeg could not decode this file:\n[flac @ 0x1] invalid sync code\n"
     "Error while decoding stream #0:0"),
    ("2026-12-02 00:00:00.000", "WARNING", "lyrics", "lrclib.net is busy; trying again in 1.2 s"),
    ("2026-01-09 08:07:06.005", "INFO", "app", "Started X\nSystem: Linux\n\nFFmpeg: y"),
    ("2026-01-09 08:07:06.005", "DEBUG", "Weird Source", "unknown level"),
    ("2026-01-09 08:07:06.005", "ERROR", "scan", ""),
    ("2026-01-09 08:07:06.005", "ERROR", "scan", "\nstarts on the second line"),
    ("2026-01-09 08:07:06.005", "ERROR", "musicbrainz", "GET https://u:p@musicbrainz.org/ws/2/release?token=t"),
    ("2026-01-09 08:07:06.005", "INFO", "vst", "    indented first line\n    indented second"),
]

PARSE = [
    "",
    "2026-12-02 23:46:43.123 ERROR   playback: one\n",
    "2026-12-02 23:46:43.123 ERROR   playback: one\n    two\n    \n    four\n2026-12-02 23:46:44.000 INFO    app: x\n",
    "stray line before\n    stray continuation\n2026-12-02 23:46:43.123 WARNING lyrics: w\nnot indented\n",
    "2026-12-02 23:46:43.123 ERROR   scan:\n    second only\n",
    "2026-12-02 23:46:43.123 ERROR   scan:no space\r\n    crlf\r\n",
    "2026-12-02 23:46:43.123 INFO app: one space\n2026-12-02 23:46:43.123 ERROR  scan: two\n",
    "2026-12-02 23:46:43.123 FATAL   app: unknown level\n2026-12-02 23:46:43.123 ERROR   Bad Source: x\n",
    "2026-12-02 23:46:43.12 ERROR   app: short stamp\n2026-12-02T23:46:43.123 ERROR   app: T\n",
    "2026-12-02 23:46:43.123 ERROR   app: no end of line",
    "2026-12-02 23:46:43.123 ERROR   app: a\n\n\n2026-12-02 23:46:43.124 ERROR   app: b",
    "2026-12-02 23:46:43.123 ERROR   app: 日本語\n    テキスト\n",
    "2026-12-02 23:46:43.123 ERROR   : empty source\n2026-12-02 23:46:43.123 ERROR   app\n",
    "２０２６-12-02 23:46:43.123 ERROR   app: wide digits\n",
]

DAYS = ["2026-12-02.log", "2026-02-30.log", "2026-12-2.log", "2026-12-02.txt", "2026-12-02.log.bak", "x.log",
        "0000-01-01.log", "9999-12-31.log", "2026-13-01.log", "2024-02-29.log", "2023-02-29.log", "２０２６-12-02.log",
        "2026_12_02.log", ""]

BIG = 8 * 1024 * 1024
REMOVE = [
    ([("2026-11-18.log", 1), ("2026-11-19.log", 1), ("x.txt", 5), ("2026-12-02.log", 3)], "2026-12-02"),
    ([("2026-12-01.log", BIG), ("2026-11-30.log", BIG), ("2026-11-29.log", BIG), ("2026-12-02.log", 10)], "2026-12-02"),
    ([("2026-12-02.log", 25 * 1024 * 1024), ("2026-12-01.log", 1)], "2026-12-02"),
    ([("2026-12-03.log", 30 * 1024 * 1024), ("2026-12-01.log", 1)], "2026-12-02"),
    ([], "2026-12-02"),
    ([("notes.txt", 99 * 1024 * 1024)], "2026-12-02"),
    ([("2025-01-01.log", 1), ("2027-01-01.log", 1)], "2026-12-02"),
    ([("2026-12-01.log", BIG), ("2026-11-30.log", BIG), ("2026-12-02.log", BIG)], "2026-12-02"),
    ([("2026-12-01.log", 10 * 1024 * 1024), ("2026-11-30.log", 10 * 1024 * 1024)], "2026-12-02"),
    ([("2026-12-01.log", 10 * 1024 * 1024), ("2026-11-30.log", 10 * 1024 * 1024 + 1)], "2026-12-02"),
]

STAMPS = [(2026, 12, 2, 23, 46, 43, 123456), (2026, 1, 9, 8, 7, 6, 5999), (1999, 12, 31, 23, 59, 59, 999999),
          (2026, 6, 1, 0, 0, 0, 0)]

OS_RELEASE = ['NAME="Ubuntu"\nPRETTY_NAME="Ubuntu 24.04 LTS"\n', "PRETTY_NAME='AlmaLinux 8.10 (Cerulean Leopard)'",
              "PRETTY_NAME=Debian\n", "NAME=x\n", "", 'PRETTY_NAME="unbalanced\n', 'PRETTY_NAME=""\nPRETTY_NAME="second"',
              ' PRETTY_NAME="indented"']


def sha1(s: str) -> str:
    return hashlib.sha1(s.encode("utf-8")).hexdigest()


def entry(e):
    return {"time": e.time, "level": e.level, "source": e.source, "message": e.message, "text": e.text()}


entries = applog.parse(
    "2026-12-02 10:00:00.000 INFO    app: started\n2026-12-02 10:00:01.000 WARNING lyrics: busy\n"
    "2026-12-02 10:00:02.000 ERROR   playback: failed\n    FFmpeg said so\n")
FIND = applog.parse(
    "2026-12-02 10:00:00.000 INFO    app: started\n2026-12-02 10:00:02.000 ERROR   playback: /a.flac: failed\n"
    "2026-12-02 10:00:02.000 ERROR   scan: /a.flac: failed\n2026-12-02 10:00:02.000 ERROR   playback: /b.flac: x\n"
    "    FFmpeg said:\n    [flac] invalid sync code\n2026-12-02 10:00:03.500 WARNING playback: chain\n")
FIND_CASES = [("2026-12-02 10:00:02.000", "playback"), ("2026-12-02 10:00:02.000", "scan"),
              ("2026-12-02 10:00:00.000", "app"), ("2026-12-02 10:00:03.500", "playback"),
              ("2026-12-02 10:00:01.000", "playback"), ("", "playback"), ("2026-12-02 10:00:02.000", "")]
data = {
    "constants": {"keep_days": applog.KEEP_DAYS, "max_total_bytes": applog.MAX_TOTAL_BYTES, "hidden": applog.HIDDEN,
                  "levels": list(applog.LEVELS), "filters": list(applog.FILTERS), "cont": applog.CONT,
                  "max_entry_chars": applog.MAX_ENTRY_CHARS, "head_chars": applog.HEAD_CHARS,
                  "max_source": applog.MAX_SOURCE, "max_shown": applog.MAX_SHOWN,
                  "diagnostic_errors": applog.DIAGNOSTIC_ERRORS, "logs_env": applog.LOGS_ENV,
                  "header_names": sorted(applog.HEADER_NAMES), "secret_names": sorted(applog.SECRET_NAMES)},
    "redact": [{"text": t, "out": applog.redact(t)} for t in REDACT],
    "clean": [{"text": t, "out": applog.clean_message(t)} for t in CLEAN + REDACT],
    "long": [{"text_sha1": sha1(t), "text_len": len(t), "kind": i, "out_sha1": sha1(applog.clean_message(t)),
              "out_len": len(applog.clean_message(t)), "out_head": applog.clean_message(t)[:20],
              "out_tail": applog.clean_message(t)[-20:]} for i, t in enumerate(LONG)],
    "sources": [{"source": s, "out": applog.clean_source(s)} for s in SOURCES],
    "format": [{"time": t, "level": lv, "source": s, "message": m, "out": applog.format_entry(t, lv, s, m)}
               for t, lv, s, m in FORMAT],
    "parse": [{"text": t, "entries": [entry(e) for e in applog.parse(t)]} for t in PARSE],
    "days": [{"name": n, "day": (lambda d: d.isoformat() if d else None)(applog.day_of(n))} for n in DAYS],
    "file_names": [{"day": d, "name": applog.file_name(datetime.date.fromisoformat(d))}
                   for d in ("2026-12-02", "0001-01-01", "2026-01-09")],
    "remove": [{"files": [list(f) for f in files], "today": today,
                "out": applog.to_remove(files, datetime.date.fromisoformat(today))} for files, today in REMOVE],
    "stamps": [{"parts": list(p), "out": applog.stamp(datetime.datetime(*p))} for p in STAMPS],
    "shown": [{"choice": c, "levels": [e.level for e in applog.shown(entries, c)],
               "text": applog.entries_text(applog.shown(entries, c))} for c in applog.FILTERS + ("Other",)],
    "startup": [{"app": a, "system": s, "ffmpeg": f, "device": d, "out": applog.startup_text(a, s, f, d)}
                for a, s, f, d in [("Universal Music Player 2.6.0 (Rust version)", "Linux 6.8 (x86_64)",
                                    "ffmpeg version 7.1 (/usr/bin/ffmpeg)", ""),
                                   ("X 1 (Python version)", "macOS 14.5 (arm64)", "not working", "USB DAC"),
                                   ("Real-Hi-Res command line 2.6.0 (Rust version)", "Windows 10.0.22631 (AMD64)",
                                    "ffmpeg version n7.1", None)]],
    "diagnostics": [
        {"app": "A 1 (Rust version)", "system": "Linux", "ffmpeg": "ffmpeg 7", "device": "", "folder": "/tmp/logs",
         "errors": [entry(e) for e in entries if e.level == "ERROR"],
         "out": applog.diagnostics("A 1 (Rust version)", "Linux", "ffmpeg 7", "", "/tmp/logs",
                                   [e for e in entries if e.level == "ERROR"])},
        {"app": "A 1 (Python version)", "system": "Windows", "ffmpeg": "n7", "device": "Speakers",
         "folder": "C:\\Users\\me\\AppData\\Local\\RealHiRes\\logs", "errors": [],
         "out": applog.diagnostics("A 1 (Python version)", "Windows", "n7", "Speakers",
                                   "C:\\Users\\me\\AppData\\Local\\RealHiRes\\logs", [])},
    ],
    "app_line": {"version": "2.6.0", "flavour": "Rust version", "out": applog.app_line("2.6.0", "Rust version")},
    "os_release": [{"text": t, "out": applog.os_release(t)} for t in OS_RELEASE],
    # 2.6, 1z: the entry a click on a playback error opens
    "find": [{"entries": [entry(e) for e in FIND], "time": t, "source": s, "out": applog.find_entry(FIND, t, s)}
             for t, s in FIND_CASES],
}
with open(OUT, "w", encoding="utf-8") as f:
    json.dump(data, f, ensure_ascii=False, indent=1)
    f.write("\n")
print(f"wrote {OUT}")
