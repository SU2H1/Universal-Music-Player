"""Moving files to the system's Recycle Bin or Trash (2.6, item 1ab of docs/player-spec.md:
Delete Song…, Delete Album…).

Nothing is deleted for good: a song deleted in the player goes where the system keeps
deleted files, so it can be restored from there.  Each system has its own way:

* Windows: ``SHFileOperationW`` with ``FO_DELETE`` and ``FOF_ALLOWUNDO`` (the Recycle Bin),
  without questions or progress windows, through ctypes.  ``FOF_WANTNUKEWARNING`` makes
  Windows ask before it would delete a file for good instead (a drive without a Recycle
  Bin); "No" there leaves the file where it is.
* macOS: ``-[NSFileManager trashItemAtURL:resultingItemURL:error:]`` through the
  Objective-C runtime (ctypes, no PyObjC).
* Linux and other systems: the freedesktop.org Trash specification 1.0, written here.  A
  file on the home's file system goes to the home trash ``$XDG_DATA_HOME/Trash``
  (``files/<name>`` and ``info/<name>.trashinfo``, whose ``Path=`` is absolute); a file on
  another file system to its top directory's ``.Trash/$uid`` (when ``.Trash`` exists with
  the sticky bit and is no link) or ``.Trash-$uid`` (made when needed), whose ``Path=`` is
  relative to the top directory.  A file whose file system has neither is refused with a
  full sentence: it is never copied across file systems, never deleted.

Tests point ``$REALHIRES_TRASH`` at a folder, which then serves as the home trash for every
file on every system (with the freedesktop layout), so no test touches the real Trash.

The pure parts (``encode_path()``, ``deletion_date()``, ``info_text()``, ``trash_name()``,
``info_path_value()``, ``own_sidecars()``, ``left_empty()``) are the same in the Rust port
(``rust/crates/core/src/trash.rs``), checked by ``rust/tools/gen_delete_vectors.py`` ->
``python_delete.json``.  ``delete_songs()`` is the whole of Delete Song…: each song with its
own lyrics files, through ``embed.retrying()`` (so a song the player holds is let go of),
and then the song folders left empty.
"""

from __future__ import annotations

import errno
import os
import stat
import sys
import time
from dataclasses import dataclass, field
from typing import Callable, Dict, Iterable, List, Optional, Sequence, Tuple

TRASH_ENV = "REALHIRES_TRASH"
INFO_SUFFIX = ".trashinfo"
SIDECAR_EXTS = (".lrc", ".txt")   # a song's own lyrics files (lyrics.sidecar())
# files a system leaves in a folder by itself: a folder holding only these counts as empty
JUNK_NAMES = (".ds_store", "thumbs.db", "desktop.ini", ".directory")
MAX_NAMES = 10000                  # names tried in a trash folder before giving up
SAFE_BYTES = frozenset(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~/")

# what the place is called (the apps translate them)
RECYCLE_BIN = "Recycle Bin"
TRASH = "Trash"

# the fixed sentences of a refusal (the apps show them through tr_text())
NO_TRASH = "Its drive has no Trash folder that it could be moved to, so it was left where it is."
CANCELLED = "Moving it was cancelled, so it was left where it is."
NO_NAME = "The Trash has no free name for it."
NOT_MOVED = "The system did not move it."
MESSAGES = (NO_TRASH, CANCELLED, NO_NAME, NOT_MOVED)


class TrashError(OSError):
    """A file could not be moved to the Trash; `str()` is a full sentence."""

    def __init__(self, message: str, path: str = ""):
        super().__init__(errno.EIO, message)
        self.message = message
        self.path = path

    def __str__(self) -> str:
        return self.message


def bin_name(windows: Optional[bool] = None) -> str:
    """What the system calls the place: "Recycle Bin" on Windows, else "Trash"."""
    return RECYCLE_BIN if (os.name == "nt" if windows is None else windows) else TRASH


# ---------------------------------------------------------------- pure parts ---
def encode_path(path) -> str:
    """The ``Path=`` value's escaping (RFC 2396 as the specification asks, as GLib and KDE
    write it): the UTF-8 bytes of the path, every byte but the unreserved ASCII letters,
    digits, ``-._~`` and ``/`` as ``%XX`` (upper case)."""
    data = path if isinstance(path, bytes) else os.fsencode(path) if os.name != "nt" else path.encode("utf-8")
    return "".join(chr(b) if b in SAFE_BYTES else "%%%02X" % b for b in data)


def deletion_date(year: int, month: int, day: int, hour: int, minute: int, second: int) -> str:
    """``DeletionDate=``'s value, local time: YYYY-MM-DDThh:mm:ss."""
    return "%04d-%02d-%02dT%02d:%02d:%02d" % (year, month, day, hour, minute, second)


def info_text(path_value: str, date: str) -> str:
    """The text of a ``.trashinfo`` file."""
    return f"[Trash Info]\nPath={path_value}\nDeletionDate={date}\n"


def trash_name(name: str, n: int) -> str:
    """The name in the trash's ``files/`` at the n-th try (GLib's choice): the name itself,
    then ``name.2``, ``name.3``…"""
    return name if n <= 1 else f"{name}.{n}"


def info_path_value(path: str, topdir: Optional[str] = None) -> str:
    """``Path=`` for `path` (absolute, with "/"): the path itself in the home trash, the path
    relative to `topdir` in a top directory's trash."""
    if topdir:
        top = topdir.rstrip("/")
        if path.startswith(top + "/"):
            return encode_path(path[len(top) + 1:])
    return encode_path(path)


def _ascii_lower(text: str) -> str:
    return "".join(chr(ord(c) + 32) if "A" <= c <= "Z" else c for c in text)


def _splitext(name: str) -> Tuple[str, str]:
    """os.path.splitext() of a file name (leading dots do not start an extension)."""
    stem_start = len(name) - len(name.lstrip("."))
    i = name.rfind(".", stem_start)
    return (name[:i], name[i:]) if i > stem_start else (name, "")


def own_sidecars(name: str, names: Sequence[str], going: Iterable[str] = ()) -> List[str]:
    """The lyrics files that belong to the song `name` alone, among the file names `names`
    of its folder: ``<stem>.lrc`` and ``<stem>.txt`` (lyrics.sidecar()), unless another
    file with the same stem stays (`going`: the names of the songs deleted with it), such
    as ``Song.mp3`` beside ``Song.flac``, which shares them."""
    stem, ext = _splitext(name)
    going = set(going) | {name}
    names = list(names)
    out = []
    for side_ext in SIDECAR_EXTS:
        side = stem + side_ext
        if side == name or side not in names:
            continue
        shared = any(n != side and n not in going and _splitext(n)[0] == stem
                     and _ascii_lower(_splitext(n)[1]) not in SIDECAR_EXTS for n in names)
        if not shared:
            out.append(side)
    return out


def left_empty(names: Iterable[str]) -> bool:
    """Whether a folder holding the files `names` counts as empty: nothing, or only what a
    system leaves by itself (``.DS_Store``, ``Thumbs.db``, ``desktop.ini``, ``.directory``)."""
    return all(_ascii_lower(n) in JUNK_NAMES for n in names)


# --------------------------------------------------------- moving one file ---
def override() -> str:
    """The test trash folder ($REALHIRES_TRASH), or ""."""
    return os.environ.get(TRASH_ENV, "")


def move_to_trash(path: str, now: Optional[float] = None) -> str:
    """Move the file or folder `path` to the system's Recycle Bin or Trash; returns where
    it went when that is known (the freedesktop layout), else "".  Raises OSError (a
    TrashError with a full sentence, or the system's own error) and leaves it where it is."""
    path = os.path.abspath(path)
    if not os.path.lexists(path):
        raise FileNotFoundError(errno.ENOENT, os.strerror(errno.ENOENT), path)
    test = override()
    if test:
        return _freedesktop_put(path, test, None, now, test=True)
    if os.name == "nt":
        _windows(path)
        return ""
    if sys.platform == "darwin":
        _macos(path)
        return ""
    return _freedesktop(path, now)


def _windows(path: str) -> None:
    import ctypes
    from ctypes import wintypes

    class SHFILEOPSTRUCTW(ctypes.Structure):
        _fields_ = [("hwnd", wintypes.HWND), ("wFunc", wintypes.UINT), ("pFrom", wintypes.LPCWSTR),
                    ("pTo", wintypes.LPCWSTR), ("fFlags", ctypes.c_ushort), ("fAnyOperationsAborted", wintypes.BOOL),
                    ("hNameMappings", ctypes.c_void_p), ("lpszProgressTitle", wintypes.LPCWSTR)]

    FO_DELETE = 0x0003
    FOF_SILENT, FOF_NOCONFIRMATION, FOF_ALLOWUNDO = 0x0004, 0x0010, 0x0040
    FOF_NOERRORUI, FOF_WANTNUKEWARNING = 0x0400, 0x4000
    op = SHFILEOPSTRUCTW()
    op.hwnd = None
    op.wFunc = FO_DELETE
    op.pFrom = path + "\0"  # a list of paths ends with two NULs (ctypes adds the second)
    op.pTo = None
    op.fFlags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING
    fn = ctypes.windll.shell32.SHFileOperationW
    fn.argtypes = [ctypes.POINTER(SHFILEOPSTRUCTW)]
    fn.restype = ctypes.c_int
    code = fn(ctypes.byref(op))
    if code in (5, 32, 33, 0x78):  # access denied, sharing or lock violation, DE_ACCESSDENIEDSRC: in use
        raise PermissionError(errno.EACCES, ctypes.FormatError(code if code < 0x70 else 5).strip(), path)
    if code:
        raise OSError(errno.EIO, f"{ctypes.FormatError(code).strip()} ({code:#x})", path)
    if op.fAnyOperationsAborted:
        raise TrashError(CANCELLED, path)
    if os.path.lexists(path):
        raise TrashError(NOT_MOVED, path)


def _macos(path: str) -> None:
    import ctypes
    import ctypes.util
    from ctypes import c_bool, c_char_p, c_void_p

    objc = ctypes.cdll.LoadLibrary(ctypes.util.find_library("objc") or "/usr/lib/libobjc.A.dylib")
    ctypes.cdll.LoadLibrary("/System/Library/Frameworks/Foundation.framework/Foundation")
    objc.objc_getClass.restype = c_void_p
    objc.objc_getClass.argtypes = [c_char_p]
    objc.sel_registerName.restype = c_void_p
    objc.sel_registerName.argtypes = [c_char_p]
    send = ctypes.cast(objc.objc_msgSend, c_void_p).value

    def msg(restype, *argtypes):
        """objc_msgSend with this exact prototype (required on arm64)."""
        return ctypes.CFUNCTYPE(restype, c_void_p, c_void_p, *argtypes)(send)

    def cls(name: str):
        return objc.objc_getClass(name.encode())

    def sel(name: str):
        return objc.sel_registerName(name.encode())

    pool = msg(c_void_p)(cls("NSAutoreleasePool"), sel("new"))
    try:
        text = msg(c_void_p, c_char_p)(cls("NSString"), sel("stringWithUTF8String:"), path.encode("utf-8"))
        url = msg(c_void_p, c_void_p)(cls("NSURL"), sel("fileURLWithPath:"), text)
        manager = msg(c_void_p)(cls("NSFileManager"), sel("defaultManager"))
        error = c_void_p(None)
        ok = msg(c_bool, c_void_p, c_void_p, ctypes.POINTER(c_void_p))(
            manager, sel("trashItemAtURL:resultingItemURL:error:"), url, None, ctypes.byref(error))
        if not ok:
            why = ""
            if error.value:
                desc = msg(c_void_p)(error.value, sel("localizedDescription"))
                raw = msg(c_char_p)(desc, sel("UTF8String")) if desc else None
                why = raw.decode("utf-8", "replace") if raw else ""
            raise OSError(errno.EIO, why or NOT_MOVED, path)
    finally:
        msg(None)(pool, sel("drain"))
    if os.path.lexists(path):
        raise TrashError(NOT_MOVED, path)


def _device(path: str) -> int:
    """st_dev of `path`, or of its nearest folder that exists."""
    p = os.path.abspath(path)
    while True:
        try:
            return os.lstat(p).st_dev
        except OSError:
            parent = os.path.dirname(p)
            if parent == p:
                return -1
            p = parent


def home_trash() -> str:
    data = os.environ.get("XDG_DATA_HOME") or os.path.join(os.path.expanduser("~"), ".local", "share")
    return os.path.join(data, "Trash")


def topdir(path: str) -> str:
    """The top directory (mount point) of the file system holding `path`."""
    dev = os.lstat(path).st_dev
    cur = os.path.dirname(os.path.abspath(path))
    while True:
        parent = os.path.dirname(cur)
        if parent == cur:
            return cur
        try:
            if os.lstat(parent).st_dev != dev:
                return cur
        except OSError:
            return cur
        cur = parent


def top_trash(top: str) -> str:
    """The trash folder of the top directory `top`: ``.Trash/$uid`` when ``.Trash`` is a
    folder with the sticky bit and no link, else ``.Trash-$uid`` (made when needed);
    TrashError when neither can be used."""
    uid = os.getuid()  # type: ignore[attr-defined]
    admin = os.path.join(top, ".Trash")
    try:
        st = os.lstat(admin)
        if stat.S_ISDIR(st.st_mode) and st.st_mode & stat.S_ISVTX:
            mine = os.path.join(admin, str(uid))
            os.makedirs(mine, mode=0o700, exist_ok=True)
            st = os.lstat(mine)
            if stat.S_ISDIR(st.st_mode) and st.st_uid == uid:
                return mine
    except OSError:
        pass
    own = os.path.join(top, f".Trash-{uid}")
    try:
        os.makedirs(own, mode=0o700, exist_ok=True)
        st = os.lstat(own)
        if stat.S_ISDIR(st.st_mode) and st.st_uid == uid:
            return own
    except OSError:
        pass
    raise TrashError(NO_TRASH, top)


def _freedesktop(path: str, now: Optional[float]) -> str:
    dev = os.lstat(path).st_dev
    home = home_trash()
    if _device(home) == dev:
        return _freedesktop_put(path, home, None, now)
    top = topdir(path)
    return _freedesktop_put(path, top_trash(top), top, now)


def _freedesktop_put(path: str, trash: str, top: Optional[str], now: Optional[float], test: bool = False) -> str:
    """Write the ``.trashinfo`` first (O_EXCL, so two programs never take one name), then
    move the file into ``files/`` under the same name; the info file goes again when the
    move fails."""
    files, info = os.path.join(trash, "files"), os.path.join(trash, "info")
    os.makedirs(files, mode=0o700, exist_ok=True)
    os.makedirs(info, mode=0o700, exist_ok=True)
    t = time.localtime(time.time() if now is None else now)
    value = info_path_value(path.replace(os.sep, "/") if os.sep != "/" else path, top)
    text = info_text(value, deletion_date(t.tm_year, t.tm_mon, t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec))
    base = os.path.basename(path)
    for n in range(1, MAX_NAMES + 1):
        name = trash_name(base, n)
        target = os.path.join(files, name)
        if os.path.lexists(target):
            continue
        info_file = os.path.join(info, name + INFO_SUFFIX)
        try:
            fd = os.open(info_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        except FileExistsError:
            continue
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(text)
        try:
            try:
                os.rename(path, target)
            except OSError as exc:
                if not (test and exc.errno == errno.EXDEV):
                    raise
                import shutil  # only the test folder may sit on another file system

                shutil.move(path, target)
        except BaseException:
            try:
                os.unlink(info_file)
            except OSError:
                pass
            raise
        return target
    raise TrashError(NO_NAME, path)


# ---------------------------------------------------------- Delete Song… ---
@dataclass
class DeleteOutcome:
    moved: List[str] = field(default_factory=list)      # songs that went (or were gone already)
    refused: List[Tuple[str, str]] = field(default_factory=list)  # (song, why) left where they are
    sidecars: List[str] = field(default_factory=list)   # their own lyrics files, moved with them
    folders: List[str] = field(default_factory=list)    # song folders left empty, moved too


def reason(exc: BaseException) -> str:
    """Why a file was not moved, in a few words (a TrashError's sentence, else the system's)."""
    if isinstance(exc, TrashError):
        return exc.message
    if isinstance(exc, OSError) and exc.strerror:
        return str(exc.strerror)
    return str(exc) or type(exc).__name__


def _norm(path: str) -> str:
    return os.path.normcase(os.path.abspath(path)).rstrip("\\/")


def _inside(folder: str, roots: Sequence[str]) -> bool:
    """Whether `folder` lies strictly inside one of the library folders `roots` (a library
    folder itself is never removed)."""
    f = _norm(folder)
    for r in roots:
        r = _norm(r)
        if r and f != r and f.startswith(r + os.sep):
            return True
    return False


def delete_songs(paths: Sequence[str], roots: Sequence[str] = (),
                 move: Optional[Callable[[str], object]] = None) -> DeleteOutcome:
    """Delete Song…: move each song to the Trash with its own lyrics files (`own_sidecars()`),
    never a folder's cover or another song's files; a song the player holds is let go of
    first (`embed.retrying()` asks the engines' release hooks).  A song folder inside the
    library folders `roots` that is left empty (`left_empty()`) goes too.  A song the system
    refuses stays and is named in `refused`, and the others still go.  Never raises."""
    from . import applog, embed

    mover = move or move_to_trash
    out = DeleteOutcome()
    by_folder: Dict[str, List[str]] = {}
    for p in dict.fromkeys(os.path.abspath(p) for p in paths if p):
        by_folder.setdefault(os.path.dirname(p), []).append(p)
    for folder, songs in by_folder.items():
        try:
            names = os.listdir(folder)
        except OSError:
            names = []
        going = [os.path.basename(s) for s in songs]
        went = False
        for song in songs:
            if os.path.lexists(song):
                try:
                    embed.retrying(lambda s=song: mover(s), [song])
                except Exception as exc:  # noqa: BLE001 - a refusal is named, the others still go
                    out.refused.append((song, reason(exc)))
                    applog.warning("delete", f"{song}: not moved to the {bin_name()}: {reason(exc)}")
                    continue
            out.moved.append(song)
            went = True
            for side in own_sidecars(os.path.basename(song), names, going):
                side_path = os.path.join(folder, side)
                try:
                    embed.retrying(lambda f=side_path: mover(f), [side_path])
                    out.sidecars.append(side_path)
                except Exception as exc:  # noqa: BLE001
                    applog.warning("delete", f"{side_path}: not moved to the {bin_name()}: {reason(exc)}")
        if went and _inside(folder, roots):
            try:
                left = os.listdir(folder)
            except OSError:
                continue
            if left_empty(left):
                try:  # (on Windows an indexer may hold the folder for a moment)
                    embed.retrying(lambda: mover(folder), [folder])
                    out.folders.append(folder)
                except Exception as exc:  # noqa: BLE001
                    applog.warning("delete", f"{folder}: the empty folder was not moved to the {bin_name()}: "
                                             f"{reason(exc)}")
    if out.moved:
        applog.info("delete", "Moved to the {}: {}".format(
            bin_name(), "\n".join(out.moved + out.sidecars + out.folders)))
    return out
