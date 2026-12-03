"""The error log (2.6, item 12 of docs/player-spec.md): what goes wrong and what the
background work does, written to text files on this computer for finding and fixing
problems.  Nothing is sent anywhere.

Both apps write the same files (`rust/crates/core/src/applog.rs` writes byte for byte
what this module writes; `rust/tools/gen_applog_vectors.py` checks it):

* The folder is ``logs`` in the data folder (`store.data_dir()`), or ``$REALHIRES_LOGS``.
* One file per local day, ``YYYY-MM-DD.log`` (UTF-8, "\\n" line ends).  Files older than
  `KEEP_DAYS` days are removed, and the oldest ones while all of them together are above
  `MAX_TOTAL_BYTES` (never today's; once today's file alone is that large, nothing more is
  written to it).  Other files in the folder are never touched.
* An entry is ``<time> <LEVEL> <source>: <text>``, the time local with milliseconds
  (``2026-12-02 23:46:43.123``), the level ``ERROR``, ``WARNING`` or ``INFO`` padded to
  seven characters, the source a short lower-case word (``playback``, ``scan``, ``fix``,
  ``moods``, ``loudness``, ``lyrics``, ``musicbrainz``, ``coverart``, ``location``,
  ``vst``, ``thread``, ``app``...).  The text's further lines follow, each indented by
  four spaces, so FFmpeg's whole output stays with its entry.
* Keys, tokens, passwords, cookies and the Authorization header are replaced by
  ``[hidden]`` before anything is written (`redact()`).

Nothing is written until a program asks for it: the apps call `start_app()`, the
command-line tool `use_file()` for ``--log FILE``.  Writing never raises.
"""

from __future__ import annotations

import datetime
import os
import platform
import subprocess
import sys
import threading
import traceback
from dataclasses import dataclass
from typing import Callable, Iterable, List, Optional, Sequence, Tuple

LOGS_ENV = "REALHIRES_LOGS"
FOLDER_NAME = "logs"
SUFFIX = ".log"
KEEP_DAYS = 14
MAX_TOTAL_BYTES = 20 * 1024 * 1024
ERROR, WARNING, INFO = "ERROR", "WARNING", "INFO"
LEVELS = (ERROR, WARNING, INFO)
CONT = "    "                       # the indent of an entry's further lines
HIDDEN = "[hidden]"
MAX_ENTRY_CHARS = 65536             # longer texts keep their start and end
HEAD_CHARS = 16384                  # ... this much of the start
MAX_SOURCE = 32
MAX_SHOWN = 2000                    # entries the Show Log window keeps
TAIL_BYTES = 2 * 1024 * 1024        # read of each file when the window opens
DIAGNOSTIC_ERRORS = 10              # the last errors in Copy Diagnostic Information
# the level filter of the Show Log window: its choices and the levels each shows
FILTERS = ("Errors", "Warnings", "Everything")
FILTER_LEVELS = {"Errors": (ERROR,), "Warnings": (ERROR, WARNING), "Everything": LEVELS}

# names whose values are never written: "name=value", a quoted '"name": "value"', and
# (HEADER_NAMES only) a header line "Name: value"; "Bearer <token>" too
HEADER_NAMES = frozenset({"authorization", "proxy-authorization", "x-api-key", "api-key", "apikey",
                          "x-auth-token", "cookie", "set-cookie"})
SECRET_NAMES = HEADER_NAMES | frozenset({
    "key", "api_key", "token", "access_token", "refresh_token", "id_token", "auth", "auth_token", "password",
    "passwd", "pwd", "secret", "client_secret", "signature", "sig", "session", "sessionid", "private_key"})
_NAME_CHARS = frozenset("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-")
_VALUE_STOP = frozenset(" \t\n&;,\"'<>()[]{}")
_URL_STOP = frozenset("/?#@ \t\n\"'<>")
_SOURCE_CHARS = frozenset("abcdefghijklmnopqrstuvwxyz0123456789-")


# ------------------------------------------------------------- the texts ---
def redact(text: str) -> str:
    """`text` with every secret replaced by `HIDDEN`: the value after a name of
    `SECRET_NAMES` and "=" (``api_key=abc&x=1``), after such a name in quotes and ":"
    (``"token": "abc"``), after a name of `HEADER_NAMES` and ":" to the end of the line
    (``Authorization: Bearer abc``), the word after ``Bearer``, and the user part of an
    address (``https://user:pass@host``).  Names are matched without regard to case; a
    value in quotes ends at its closing quote or the end of the line, another value (but
    a header's) at a space, a line end or one of ``&;,"'<>()[]{}``."""
    out: List[str] = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c == ":" and text.startswith("://", i):
            k = i + 3
            while k < n and text[k] not in _URL_STOP:
                k += 1
            if k < n and text[k] == "@" and k > i + 3:
                out.append("://" + HIDDEN + "@")
                i = k + 1
            else:
                out.append("://")
                i += 3
            continue
        if c in _NAME_CHARS and (i == 0 or text[i - 1] not in _NAME_CHARS):
            j = i
            while j < n and text[j] in _NAME_CHARS:
                j += 1
            name = text[i:j]
            key = name.lstrip("-").lower()
            out.append(name)
            end = _secret_end(text, i, j, key)
            if end is not None:
                start, stop = end
                out.append(text[j:start] + HIDDEN)
                i = stop
            else:
                i = j
            continue
        out.append(c)
        i += 1
    return "".join(out)


def _secret_end(text: str, i: int, j: int, key: str) -> Optional[Tuple[int, int]]:
    """For the name text[i:j]: (where its value starts, where it ends), or None."""
    n = len(text)
    if key == "bearer":
        k = j
        while k < n and text[k] == " ":
            k += 1
        e = k
        while e < n and text[e] not in " \t\n":
            e += 1
        return (k, e) if k > j and e > k else None
    if key not in SECRET_NAMES:
        return None
    k = j
    quote = text[i - 1] if i > 0 and text[i - 1] in "\"'" else ""
    if quote and k < n and text[k] == quote:
        k += 1
    while k < n and text[k] in " \t":
        k += 1
    if k >= n or text[k] not in "=:":
        return None
    sep = text[k]
    if sep == ":" and not quote and key not in HEADER_NAMES:
        return None
    k += 1
    while k < n and text[k] in " \t":
        k += 1
    if k < n and text[k] in "\"'":
        q = text[k]
        start = e = k + 1
        while e < n and text[e] != q and text[e] != "\n":
            e += 1
    elif sep == ":" and not quote:
        start = e = k
        while e < n and text[e] != "\n":
            e += 1
    else:
        start = e = k
        while e < n and text[e] not in _VALUE_STOP:
            e += 1
    return (start, e) if e > start else None


def clean_message(text: object) -> str:
    """The text as an entry holds it: line ends made "\\n", secrets hidden (`redact()`),
    control characters but tab and line end replaced by U+FFFD, spaces, tabs and line
    ends removed at both ends, and a text above `MAX_ENTRY_CHARS` characters shortened
    to its first `HEAD_CHARS` and its last characters."""
    s = str(text).replace("\r\n", "\n").replace("\r", "\n")
    s = redact(s)
    s = "".join(c if c in "\n\t" or (ord(c) >= 32 and ord(c) != 127) else "\ufffd" for c in s)
    s = s.strip(" \t\n")
    if len(s) > MAX_ENTRY_CHARS:
        left = len(s) - MAX_ENTRY_CHARS
        s = s[:HEAD_CHARS] + f"\n… {left} characters left out …\n" + s[len(s) - (MAX_ENTRY_CHARS - HEAD_CHARS):]
    return s


def clean_source(source: str) -> str:
    """A source as it is written: ASCII lower case, other characters but digits and "-"
    made "-", no "-" at either end, at most `MAX_SOURCE` characters, "app" when empty."""
    chars = []
    for c in str(source):
        c = c.lower() if "A" <= c <= "Z" else c
        chars.append(c if c in _SOURCE_CHARS else "-")
    s = "".join(chars).strip("-")[:MAX_SOURCE].strip("-")
    return s or "app"


def stamp(when: datetime.datetime) -> str:
    """'2026-12-02 23:46:43.123' (the local time with milliseconds)."""
    return when.strftime("%Y-%m-%d %H:%M:%S") + f".{when.microsecond // 1000:03d}"


@dataclass
class Entry:
    """One entry of the log."""
    time: str        # as written ('' for lines found before the first entry)
    level: str
    source: str
    message: str

    def text(self) -> str:
        """The entry as it is written (without the last line end)."""
        return render(self.time, self.level, self.source, self.message)


def render(time: str, level: str, source: str, message: str) -> str:
    lines = message.split("\n")
    head = f"{time} {level:<7} {source}:"
    if lines[0]:
        head += " " + lines[0]
    return "\n".join([head] + [CONT + ln for ln in lines[1:]])


def format_entry(time: str, level: str, source: str, message: object) -> str:
    """The text written for one entry, ending with "\\n"."""
    level = level if level in LEVELS else INFO
    return render(time, level, clean_source(source), clean_message(message)) + "\n"


def _is_stamp(s: str) -> bool:
    if len(s) != 23:
        return False
    for k, c in enumerate(s):
        want = {4: "-", 7: "-", 10: " ", 13: ":", 16: ":", 19: "."}.get(k)
        if want is not None:
            if c != want:
                return False
        elif c not in "0123456789":
            return False
    return True


def parse_head(line: str) -> Optional[Tuple[str, str, str, str]]:
    """(time, level, source, text) of an entry's first line, or None."""
    if len(line) < 25 or not _is_stamp(line[:23]) or line[23] != " ":
        return None
    rest = line[24:]
    level = next((lv for lv in LEVELS if rest.startswith(lv + " ")), None)
    if level is None:
        return None
    rest = rest[len(level):].lstrip(" ")
    colon = rest.find(":")
    source = rest[:colon] if colon > 0 else ""
    if not source or any(c not in _SOURCE_CHARS for c in source):
        return None
    text = rest[colon + 1:]
    if text.startswith(" "):
        text = text[1:]
    return line[:23], level, source, text


def parse(text: str) -> List[Entry]:
    """The entries of a log file's text.  An entry's further lines lose their indent;
    lines before the first entry are left out, other lines join the entry before them."""
    pieces = text.split("\n")
    if pieces and pieces[-1] == "":
        pieces.pop()
    entries: List[Entry] = []
    lines: List[List[str]] = []
    for line in pieces:
        if line.endswith("\r"):
            line = line[:-1]
        head = parse_head(line)
        if head is not None:
            entries.append(Entry(head[0], head[1], head[2], ""))
            lines.append([head[3]])
        elif entries:
            lines[-1].append(line[len(CONT):] if line.startswith(CONT) else line)
    for e, ls in zip(entries, lines):
        e.message = "\n".join(ls)
    return entries


def shown(entries: Iterable[Entry], choice: str) -> List[Entry]:
    """The entries the Show Log window shows with its level filter at `choice`."""
    levels = FILTER_LEVELS.get(choice, LEVELS)
    return [e for e in entries if e.level in levels]


def find_entry(entries: Sequence[Entry], time: str, source: str) -> Optional[int]:
    """The index of the last entry written at `time` (as `stamp()` gives it) by `source`,
    None when there is none (2.6, 1z: a click on a playback error opens its entry)."""
    for i in range(len(entries) - 1, -1, -1):
        if entries[i].time == time and entries[i].source == source:
            return i
    return None


def entries_text(entries: Iterable[Entry]) -> str:
    """The entries as the log holds them (Copy in the Show Log window)."""
    return "".join(e.text() + "\n" for e in entries)


# ------------------------------------------------------------- the files ---
def folder() -> str:
    """Where the log files are: $REALHIRES_LOGS, else ``logs`` in the data folder."""
    env = os.environ.get(LOGS_ENV)
    if env:
        return env
    from .store import data_dir

    return os.path.join(data_dir(), FOLDER_NAME)


def file_name(day: datetime.date) -> str:
    return f"{day.year:04d}-{day.month:02d}-{day.day:02d}{SUFFIX}"


def day_of(name: str) -> Optional[datetime.date]:
    """The day of a log file's name ('2026-12-02.log'), None for any other name."""
    if len(name) != 10 + len(SUFFIX) or not name.endswith(SUFFIX):
        return None
    s = name[:10]
    if s[4] != "-" or s[7] != "-" or any(c not in "0123456789" for c in s[:4] + s[5:7] + s[8:]):
        return None
    try:
        return datetime.date(int(s[:4]), int(s[5:7]), int(s[8:]))
    except ValueError:
        return None


def to_remove(files: Sequence[Tuple[str, int]], today: datetime.date) -> List[str]:
    """Which of the folder's files (name, size) go: the log files of days before the
    last `KEEP_DAYS` (today included), then the oldest while the rest is above
    `MAX_TOTAL_BYTES`, never today's or a later one.  Other names are never named."""
    dated = sorted((d, name, size) for name, size in files if (d := day_of(name)) is not None)
    first = today - datetime.timedelta(days=KEEP_DAYS - 1)
    gone = [name for d, name, _ in dated if d < first]
    kept = [(d, name, size) for d, name, size in dated if d >= first]
    total = sum(size for _, _, size in kept)
    for d, name, size in kept:
        if total <= MAX_TOTAL_BYTES or d >= today:
            break
        gone.append(name)
        total -= size
    return gone


def log_files(where: Optional[str] = None) -> List[str]:
    """The log files' names in the folder, oldest first."""
    try:
        names = os.listdir(where or folder())
    except OSError:
        return []
    return sorted(n for n in names if day_of(n) is not None)


def prune(where: Optional[str] = None, today: Optional[datetime.date] = None) -> List[str]:
    """Remove the files `to_remove()` names; returns their names."""
    where = where or folder()
    today = today or datetime.date.today()
    files = []
    for name in log_files(where):
        try:
            files.append((name, os.path.getsize(os.path.join(where, name))))
        except OSError:
            pass
    gone = to_remove(files, today)
    for name in gone:
        try:
            os.remove(os.path.join(where, name))
        except OSError:
            pass
    return gone


# ------------------------------------------------------------- writing ---
_LOCK = threading.Lock()
_MODE: Optional[str] = None        # None (nothing is written), "folder" or "file"
_WHERE: Optional[str] = None       # the folder (None: folder() at each write) or the file
_PRUNED: Optional[Tuple[str, datetime.date]] = None
_HOOKED = False


def use_folder(where: Optional[str] = None) -> None:
    """Write to the day files of `where` (None: `folder()`, read at every write)."""
    global _MODE, _WHERE, _PRUNED
    with _LOCK:
        _MODE, _WHERE, _PRUNED = "folder", where, None


def use_file(path: str) -> None:
    """Write every entry to this one file (the command-line tool's --log FILE)."""
    global _MODE, _WHERE
    with _LOCK:
        _MODE, _WHERE = "file", os.path.abspath(path)


def stop() -> None:
    """Write nothing from now on (tests)."""
    global _MODE, _WHERE, _PRUNED
    with _LOCK:
        _MODE, _WHERE, _PRUNED = None, None, None


def enabled() -> bool:
    return _MODE is not None


def log(level: str, source: str, message: object, now: Optional[datetime.datetime] = None) -> Optional[str]:
    """Write one entry; returns the file written to, None when nothing was written.
    Never raises."""
    global _PRUNED
    if _MODE is None:
        return None
    try:
        when = now or datetime.datetime.now()
        text = format_entry(stamp(when), level, source, message).encode("utf-8")
        with _LOCK:
            if _MODE is None:
                return None
            if _MODE == "file":
                path = str(_WHERE)
                parent = os.path.dirname(path)
                if parent:
                    os.makedirs(parent, exist_ok=True)
            else:
                where = _WHERE or folder()
                os.makedirs(where, exist_ok=True)
                day = when.date()
                if _PRUNED != (where, day):
                    _PRUNED = (where, day)
                    prune(where, day)
                path = os.path.join(where, file_name(day))
                try:
                    if os.path.getsize(path) >= MAX_TOTAL_BYTES:
                        return None
                except OSError:
                    pass
            with open(path, "ab") as f:
                f.write(text)
            return path
    except Exception:  # noqa: BLE001 - the log must never stop what it describes
        return None


def log_entry(level: str, source: str, message: object) -> str:
    """`log()` now; returns the time of the entry as written (`stamp()`), which
    `find_entry()` finds again, or '' when nothing was written (2.6, 1z)."""
    when = datetime.datetime.now()
    return stamp(when) if log(level, source, message, now=when) else ""


def error(source: str, message: object) -> Optional[str]:
    return log(ERROR, source, message)


def warning(source: str, message: object) -> Optional[str]:
    return log(WARNING, source, message)


def info(source: str, message: object) -> Optional[str]:
    return log(INFO, source, message)


def exception_text(exc: BaseException) -> str:
    """An exception's whole text: its message (its type when it has none), and FFmpeg's
    whole output when the exception carries it (`output`) and its message does not."""
    text = str(exc) or type(exc).__name__
    output = str(getattr(exc, "output", "") or "")
    if output.strip() and output.strip() not in text:
        text += "\n" + output.strip()
    return text


def failure(source: str, subject: str, exc: BaseException) -> Optional[str]:
    """Log an exception caught where the work goes on (`subject` says what failed)."""
    text = exception_text(exc)
    return error(source, f"{subject}: {text}" if subject else text)


def failures(source: str, *errors: type) -> Callable:
    """A decorator: the errors of `errors` that the function raises are logged with their
    whole text and raised again (the network clients' requests)."""
    import functools

    def wrap(fn):
        @functools.wraps(fn)
        def inner(*args, **kw):
            try:
                return fn(*args, **kw)
            except errors as exc:
                error(source, exception_text(exc))
                raise
        return inner
    return wrap


def scan_failure(r) -> Optional[str]:
    """Log a scan result that is an ERROR (the analysis failed) with its whole reason."""
    if getattr(r, "verdict", "") != "ERROR":
        return None
    return error("scan", f"{r.path} could not be analysed: " + "\n".join(getattr(r, "reasons", []) or []))


def traceback_text(exc_type, value, tb) -> str:
    return "".join(traceback.format_exception(exc_type, value, tb)).rstrip()


def install_hooks() -> None:
    """Log the threads that stop with an exception (threading.excepthook), once."""
    global _HOOKED
    if _HOOKED:
        return
    _HOOKED = True
    before = threading.excepthook

    def hook(args) -> None:
        if args.exc_type is not SystemExit:
            name = args.thread.name if args.thread is not None else "?"
            error("thread", f"The thread {name} stopped: "
                  + traceback_text(args.exc_type, args.exc_value, args.exc_traceback))
        before(args)

    threading.excepthook = hook


def install_tk_hook(root) -> None:
    """Log the exceptions of a Tk window's callbacks, then report them as Tk does."""
    before = root.report_callback_exception

    def hook(exc_type, value, tb) -> None:
        error("app", "A window action failed: " + traceback_text(exc_type, value, tb))
        before(exc_type, value, tb)

    root.report_callback_exception = hook


# ------------------------------------------------------------- reading ---
def _read_tail(path: str, limit: int = TAIL_BYTES) -> Tuple[bytes, int]:
    """The file's last `limit` bytes from a line start, and its size."""
    with open(path, "rb") as f:
        f.seek(0, os.SEEK_END)
        size = f.tell()
        start = max(0, size - limit)
        f.seek(start)
        data = f.read(size - start)
    if start > 0:
        cut = data.find(b"\n")
        data = data[cut + 1:] if cut >= 0 else b""
    return data, size


def read_entries(where: Optional[str] = None, limit: int = MAX_SHOWN,
                 keep: Optional[Callable[[Entry], bool]] = None) -> List[Entry]:
    """The last `limit` entries of the log (those `keep` accepts), oldest first."""
    where = where or folder()
    got: List[Entry] = []
    for name in reversed(log_files(where)):
        try:
            data, _ = _read_tail(os.path.join(where, name))
        except OSError:
            continue
        entries = parse(data.decode("utf-8", "replace"))
        if keep is not None:
            entries = [e for e in entries if keep(e)]
        got = entries + got
        if len(got) >= limit:
            break
    return got[-limit:] if limit else []


def last_errors(where: Optional[str] = None, count: int = DIAGNOSTIC_ERRORS) -> List[Entry]:
    return read_entries(where, count, keep=lambda e: e.level == ERROR)


class Follower:
    """Reads the log as it grows, for the Show Log window: `start()` gives the last
    entries, then each `poll()` the entries written since (by either app), going on in
    the next day's file when it appears."""

    def __init__(self, where: Optional[str] = None, limit: int = MAX_SHOWN):
        self.where = where
        self.limit = limit
        self.name: Optional[str] = None
        self.offset = 0
        self.rest = b""

    def folder(self) -> str:
        return self.where or folder()

    def start(self) -> List[Entry]:
        where = self.folder()
        names = log_files(where)
        self.name, self.offset, self.rest = (names[-1] if names else None), 0, b""
        got: List[Entry] = []
        for name in reversed(names):
            try:
                data, size = _read_tail(os.path.join(where, name))
            except OSError:
                continue
            if name == self.name:
                self.offset = size
                cut = data.rfind(b"\n") + 1
                self.rest, data = data[cut:], data[:cut]
            got = parse(data.decode("utf-8", "replace")) + got
            if len(got) >= self.limit:
                break
        return got[-self.limit:]

    def poll(self) -> List[Entry]:
        names = log_files(self.folder())
        if not names:
            self.name, self.offset, self.rest = None, 0, b""
            return []
        out: List[Entry] = []
        newest = names[-1]
        if self.name != newest:
            if self.name in names:   # the day changed: the rest of the day before first
                out += self._read(self.name)
            self.name, self.offset, self.rest = newest, 0, b""
        out += self._read(newest)
        return out

    def _read(self, name: str) -> List[Entry]:
        path = os.path.join(self.folder(), name)
        try:
            size = os.path.getsize(path)
            if size < self.offset:   # made again: from its start
                self.offset, self.rest = 0, b""
            if size == self.offset:
                return []
            with open(path, "rb") as f:
                f.seek(self.offset)
                data = f.read(size - self.offset)
        except OSError:
            return []
        self.offset += len(data)
        data = self.rest + data
        cut = data.rfind(b"\n") + 1
        self.rest, data = data[cut:], data[:cut]
        return parse(data.decode("utf-8", "replace"))


# ------------------------------------------------------ the facts at start ---
_FACTS: dict = {}
_FACTS_LOCK = threading.Lock()


def app_line(version: str, flavour: str) -> str:
    from . import APP_NAME

    return f"{APP_NAME} {version} ({flavour})"


def startup_lines(app: str, system: str, ffmpeg: str, device: Optional[str]) -> List[str]:
    lines = [app, f"System: {system}", f"FFmpeg: {ffmpeg}"]
    if device is not None:
        lines.append(f"Sound output: {device or 'System default'}")
    return lines


def startup_text(app: str, system: str, ffmpeg: str, device: Optional[str]) -> str:
    """The first entry of a start: what started, on which system, with which FFmpeg
    and sound output (None: the command-line tool, which plays nothing)."""
    lines = startup_lines(app, system, ffmpeg, device)
    lines[0] = f"Started {lines[0]}"
    return "\n".join(lines)


def diagnostics(app: str, system: str, ffmpeg: str, device: Optional[str], where: str,
                errors: Sequence[Entry]) -> str:
    """Copy Diagnostic Information: version, system, FFmpeg, sound output, the log
    folder and the last errors (oldest first), for pasting into an issue."""
    lines = startup_lines(app, system, ffmpeg, device) + [f"Log folder: {where}", ""]
    if errors:
        lines.append(f"Last errors ({len(errors)}, the newest last):")
        lines += [e.text() for e in errors]
    else:
        lines.append(f"Last errors: none in the last {KEEP_DAYS} days.")
    return "\n".join(lines) + "\n"


def os_release(text: str) -> str:
    """PRETTY_NAME of /etc/os-release's text ('' when it has none)."""
    for line in text.splitlines():
        if line.startswith("PRETTY_NAME="):
            v = line[len("PRETTY_NAME="):].strip()
            if len(v) >= 2 and v[0] == v[-1] and v[0] in "\"'":
                v = v[1:-1]
            return v.strip()
    return ""


def system_text() -> str:
    """'Linux 6.8.0 (x86_64), Ubuntu 24.04 LTS', 'macOS 14.5 (arm64)', 'Windows 10.0.22631 (AMD64)'."""
    with _FACTS_LOCK:
        if "system" not in _FACTS:
            name, release, machine, extra = platform.system() or sys.platform, platform.release(), \
                platform.machine(), ""
            if name == "Darwin":
                name, release = "macOS", platform.mac_ver()[0] or release
            elif name == "Windows":
                release = platform.version() or release
            elif name == "Linux":
                try:
                    with open("/etc/os-release", encoding="utf-8", errors="replace") as f:
                        extra = os_release(f.read())
                except OSError:
                    pass
            text = f"{name} {release}".strip() + (f" ({machine})" if machine else "")
            _FACTS["system"] = text + (f", {extra}" if extra else "")
        return str(_FACTS["system"])


def ffmpeg_text() -> str:
    """The first line of `ffmpeg -version` and which FFmpeg it is (asked once)."""
    with _FACTS_LOCK:
        if "ffmpeg" not in _FACTS:
            from .probe import _no_window, tool

            path = tool("ffmpeg")
            try:
                out = subprocess.run([path, "-version"], capture_output=True, text=True, encoding="utf-8",
                                     errors="replace", timeout=20, **_no_window())
                first = (out.stdout.strip().splitlines() or [""])[0].strip()
                text = f"{first or 'no version'} ({path})"
            except (OSError, subprocess.TimeoutExpired) as exc:
                text = f"not working ({path}: {exc})"
            _FACTS["ffmpeg"] = text
        return str(_FACTS["ffmpeg"])


def python_flavour() -> str:
    frozen = ", packaged" if getattr(sys, "frozen", False) else ""
    return f"Python version on Python {platform.python_version()}{frozen}"


def start_app(device: Optional[str], wait: bool = False) -> Optional[threading.Thread]:
    """An app starts: its log goes to the day files, stopped threads are logged, and the
    start's facts are written (in a thread: asking FFmpeg its version takes a moment)."""
    from . import __version__

    use_folder()
    install_hooks()

    def facts() -> None:
        info("app", startup_text(app_line(__version__, python_flavour()), system_text(), ffmpeg_text(), device))

    if wait:
        facts()
        return None
    t = threading.Thread(target=facts, name="log-start", daemon=True)
    t.start()
    return t


def diagnostic_text(device: Optional[str]) -> str:
    """Copy Diagnostic Information of the Python app."""
    from . import __version__

    return diagnostics(app_line(__version__, python_flavour()), system_text(), ffmpeg_text(), device, folder(),
                       last_errors())


__all__ = ["LOGS_ENV", "KEEP_DAYS", "MAX_TOTAL_BYTES", "LEVELS", "ERROR", "WARNING", "INFO", "FILTERS",
           "FILTER_LEVELS", "HIDDEN", "Entry", "redact", "clean_message", "clean_source", "format_entry", "render",
           "parse", "parse_head", "stamp", "shown", "entries_text", "folder", "file_name", "day_of", "to_remove",
           "log_files", "prune", "use_folder", "use_file", "stop", "enabled", "log", "error", "warning", "info",
           "failure", "failures", "exception_text", "scan_failure", "install_hooks", "install_tk_hook",
           "read_entries", "last_errors", "Follower",
           "app_line", "startup_text", "diagnostics", "os_release", "system_text", "ffmpeg_text", "start_app",
           "diagnostic_text"]
