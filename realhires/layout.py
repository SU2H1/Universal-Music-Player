"""A layout of your own (2.5, docs/player-spec.md, item 11e): which entries the sidebar
and the Library page show and in which order, the sidebar on the left or the right and
its width, the playback bar at the top or the bottom, Now Playing's cover on the left or
the right, comfortable or compact rows in song lists, and the page the app starts on.

The layout is kept in `player.json` as `layout` (`playerstate.PlayerState.layout`) and
can be exported and imported as a file of the format `universal-music-player-layout`.
The Rust version (`rust/crates/core/src/layout.rs`) gives the same answers; both are
checked against `rust/crates/core/tests/python_layout.json`
(`rust/tools/gen_layout_vectors.py`).

The lists of entries keep the keys the user arranged.  An entry the layout does not know
(one a newer version brings, a new playlist or tab) is shown after the entry that comes
before it by default (`arrange()`), so nothing can disappear by an update; Library and
Settings always stay in the sidebar.
"""

from __future__ import annotations

import json
import math
import os
import tempfile
from typing import Dict, Iterable, List, Optional, Sequence, Tuple

FORMAT = "universal-music-player-layout"
VERSION = 1
MAX_FILE_BYTES = 64 * 1024
MAX_ENTRIES = 500  # keys kept per list
MAX_KEY = 300      # characters of a key

SIDEBAR_WIDTH = 220      # pixels, the default
SIDEBAR_MIN_WIDTH = 180
SIDEBAR_MAX_WIDTH = 360

SIDES = ("left", "right")            # the sidebar
BAR_PLACES = ("top", "bottom")       # the playback bar
COVER_SIDES = ("left", "right")      # Now Playing's cover
ROW_SIZES = ("comfortable", "compact")  # the rows of song lists
START_LIBRARY = "library"
START_LAST = "last"

# the choices as the apps show them (English; the apps translate them)
SIDE_LABELS = {"left": "On the left", "right": "On the right"}
BAR_LABELS = {"top": "At the top", "bottom": "At the bottom"}
COVER_LABELS = {"left": "On the left", "right": "On the right"}
ROW_LABELS = {"comfortable": "Comfortable", "compact": "Compact"}
START_LAST_LABEL = "The page that was open last"

# The sidebar's entries in their default order: (key, English name).  "head:" keys are the
# headings; the user's playlists come before New Playlist…, the tabs before New Tab….
SIDEBAR = (
    ("library", "Library"),
    ("head:library", "Library"), ("songs", "All Songs"), ("folders", "Folders"), ("albums", "Albums"),
    ("artists", "Artists"), ("album_artists", "Album Artists"), ("genres", "Genres"), ("years", "Years"),
    ("composers", "Composers"), ("moods", "Moods"),
    ("head:playlists", "Playlists"), ("playlists", "Playlists"), ("foryou", "For You"),
    ("liked", "Liked Songs"), ("disliked", "Disliked Songs"),
    ("new_playlist", "New Playlist…"),
    ("head:tabs", "Tabs"),
    ("new_tab", "New Tab…"),
    ("head:history", "History"), ("played", "Recently Played"), ("recent", "Recently Added"),
    ("stats", "Your Stats"),
)
# at the bottom of the sidebar, always in this order
FOOT = (("quality", "Quality Check"), ("settings", "Settings"))
# never hidden
ALWAYS = ("library", "settings")
# the Library page's entries (the tabs come after them)
LIBRARY = (
    ("songs", "All Songs"), ("folders", "Folders"), ("albums", "Albums"), ("artists", "Artists"),
    ("album_artists", "Album Artists"), ("genres", "Genres"), ("years", "Years"), ("composers", "Composers"),
    ("moods", "Moods"), ("playlists", "Playlists"), ("foryou", "For You"), ("liked", "Liked Songs"),
    ("disliked", "Disliked Songs"), ("played", "Recently Played"), ("recent", "Recently Added"),
    ("stats", "Your Stats"),
)
PLAYLIST_PREFIX = "playlist:"
TAB_PREFIX = "tab:"
HEAD_PREFIX = "head:"
_ACTIONS = ("new_playlist", "new_tab")

_SIDEBAR_KEYS = {k for k, _ in SIDEBAR}
_FOOT_KEYS = {k for k, _ in FOOT}
_LIBRARY_KEYS = {k for k, _ in LIBRARY}
_NAMES: Dict[str, str] = dict(LIBRARY)
_NAMES.update(dict(SIDEBAR))
_NAMES.update(dict(FOOT))

# the keys of the layout, in the order it is written
KEYS = ("sidebar_order", "sidebar_hidden", "sidebar_side", "sidebar_width", "bar", "library_order",
        "library_hidden", "cover", "rows", "start")

# ---------------------------------------------------------------- messages ---
NOT_A_LAYOUT = "This file is not a layout of Universal Music Player."
UNKNOWN_VERSION = "This layout has a format version that Universal Music Player does not know."
NEWER_VERSION = "This layout was made by a newer version of Universal Music Player. Update the app to use it."
TOO_LARGE = "The file is larger than 64 KB, which no layout is."
UNREADABLE = "The file could not be read."
FIXED_MESSAGES = (NOT_A_LAYOUT, UNKNOWN_VERSION, NEWER_VERSION, TOO_LARGE, UNREADABLE)


class LayoutError(ValueError):
    """A file that is not a layout, or that cannot be read or written; the message says why."""


# -------------------------------------------------------------------- keys ---
def _dynamic(key: str) -> bool:
    for prefix in (PLAYLIST_PREFIX, TAB_PREFIX):
        if key.startswith(prefix) and len(key) > len(prefix):
            return True
    return False


def _sized(key) -> bool:
    return isinstance(key, str) and 0 < len(key) <= MAX_KEY


def is_heading(key: str) -> bool:
    return key.startswith(HEAD_PREFIX)


def sidebar_key(key) -> bool:
    """A key of the sidebar's list (its scrolling part: everything but Quality Check and Settings)."""
    return _sized(key) and (key in _SIDEBAR_KEYS or _dynamic(key))


def library_key(key) -> bool:
    """A key of the Library page's list."""
    return _sized(key) and (key in _LIBRARY_KEYS or (key.startswith(TAB_PREFIX) and len(key) > len(TAB_PREFIX)))


def page_key(key) -> bool:
    """An entry that is a page (one the app can start on): the sidebar's entries but the
    headings and New Playlist… / New Tab…, and Quality Check (not Settings)."""
    return (sidebar_key(key) and not is_heading(key) and key not in _ACTIONS) or key == "quality"


def entry_name(key: str) -> str:
    """The English name of a fixed entry or heading ("" for a playlist or a tab, whose
    names the app knows)."""
    return _NAMES.get(key, "")


def sidebar_entries(playlists: Iterable[str] = (), tabs: Iterable[str] = ()) -> List[str]:
    """Every entry of the sidebar's list in its default order, with the user's playlists
    (their ids) and tabs (their names)."""
    out: List[str] = []
    for key, _ in SIDEBAR:
        if key == "new_playlist":
            out.extend(PLAYLIST_PREFIX + p for p in playlists if isinstance(p, str) and p)
        if key == "new_tab":
            out.extend(TAB_PREFIX + t for t in tabs if isinstance(t, str) and t)
        out.append(key)
    return list(dict.fromkeys(out))


def library_entries(tabs: Iterable[str] = ()) -> List[str]:
    """Every entry of the Library page in its default order: the sixteen, then the tabs."""
    out = [k for k, _ in LIBRARY] + [TAB_PREFIX + t for t in tabs if isinstance(t, str) and t]
    return list(dict.fromkeys(out))


# ------------------------------------------------------------------ values ---
def _keys(value, valid) -> List[str]:
    if not isinstance(value, list):
        return []
    out = list(dict.fromkeys(k for k in value if valid(k)))
    return out[:MAX_ENTRIES]


def clean_width(value) -> int:
    """The sidebar's width: a number of pixels (rounded, half to even) within
    SIDEBAR_MIN_WIDTH..SIDEBAR_MAX_WIDTH; anything else gives the default."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return SIDEBAR_WIDTH
    if isinstance(value, float) and not math.isfinite(value):
        return SIDEBAR_WIDTH
    return min(max(int(round(value)), SIDEBAR_MIN_WIDTH), SIDEBAR_MAX_WIDTH)


def _choice(value, choices: Sequence[str]) -> str:
    return value if isinstance(value, str) and value in choices else choices[0]


def clean_start(value) -> str:
    """The start page: "library", "last" or an entry that is a page."""
    if value == START_LAST or (isinstance(value, str) and page_key(value)):
        return value
    return START_LIBRARY


def default_layout() -> dict:
    return clean_layout(None)


def clean_layout(data) -> dict:
    """The layout with unknown keys and values dropped and the defaults filled in."""
    d = data if isinstance(data, dict) else {}
    return {
        "sidebar_order": _keys(d.get("sidebar_order"), sidebar_key),
        "sidebar_hidden": sorted(_keys(d.get("sidebar_hidden"),
                                       lambda k: (sidebar_key(k) or k == "quality") and k not in ALWAYS)),
        "sidebar_side": _choice(d.get("sidebar_side"), SIDES),
        "sidebar_width": clean_width(d.get("sidebar_width")),
        "bar": _choice(d.get("bar"), BAR_PLACES),
        "library_order": _keys(d.get("library_order"), library_key),
        "library_hidden": sorted(_keys(d.get("library_hidden"), library_key)),
        "cover": _choice(d.get("cover"), COVER_SIDES),
        "rows": _choice(d.get("rows"), ROW_SIZES),
        "start": clean_start(d.get("start")),
    }


def is_default(layout) -> bool:
    return clean_layout(layout) == default_layout()


# ---------------------------------------------------------- the merge rule ---
def arrange(order: Sequence[str], available: Sequence[str]) -> List[str]:
    """The entries of `available` (in their default order) as `order` arranges them:
    those it names in its order; each one it does not name (a newer version's entry, a
    new playlist or tab) right after the entry that comes before it by default, at the
    start when none does.  Keys of `order` that are not available are left out."""
    avail = list(dict.fromkeys(available))
    have = set(avail)
    out = [k for k in dict.fromkeys(order) if k in have]
    known = set(out)
    anchor: Optional[str] = None
    for k in avail:
        if k not in known:
            out.insert(out.index(anchor) + 1 if anchor is not None else 0, k)
        anchor = k
    return out


def _part(part: str) -> Tuple[str, str]:
    if part not in ("sidebar", "library"):
        raise ValueError(part)
    return part + "_order", part + "_hidden"


def rows(layout, part: str, available: Sequence[str]) -> List[Tuple[str, bool]]:
    """Every entry of the sidebar's or the Library page's list ("sidebar", "library") as
    it is arranged, with whether it is shown (the Customize Layout lists)."""
    lay = clean_layout(layout)
    o, h = _part(part)
    hidden = set(lay[h])
    return [(k, k in ALWAYS or k not in hidden) for k in arrange(lay[o], available)]


def shown_sidebar(layout, available: Sequence[str]) -> List[str]:
    """The keys the sidebar's list shows, in order; a heading with no shown entry under it
    (before the next heading) is left out."""
    keys = [k for k, on in rows(layout, "sidebar", available) if on]
    return [k for i, k in enumerate(keys)
            if not is_heading(k) or (i + 1 < len(keys) and not is_heading(keys[i + 1]))]


def shown_foot(layout) -> List[str]:
    """The entries at the bottom of the sidebar: Quality Check (unless hidden) and Settings."""
    hidden = set(clean_layout(layout)["sidebar_hidden"])
    return [k for k, _ in FOOT if k in ALWAYS or k not in hidden]


def shown_library(layout, available: Sequence[str]) -> List[str]:
    """The keys the Library page shows, in order."""
    return [k for k, on in rows(layout, "library", available) if on]


# ----------------------------------------------------------------- changes ---
def set_order(layout, part: str, keys: Sequence[str]) -> dict:
    lay = clean_layout(layout)
    o, _ = _part(part)
    lay[o] = list(keys)
    return clean_layout(lay)


def move(layout, part: str, available: Sequence[str], key: str, delta: int) -> dict:
    """Up (-1) or Down (+1) in the arranged list; the whole list is kept as the order."""
    lay = clean_layout(layout)
    o, _ = _part(part)
    keys = arrange(lay[o], available)
    if key not in keys:
        return lay
    i = keys.index(key)
    j = min(max(i + int(delta), 0), len(keys) - 1)
    keys.insert(j, keys.pop(i))
    return set_order(lay, part, keys)


def move_to(layout, part: str, available: Sequence[str], key: str, index: int) -> dict:
    """Drag: the entry gets the place `index` in the arranged list (its index after the
    move, within the list)."""
    lay = clean_layout(layout)
    o, _ = _part(part)
    keys = arrange(lay[o], available)
    if key not in keys:
        return lay
    keys.remove(key)
    keys.insert(min(max(int(index), 0), len(keys)), key)
    return set_order(lay, part, keys)


def set_shown(layout, part: str, key: str, shown: bool) -> dict:
    """Show or hide an entry (Library and Settings stay)."""
    lay = clean_layout(layout)
    _, h = _part(part)
    hidden = [k for k in lay[h] if k != key]
    if not shown:
        hidden.append(key)
    lay[h] = hidden
    return clean_layout(lay)


def set_value(layout, name: str, value) -> dict:
    """One of the choices: sidebar_side, sidebar_width, bar, cover, rows or start."""
    if name not in ("sidebar_side", "sidebar_width", "bar", "cover", "rows", "start"):
        raise ValueError(name)
    lay = clean_layout(layout)
    lay[name] = value
    return clean_layout(lay)


def rename_tab(layout, old: str, new: str) -> dict:
    """A tab was renamed: its place, whether it is shown, and the start page follow it."""
    lay = clean_layout(layout)
    if not old or not new or old == new:
        return lay
    a, b = TAB_PREFIX + old, TAB_PREFIX + new

    def swap(keys):
        return [b if k == a else k for k in keys if k != b]

    for name in ("sidebar_order", "sidebar_hidden", "library_order", "library_hidden"):
        lay[name] = swap(lay[name])
    if lay["start"] == a:
        lay["start"] = b
    return clean_layout(lay)


# --------------------------------------------------------------- the start ---
def start_choices(available: Sequence[str]) -> List[str]:
    """The start pages the menu offers: Library, the page open last, then each entry of
    the sidebar that is a page (in the default order) and Quality Check."""
    out = [START_LIBRARY, START_LAST]
    out += [k for k in available if page_key(k) and k != START_LIBRARY]
    out.append("quality")
    return list(dict.fromkeys(out))


def start_page(layout, last: str, available: Sequence[str]) -> str:
    """The page to start on: an entry key (Library when the chosen entry, or the page
    open last, is not there any more)."""
    start = clean_layout(layout)["start"]
    pages = set(k for k in available if page_key(k)) | {"quality", START_LIBRARY}
    want = last if start == START_LAST else start
    return want if isinstance(want, str) and want in pages else START_LIBRARY


def clean_last(value) -> str:
    """The page open last as it is kept in player.json ("" when it is not a page)."""
    return value if isinstance(value, str) and page_key(value) else ""


# ------------------------------------------------------------------ files ---
def layout_text(layout) -> str:
    """The text of a layout file."""
    data = {"format": FORMAT, "version": VERSION, "layout": clean_layout(layout)}
    return json.dumps(data, ensure_ascii=False, indent=2) + "\n"


def parse_layout(text: str) -> dict:
    """The layout of a layout file's text (LayoutError when it is not one)."""
    try:
        data = json.loads(text.lstrip("﻿"))
    except (ValueError, RecursionError):
        raise LayoutError(NOT_A_LAYOUT) from None
    if not isinstance(data, dict) or data.get("format") != FORMAT or not isinstance(data.get("layout"), dict):
        raise LayoutError(NOT_A_LAYOUT)
    version = data.get("version")
    if isinstance(version, bool) or not isinstance(version, int) or version < 1:
        raise LayoutError(UNKNOWN_VERSION)
    if version > VERSION:
        raise LayoutError(NEWER_VERSION)
    return clean_layout(data["layout"])


def import_layout(path: str) -> dict:
    try:
        if os.path.getsize(path) > MAX_FILE_BYTES:
            raise LayoutError(TOO_LARGE)
        with open(path, "rb") as fh:
            raw = fh.read(MAX_FILE_BYTES + 1)
    except OSError:
        raise LayoutError(UNREADABLE) from None
    if len(raw) > MAX_FILE_BYTES:
        raise LayoutError(TOO_LARGE)
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        raise LayoutError(NOT_A_LAYOUT) from None
    return parse_layout(text)


def export_layout(layout, path: str) -> str:
    """Write a layout file (through a temp file)."""
    text = layout_text(layout)
    folder = os.path.dirname(os.path.abspath(path))
    try:
        fd, tmp = tempfile.mkstemp(prefix=".layout-", suffix=".tmp", dir=folder)
        try:
            with os.fdopen(fd, "wb") as fh:
                fh.write(text.encode("utf-8"))
            os.replace(tmp, path)
        except BaseException:
            try:
                os.unlink(tmp)
            except OSError:
                pass
            raise
    except OSError as exc:
        raise LayoutError(f"The layout could not be exported: {exc}") from None
    return path


__all__ = ["FORMAT", "VERSION", "SIDEBAR", "FOOT", "LIBRARY", "ALWAYS", "LayoutError", "clean_layout",
           "default_layout", "arrange", "rows", "shown_sidebar", "shown_foot", "shown_library", "move", "move_to",
           "set_shown", "set_value", "set_order", "rename_tab", "start_choices", "start_page", "clean_last",
           "layout_text", "parse_layout", "import_layout", "export_layout", "sidebar_entries", "library_entries",
           "entry_name", "page_key", "sidebar_key", "library_key", "is_heading", "clean_width"]
