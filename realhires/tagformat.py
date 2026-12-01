"""Tag tools (2.5, docs/player-spec.md "11d"): a small pattern language, the plans of
the Tag Tools window, renaming files from their tags, and the All Tags view.

**The pattern language** (as foobar2000's title formatting, much smaller):

- ``%title%``, ``%artist%``, ``%album%``, ``%album artist%``, ``%track%`` (the number
  without the number of tracks), ``%disc%``, ``%year%`` (the first four digits of the
  release date), ``%genre%``, ``%composer%``, ``%filename%`` (the file's name without
  its extension), ``%folder%`` (the name of the folder it is in), and also ``%date%``
  (the whole release date), ``%tracktotal%`` and ``%disctotal%``.  Names are read in
  any case; ``%albumartist%`` and ``%album_artist%`` are ``%album artist%``.  A field
  the song does not have is empty.
- ``$upper(x)``, ``$lower(x)``, ``$caps(x)`` (Title Case, `title_case()`),
  ``$trim(x)``, ``$num(x,n)`` (the number x starts with, with zeros in front up to n
  digits; x itself when it starts with no number), ``$left(x,n)``, ``$right(x,n)``
  (the first or last n characters), ``$replace(x,a,b)`` (every a in x becomes b) and
  ``$if2(a,b)`` (a, or b when a is empty or only spaces).  Calls can be nested.  The
  parts of a call are separated by commas and every space counts; n is written as a
  whole number.
- Everything else is text.  ``%%`` is a percent sign, ``$$`` a dollar sign and ``''``
  an apostrophe; text between two apostrophes is taken as it is (``'%'``, ``','``).
  Inside a call a comma separates its parts and a ``)`` ends it, unless they are
  quoted or stand inside a pair of brackets that opened in the same part
  (``$upper(a (b, c) d)``).
- A broken pattern raises `PatternError`, whose message is a full sentence.

**Reading file names** (`parse_name()`): the pattern holds fields and text only
(``%title%``, ``%artist%``, ``%album%``, ``%album artist%``, ``%track%``,
``%disc%``, ``%year%``, ``%date%``, ``%genre%``, ``%composer%``, and ``%skip%`` for a
part to ignore).  A ``/`` separates folders: the last part is matched against the
file's name without its extension, the part before it against the folder the file is
in, and so on upwards.  Each part must fit the whole name.  A field takes as little
as it can (at least one character that is not a space): it ends at the first place
where the text after it fits, tried from the left; the last field of a name takes
the rest.  ``%track%`` and ``%disc%`` only take one to four digits, ``%year%`` four
digits, ``%date%`` a text that starts with four digits, so "Song (live) (2004)" read
with ``%title% (%year%)`` gives the title "Song (live)".  Two fields need text
between them.  A name that does not fit gives None, and the plan skips that file.

**Plans**: every operation of the Tag Tools window is first a pure function that
returns one `FilePlan` per file (its changes, or why it is skipped), which the
window shows before anything is written; `apply_tags()` then writes through
`tagedit.save_tags_each()` and `rename_files()` renames.

The Rust version is `rust/crates/core/src/tagformat.rs`;
`rust/tools/gen_tagformat_vectors.py` writes the Python answers it is tested against.
"""

from __future__ import annotations

import os
from dataclasses import dataclass, field
from typing import Callable, Dict, Iterable, List, Optional, Tuple

from . import embed, tagedit
from .tagedit import FIELDS, TagError, clean_value, split_number


class PatternError(ValueError):
    """The pattern cannot be used; the message is a full sentence."""


# ------------------------------------------------------------- the fields ---
PATTERN_FIELDS = ("title", "artist", "album", "album artist", "track", "disc", "year", "genre", "composer",
                  "filename", "folder", "date", "tracktotal", "disctotal")
_FIELD_ALIASES = {"albumartist": "album artist", "tracknumber": "track", "discnumber": "disc"}
# what parse_name() can fill, and the tag each gives ("year" becomes the year of the date)
NAME_FIELDS = ("title", "artist", "album", "album artist", "track", "disc", "year", "date", "genre", "composer",
               "skip")
_TAG_OF = {"album artist": "album_artist"}
FUNCTIONS = {"upper": 1, "lower": 1, "caps": 1, "trim": 1, "num": 2, "left": 2, "right": 2, "replace": 3, "if2": 2}
_NUMBERED = ("num", "left", "right")   # their second part is a whole number
MAX_PAD = 100                          # $num() pads to at most this many digits

FIELD_LIST = ", ".join(f"%{f}%" for f in PATTERN_FIELDS[:11])
FUNCTION_LIST = "$upper(x), $lower(x), $caps(x), $trim(x), $num(x,n), $left(x,n), $right(x,n), $replace(x,a,b), $if2(a,b)"
NAME_FIELD_LIST = ", ".join(f"%{f}%" for f in NAME_FIELDS)


def _canonical(name: str) -> str:
    """A field name as the tables spell it: lower case (ASCII), "_" as a space, one space between words."""
    low = "".join(c.lower() if c.isascii() else c for c in name).replace("_", " ")
    low = " ".join(w for w in low.split(" ") if w)
    return _FIELD_ALIASES.get(low, low)


def _ascii_digits(s: str) -> bool:
    return bool(s) and all("0" <= c <= "9" for c in s)


@dataclass
class Pattern:
    """A compiled pattern: nodes ("text", s), ("field", name) or ("call", name, [nodes…])."""
    source: str
    nodes: list


def _parse(s: str, i: int, in_call: bool) -> Tuple[list, int]:
    nodes: list = []
    buf: List[str] = []
    brackets = 0
    n = len(s)

    def flush() -> None:
        if buf:
            nodes.append(("text", "".join(buf)))
            buf.clear()

    while i < n:
        c = s[i]
        if c == "'":
            if s.startswith("''", i):
                buf.append("'")
                i += 2
                continue
            j = s.find("'", i + 1)
            if j < 0:
                raise PatternError("The pattern has an apostrophe (') that is never closed; write '' for an "
                                   "apostrophe.")
            buf.append(s[i + 1:j])
            i = j + 1
            continue
        if c == "%":
            if s.startswith("%%", i):
                buf.append("%")
                i += 2
                continue
            j = s.find("%", i + 1)
            if j < 0:
                raise PatternError("The pattern has a % without its partner: write %title% for a field, or %% "
                                   "for a percent sign.")
            name = _canonical(s[i + 1:j])
            if name not in PATTERN_FIELDS:
                raise PatternError(f"There is no field %{s[i + 1:j]}%. The fields are: {FIELD_LIST}.")
            flush()
            nodes.append(("field", name))
            i = j + 1
            continue
        if c == "$":
            if s.startswith("$$", i):
                buf.append("$")
                i += 2
                continue
            j = i + 1
            while j < n and s[j].isascii() and s[j].isalnum():
                j += 1
            name = s[i + 1:j].lower()
            if not name or j >= n or s[j] != "(":
                raise PatternError("A $ must be followed by a function and its brackets, such as "
                                   "$upper(%title%); write $$ for a dollar sign.")
            if name not in FUNCTIONS:
                raise PatternError(f"There is no function ${name}(). The functions are: {FUNCTION_LIST}.")
            args = []
            k = j + 1
            while True:
                arg, k = _parse(s, k, True)
                args.append(arg)
                if k >= n:
                    raise PatternError(f"${name}( is never closed: it needs a ) at its end.")
                k += 1
                if s[k - 1] == ")":
                    break
            want = FUNCTIONS[name]
            if len(args) != want:
                takes = "takes one part" if want == 1 else f"takes {want} parts, separated by commas"
                raise PatternError(f"${name}() {takes}, but {len(args)} {'were' if len(args) != 1 else 'was'} "
                                   f"given.")
            if name in _NUMBERED:
                text = "".join(a[1] for a in args[1] if a[0] == "text").strip()
                if any(a[0] != "text" for a in args[1]) or not _ascii_digits(text) or len(text) > 4:
                    raise PatternError(f"The second part of ${name}() must be a whole number, such as 2.")
                args[1] = [("text", str(int(text)))]
            flush()
            nodes.append(("call", name, args))
            i = k
            continue
        if in_call:
            if c == "(":
                brackets += 1
            elif c == ")":
                if brackets == 0:
                    break
                brackets -= 1
            elif c == "," and brackets == 0:
                break
        buf.append(c)
        i += 1
    flush()
    return nodes, i


def compile_pattern(text: str) -> Pattern:
    """The pattern, ready for `format_value()`; PatternError says what is wrong with it."""
    return Pattern(text, _parse(text, 0, False)[0])


def field_value(name: str, tags: Dict[str, str], path: str = "") -> str:
    """What a pattern field stands for in a song with these tags and this path."""
    if name == "filename":
        return os.path.splitext(os.path.basename(path))[0]
    if name == "folder":
        return os.path.basename(os.path.dirname(path))
    if name in ("track", "disc"):
        value = clean_value(tags.get(name, ""))
        return split_number(value)[0] or value
    if name in ("tracktotal", "disctotal"):
        total = clean_value(tags.get(name, ""))
        return total if _ascii_digits(total) else split_number(clean_value(tags.get(name[:-5], "")))[1]
    if name == "year":
        date = clean_value(tags.get("date", ""))
        return date[:4] if _ascii_digits(date[:4]) and len(date) >= 4 else ""
    return clean_value(tags.get(_TAG_OF.get(name, name), ""))


def _number(x: str, n: int) -> str:
    s = x.strip()
    k = 0
    while k < len(s) and "0" <= s[k] <= "9":
        k += 1
    if not k:
        return s
    return (s[:k].lstrip("0") or "0").zfill(min(n, MAX_PAD))


def _call(name: str, a: List[str]) -> str:
    if name == "upper":
        return a[0].upper()
    if name == "lower":
        return a[0].lower()
    if name == "caps":
        return title_case(a[0])
    if name == "trim":
        return a[0].strip()
    if name == "num":
        return _number(a[0], int(a[1]))
    if name == "left":
        return a[0][:int(a[1])]
    if name == "right":
        n = int(a[1])
        return a[0][len(a[0]) - n:] if 0 < n < len(a[0]) else (a[0] if n else "")
    if name == "replace":
        return a[0].replace(a[1], a[2]) if a[1] else a[0]
    return a[0] if a[0].strip() else a[1]  # if2


def _eval(nodes: list, get: Callable[[str], str]) -> str:
    out = []
    for node in nodes:
        if node[0] == "text":
            out.append(node[1])
        elif node[0] == "field":
            out.append(get(node[1]))
        else:
            out.append(_call(node[1], [_eval(arg, get) for arg in node[2]]))
    return "".join(out)


def format_value(pattern, tags: Dict[str, str], path: str = "") -> str:
    """The pattern (text or compiled) filled in for a song; PatternError for a broken pattern."""
    pat = pattern if isinstance(pattern, Pattern) else compile_pattern(pattern)
    return _eval(pat.nodes, lambda name: field_value(name, tags, path))


# ------------------------------------------------------ reading file names ---
@dataclass
class NamePattern:
    """A compiled pattern for `parse_name()`: one list of ("text", s) / ("field", name)
    per folder level, the file's name last."""
    source: str
    levels: List[list]


def compile_name_pattern(text: str) -> NamePattern:
    levels: List[list] = [[]]
    buf: List[str] = []
    seen: List[str] = []
    n = len(text)

    def flush() -> None:
        if buf:
            levels[-1].append(("text", "".join(buf)))
            buf.clear()

    i = 0
    while i < n:
        c = text[i]
        if c == "'":
            if text.startswith("''", i):
                buf.append("'")
                i += 2
                continue
            j = text.find("'", i + 1)
            if j < 0:
                raise PatternError("The pattern has an apostrophe (') that is never closed; write '' for an "
                                   "apostrophe.")
            buf.append(text[i + 1:j])
            i = j + 1
        elif c == "%":
            if text.startswith("%%", i):
                buf.append("%")
                i += 2
                continue
            j = text.find("%", i + 1)
            if j < 0:
                raise PatternError("The pattern has a % without its partner: write %title% for a field, or %% "
                                   "for a percent sign.")
            name = _canonical(text[i + 1:j])
            if name not in NAME_FIELDS:
                if name in PATTERN_FIELDS:
                    raise PatternError(f"%{name}% cannot be read from a file name. To read folder names, write "
                                       f"their fields before a /, such as %artist%/%album%/%track% %title%.")
                raise PatternError(f"There is no field %{text[i + 1:j]}%. The fields are: {NAME_FIELD_LIST}.")
            if name != "skip" and name in seen:
                raise PatternError(f"%{name}% is in the pattern twice; each field can be read once.")
            seen.append(name)
            flush()
            if levels[-1] and levels[-1][-1][0] == "field":
                raise PatternError(f"%{levels[-1][-1][1]}% and %{name}% need some text between them, or they "
                                   f"cannot be told apart.")
            levels[-1].append(("field", name))
            i = j + 1
        elif c == "$":
            if text.startswith("$$", i):
                buf.append("$")
                i += 2
                continue
            raise PatternError("A pattern that reads file names holds fields and text only, no functions; "
                               "write $$ for a dollar sign.")
        elif c == "/":
            flush()
            levels.append([])
            i += 1
        else:
            buf.append(c)
            i += 1
    flush()
    if any(not level for level in levels):
        raise PatternError("Write the pattern of a name on both sides of each /, such as %artist%/%album%/%title%."
                           if len(levels) > 1 else "Write a pattern, such as %track%. %artist% - %title%.")
    if not any(name != "skip" for name in seen):
        raise PatternError("The pattern holds no field to fill, such as %title%.")
    return NamePattern(text, levels)


def _fits(name: str, value: str) -> bool:
    s = value.strip()
    if not s:
        return False
    if name in ("track", "disc"):
        return _ascii_digits(s) and len(s) <= 4
    if name == "year":
        return _ascii_digits(s) and len(s) == 4
    if name == "date":
        return len(s) >= 4 and _ascii_digits(s[:4])
    return True


def _match(parts: list, i: int, text: str, pos: int, out: list) -> bool:
    if i == len(parts):
        return pos == len(text)
    kind, v = parts[i]
    if kind == "text":
        return text.startswith(v, pos) and _match(parts, i + 1, text, pos + len(v), out)
    if i + 1 == len(parts):  # the last field takes the rest
        if not _fits(v, text[pos:]):
            return False
        out.append((v, text[pos:].strip()))
        return True
    lit = parts[i + 1][1]
    start = pos + 1
    while True:
        j = text.find(lit, start)
        if j < 0:
            return False
        if _fits(v, text[pos:j]):
            out.append((v, text[pos:j].strip()))
            if _match(parts, i + 2, text, j + len(lit), out):
                return True
            out.pop()
        start = j + 1


def parse_name(pattern, path: str) -> Optional[Dict[str, str]]:
    """The fields a file's name (and folders) give when read with the pattern (text or
    compiled): {"title": …, "album_artist": …, "year": …}, without %skip%; None when
    the name does not fit.  PatternError for a broken pattern."""
    pat = pattern if isinstance(pattern, NamePattern) else compile_name_pattern(pattern)
    names = [os.path.splitext(os.path.basename(path))[0]]
    folder = os.path.dirname(path)
    for _ in pat.levels[1:]:
        names.append(os.path.basename(folder))
        folder = os.path.dirname(folder)
    out: Dict[str, str] = {}
    for parts, name in zip(reversed(pat.levels), names):
        found: list = []
        if not name or not _match(parts, 0, name, 0, found):
            return None
        for key, value in found:
            if key != "skip":
                out[_TAG_OF.get(key, key)] = value
    return out


# ------------------------------------------------------------- file names ---
_REFUSED = '<>:"/\\|?*'
_RESERVED = ("CON", "PRN", "AUX", "NUL") + tuple(f"COM{i}" for i in range(1, 10)) \
    + tuple(f"LPT{i}" for i in range(1, 10))
MAX_FILE_STEM = 200   # bytes of UTF-8: room for " (2)" and the extension within the 255 every system allows


def _ascii_upper(s: str) -> str:
    return "".join(c.upper() if c.isascii() else c for c in s)


def safe_file_name(name: str) -> str:
    """A file name (without extension) that Windows, macOS and Linux all take: one line;
    each of < > : " / \\ | ? * and every control character becomes "_"; no dots or spaces
    at its end and no dot at its start (a first dot becomes "_", so the file is not
    hidden); a name Windows keeps for devices (CON, NUL, COM1…) gets "_" after it; at
    most MAX_FILE_STEM bytes of UTF-8.  "" when nothing is left."""
    s = clean_value(name)
    s = "".join("_" if (c in _REFUSED or ord(c) < 32 or ord(c) == 127) else c for c in s)
    s = s.rstrip(" .")
    if s.startswith("."):
        s = "_" + s[1:]
    base = s.split(".", 1)[0]
    if _ascii_upper(base.rstrip(" ")) in _RESERVED:
        s = base.rstrip(" ") + "_" + s[len(base):]
    size = len(s.encode("utf-8"))
    while size > MAX_FILE_STEM:
        size -= len(s[-1].encode("utf-8"))
        s = s[:-1]
    return s.rstrip(" .")


# ------------------------------------------------------------------ case ---
# Words are what stands between these characters and white space; an apostrophe
# belongs to its word ("don't").
WORD_BREAKS = "-–—_/\\.,:;!?()[]{}\"“”«»&+=*~|<>#@¡¿…・、。「」『』（）［］【】〈〉《》：；！？，．"
APOSTROPHES = "'’‘`´"
CASE_MODES = ("title", "sentence", "upper", "lower")
CASE_LABELS = {"title": "Title Case", "sentence": "Sentence case", "upper": "UPPER CASE", "lower": "lower case"}


def _chunks(text: str) -> List[Tuple[bool, str]]:
    """(is a word, text) runs of `text`, in order."""
    out: List[Tuple[bool, str]] = []
    start = 0
    word = None
    for i, c in enumerate(text):
        w = not (c.isspace() or c in WORD_BREAKS)
        if word is None:
            word = w
        elif w != word:
            out.append((word, text[start:i]))
            start, word = i, w
    if word is not None:
        out.append((word, text[start:]))
    return out


def _capital(word: str) -> str:
    """The word with its first character that is not an apostrophe as a capital."""
    for i, c in enumerate(word):
        if c not in APOSTROPHES:
            return word[:i] + c.upper() + word[i + 1:]
    return word


def _kept(word: str, mixed: bool) -> bool:
    """Whether a word is left as it is: an all-capitals word of two or more characters
    (USA, AC, DC) in a text that is not all capitals."""
    return mixed and len(word) > 1 and word == word.upper() and word != word.lower()


def title_case(text: str) -> str:
    """Title Case: every word starts with a capital and goes on in small letters ("don't
    stop" → "Don't Stop").  In a text that is not written all in capitals, words that are
    (USA, AC/DC) stay as they are.  Scripts without capitals are not changed."""
    mixed = text != text.upper()
    return "".join(chunk if not word or _kept(chunk, mixed) else _capital(chunk.lower())
                   for word, chunk in _chunks(text))


def sentence_case(text: str) -> str:
    """Sentence case: small letters, with a capital at the start of the text and after a
    full stop, "!" or "?" that is followed by a space.  All-capitals words in a text that
    is not all capitals stay as they are, as in `title_case()`."""
    mixed = text != text.upper()
    out = []
    first = True
    for word, chunk in _chunks(text):
        if not word:
            marks = [i for i, c in enumerate(chunk) if c in ".!?"]
            if marks and any(c.isspace() for c in chunk[marks[0] + 1:]):
                first = True
            out.append(chunk)
            continue
        if _kept(chunk, mixed):
            out.append(chunk)
        else:
            out.append(_capital(chunk.lower()) if first else chunk.lower())
        first = False
    return "".join(out)


def change_case(mode: str, text: str) -> str:
    """`text` in one of CASE_MODES."""
    if mode == "title":
        return title_case(text)
    if mode == "sentence":
        return sentence_case(text)
    return text.upper() if mode == "upper" else text.lower()


# ------------------------------------------------------- find and replace ---
def replace_text(value: str, find: str, replacement: str, match_case: bool = False, whole: bool = False) -> str:
    """`value` with `find` replaced: every place it stands (from the left, not
    overlapping), or with `whole` only a value that is `find` altogether.  Without
    `match_case` letters match in any case (as `str.casefold()` compares them)."""
    if not find:
        return value
    if whole:
        same = value == find if match_case else value.casefold() == find.casefold()
        return replacement if same else value
    if match_case:
        return value.replace(find, replacement)
    folded = find.casefold()
    out = []
    i, n = 0, len(value)
    while i < n:
        j, k = i, 0
        while j < n:
            f = value[j].casefold()
            if not folded.startswith(f, k):
                break
            k += len(f)
            j += 1
            if k == len(folded):
                break
        if k == len(folded):
            out.append(replacement)
            i = j
        else:
            out.append(value[i])
            i += 1
    return "".join(out)


# ---------------------------------------------------------------- the plans ---
TEXT_FIELDS = ("title", "artist", "album", "album_artist", "genre", "composer")
_TOTALS = {"tracktotal": ("tracktotal", "totaltracks"), "disctotal": ("disctotal", "totaldiscs")}


def song_tags(raw) -> Dict[str, str]:
    """The tags the plans work with, from a file's raw tags ((name, value) pairs, the
    first of a name winning): the nine fields as `probe()` gives them, and "tracktotal"
    and "disctotal" when the file says how many there are ("3/12", or a TRACKTOTAL)."""
    from .probe import normalize_tags

    low: Dict[str, str] = {}
    for k, v in (raw.items() if isinstance(raw, dict) else raw):
        if isinstance(v, str) and v.strip():
            low.setdefault(str(k).strip().lower(), v.strip())
    tags = normalize_tags(low)
    for key, names in _TOTALS.items():
        total = split_number(clean_value(tags.get(key[:-5], "")))[1]
        if not total:
            total = next((str(int(low[n])) for n in names if _ascii_digits(low.get(n, ""))), "")
        if total:
            tags[key] = total
    return tags


def current_value(tags: Dict[str, str], f: str) -> str:
    """A field as the plans compare and show it: track and disc as "3" or "3/12"."""
    value = clean_value(tags.get(f, ""))
    if f in ("track", "disc"):
        n, total = split_number(value)
        if n:
            extra = clean_value(tags.get(f + "total", ""))
            total = total or (extra if _ascii_digits(extra) else "")
            return f"{n}/{total}" if total else n
    return value


def _same(f: str, new: str, old: str) -> bool:
    if f in ("track", "disc"):
        n, total = split_number(new)
        if n:
            on, ototal = split_number(old)
            return n == on and (not total or total == ototal)
    return new == old


@dataclass
class Item:
    """A song for a plan: its path and its tags (`song_tags()`)."""
    path: str
    tags: Dict[str, str] = field(default_factory=dict)


@dataclass
class FilePlan:
    """What an operation does with one file."""
    path: str
    changes: Dict[str, str] = field(default_factory=dict)   # field → the value it gets
    before: Dict[str, str] = field(default_factory=dict)    # field → the value it has
    skip: str = ""                                          # why the file is left as it is (a sentence)
    new_path: str = ""                                      # Rename: the file's new path
    sidecars: List[Tuple[str, str]] = field(default_factory=list)   # Rename: its .lrc/.txt, (old, new)

    @property
    def changed(self) -> bool:
        return bool(self.changes) or bool(self.new_path)


def _tag_plan(item: Item, wanted: Dict[str, str]) -> FilePlan:
    """The plan that gives the song these values: only the fields that differ are
    changed; a file or a value that cannot be written is skipped with the reason."""
    why = tagedit.cannot_edit(item.path)
    if why:
        return FilePlan(item.path, skip=why)
    try:
        checked = tagedit.check_changes(wanted)
    except TagError as exc:
        return FilePlan(item.path, skip=str(exc))
    plan = FilePlan(item.path)
    for f in FIELDS:
        if f in checked:
            old = current_value(item.tags, f)
            if not _same(f, checked[f], old):
                plan.changes[f] = checked[f]
                plan.before[f] = old
    return plan


def plan_from_names(items: List[Item], pattern: str) -> List[FilePlan]:
    """Fill tags from file names: each file's name (and folders) read with the pattern
    (`parse_name()`).  A name that does not fit is skipped.  %year% replaces the year of
    the release date and keeps the rest of it."""
    pat = compile_name_pattern(pattern)
    out = []
    for item in items:
        found = parse_name(pat, item.path)
        if found is None:
            out.append(FilePlan(item.path, skip="The file's name does not fit the pattern."))
            continue
        if "year" in found:
            year = found.pop("year")
            found.setdefault("date", tagedit.renamed_date(item.tags.get("date", ""), year))
        out.append(_tag_plan(item, found))
    return out


def plan_set_field(items: List[Item], target: str, pattern: str) -> List[FilePlan]:
    """Set a field from a pattern.  An empty pattern empties the field; a pattern that
    gives nothing for a song leaves that song as it is."""
    if target not in FIELDS:
        raise PatternError("Choose the field to set.")
    pat = compile_pattern(pattern)
    out = []
    for item in items:
        value = clean_value(format_value(pat, item.tags, item.path))
        if not value and pattern.strip():
            out.append(FilePlan(item.path, skip="The pattern gives nothing for this song, so it is left as it is."))
        else:
            out.append(_tag_plan(item, {target: value}))
    return out


def plan_replace(items: List[Item], fields: Iterable[str], find: str, replacement: str,
                 match_case: bool = False, whole: bool = False) -> List[FilePlan]:
    """Find and replace in the given fields (`replace_text()`)."""
    if not find:
        raise PatternError("Write the text to find.")
    names = [f for f in FIELDS if f in set(fields)]
    out = []
    for item in items:
        wanted = {}
        for f in names:
            old = current_value(item.tags, f)
            new = replace_text(old, find, replacement, match_case, whole)
            if new != old:
                wanted[f] = new
        out.append(_tag_plan(item, wanted))
    return out


def plan_case(items: List[Item], fields: Iterable[str], mode: str) -> List[FilePlan]:
    """Change the case of the given text fields (`change_case()`)."""
    names = [f for f in TEXT_FIELDS if f in set(fields)]
    out = []
    for item in items:
        wanted = {}
        for f in names:
            old = current_value(item.tags, f)
            new = change_case(mode, old)
            if new != old:
                wanted[f] = new
        out.append(_tag_plan(item, wanted))
    return out


def plan_numbers(items: List[Item], start: int = 1, total: bool = False, disc: str = "") -> List[FilePlan]:
    """Number the tracks in the order given, from `start`; with `total` as "3/12" (the
    last number is the number of tracks); `disc` ("1" or "1/2") is given to every song
    when it is not empty."""
    start = max(int(start), 0)
    last = start + len(items) - 1
    out = []
    for i, item in enumerate(items):
        wanted = {"track": f"{start + i}/{last}" if total else str(start + i)}
        if clean_value(disc):
            wanted["disc"] = disc
        out.append(_tag_plan(item, wanted))
    return out


SIDECARS = (".lrc", ".txt")   # a song's lyrics files, which follow it to its new name
MAX_COPIES = 999


def plan_rename(items: List[Item], pattern: str, existing: Iterable[str], playing: str = "") -> List[FilePlan]:
    """Rename files from their tags: each file gets `safe_file_name()` of the pattern as
    its name, in its folder and with its extension.  `existing` holds every path that is
    in those folders now: a name that is there (in any case of letters), or that an
    earlier song of the plan takes, is never given again; the song gets " (2)", " (3)"…
    instead.  A song's .lrc and .txt follow it, and a name counts as free only when
    they are free too.  The song that is `playing` is skipped."""
    pat = compile_pattern(pattern)
    if not pattern.strip():
        raise PatternError("Write a pattern for the names, such as %track%. %title%.")
    taken = {p.casefold() for p in existing}
    moved: set = set()
    out = []
    for item in items:
        path = item.path
        name = os.path.basename(path)
        prefix = path[:len(path) - len(name)]
        stem, ext = os.path.splitext(name)
        new_stem = safe_file_name(format_value(pat, item.tags, path))
        if not new_stem:
            out.append(FilePlan(path, skip="The pattern gives this song an empty name."))
            continue
        if new_stem == stem:
            out.append(FilePlan(path))
            continue
        if path == playing:
            out.append(FilePlan(path, skip="This song is playing; a file is not renamed while it plays."))
            continue
        sides = [e for e in SIDECARS if e != ext.lower() and (prefix + stem + e).casefold() in taken
                 and (prefix + stem + e).casefold() not in moved]
        own = {path.casefold()} | {(prefix + stem + e).casefold() for e in sides}
        candidate, n = new_stem, 1
        while any((prefix + candidate + e).casefold() in taken and (prefix + candidate + e).casefold() not in own
                  for e in [ext] + sides):
            n += 1
            if n > MAX_COPIES:
                break
            candidate = f"{new_stem} ({n})"
        if n > MAX_COPIES:
            out.append(FilePlan(path, skip="There are too many files with this name in the folder already."))
            continue
        plan = FilePlan(path, new_path=prefix + candidate + ext,
                        sidecars=[(prefix + stem + e, prefix + candidate + e) for e in sides])
        taken.add(plan.new_path.casefold())
        for old, new in plan.sidecars:
            taken.add(new.casefold())
            moved.add(old.casefold())
        out.append(plan)
    return out


def plan_counts(plans: List[FilePlan]) -> Tuple[int, int, int]:
    """(files that will change, files skipped, files) of a plan."""
    return sum(1 for p in plans if p.changed), sum(1 for p in plans if p.skip), len(plans)


def plan_rows(plans: List[FilePlan]) -> List[Tuple[str, str, str, str, str]]:
    """The preview table of a plan: (kind, path, field, before, after) per row, kind
    "change" (a tag, or "file" as the field for a new name), "side" (a lyrics file that
    follows), "skip" (after: the reason) or "same" (nothing to do for this file)."""
    rows = []
    for p in plans:
        if p.skip:
            rows.append(("skip", p.path, "", "", p.skip))
        elif not p.changed:
            rows.append(("same", p.path, "", "", ""))
        for f in FIELDS:
            if f in p.changes:
                rows.append(("change", p.path, f, p.before.get(f, ""), p.changes[f]))
        if p.new_path:
            rows.append(("change", p.path, "file", os.path.basename(p.path), os.path.basename(p.new_path)))
            for old, new in p.sidecars:
                rows.append(("side", p.path, "file", os.path.basename(old), os.path.basename(new)))
    return rows


# ------------------------------------------------------------- applying ---
def raw_tags(path: str) -> List[Tuple[str, str]]:
    """Every tag FFmpeg shows for the file, as (name, value): the container's, then the
    audio stream's (RuntimeError when ffprobe cannot read the file)."""
    import json
    import subprocess

    from .probe import _no_window, tool

    cmd = [tool("ffprobe"), "-v", "error", "-select_streams", "a:0", "-show_entries", "stream_tags:format_tags",
           "-of", "json", path]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace",
                          stdin=subprocess.DEVNULL, **_no_window())
    if proc.returncode != 0:
        raise RuntimeError(f"ffprobe failed: {proc.stderr.strip() or 'unknown error'}")
    try:
        data = json.loads(proc.stdout or "{}")
    except ValueError:
        data = {}
    out: List[Tuple[str, str]] = []
    sources = [(data.get("format") or {}).get("tags")] + [s.get("tags") for s in (data.get("streams") or [])[:1]]
    for src in sources:
        if isinstance(src, dict):
            out.extend((str(k), v) for k, v in src.items() if isinstance(v, str))
    return out


def read_item(path: str) -> Item:
    """The song with its tags, for a plan (an unreadable file has none)."""
    try:
        return Item(path, song_tags(raw_tags(path)))
    except Exception:  # noqa: BLE001
        return Item(path, {})


def folder_paths(paths: Iterable[str]) -> List[str]:
    """Every path in the folders of these files, for `plan_rename()`'s `existing`."""
    out: List[str] = []
    for folder in dict.fromkeys(os.path.dirname(p) for p in paths):
        try:
            names = sorted(os.listdir(folder or "."))
        except OSError:
            continue
        prefix = folder + os.sep if folder and not folder.endswith(("/", os.sep)) else folder
        out.extend(prefix + n for n in names)
    return out


def apply_tags(plans: List[FilePlan], cfg=None,
               progress: Optional[Callable[[int, int, str], None]] = None) -> List[tagedit.TagOutcome]:
    """Write the tag changes of a plan (`tagedit.save_tags_each()`: the audio is never
    changed, the saved results and the library follow).  One outcome per changed file."""
    return tagedit.save_tags_each([(p.path, dict(p.changes)) for p in plans if p.changes], cfg, progress)


@dataclass
class RenameOutcome:
    path: str                 # the file's path before
    new_path: str             # its path now (the old one when it was not renamed)
    ok: bool
    message: str = ""         # a full sentence when it was not renamed
    sidecars: List[Tuple[str, str]] = field(default_factory=list)   # the lyrics files that followed


def move_file(src: str, dst: str) -> None:
    """Rename a file without ever replacing another one (FileExistsError when `dst` is
    there, unless it is the same file under another case of letters).  On Windows a
    rename never replaces and is tried again while another program has the file open
    (2.5: the player lets go of a song it decodes first, `embed.retrying()`);
    elsewhere a hard link takes the new name first (which fails when it is taken) and
    the old name is removed after it; where hard links are not possible the name is
    looked for and the file renamed."""
    if os.path.lexists(dst):
        try:
            same = os.path.samefile(src, dst)
        except OSError:
            same = False
        if not same:
            raise FileExistsError(f"a file called {os.path.basename(dst)} is already there")
        os.rename(src, dst)  # only the case of its letters changes
        return
    if os.name == "nt":
        try:
            # tried again while another program has the file open, after the player let go of it
            embed.retrying(lambda: os.rename(src, dst), (src, dst))
        except FileExistsError:
            raise FileExistsError(f"a file called {os.path.basename(dst)} is already there") from None
        return

    def link_and_unlink() -> bool:
        if os.path.islink(src):
            return False
        try:
            os.link(src, dst)
        except FileExistsError:
            raise FileExistsError(f"a file called {os.path.basename(dst)} is already there") from None
        except OSError:
            return False  # no hard links here (FAT, some network drives), or the folder cannot be written
        try:
            os.unlink(src)
        except OSError:
            os.unlink(dst)
            raise
        return True

    # (through `embed.retrying()`, so a test's refusal works as on Windows: the player lets go)
    if embed.retrying(link_and_unlink, (src, dst)):
        return
    if os.path.lexists(dst):
        raise FileExistsError(f"a file called {os.path.basename(dst)} is already there")
    os.rename(src, dst)


def _reason(exc: OSError) -> str:
    return str(exc) if isinstance(exc, FileExistsError) and not exc.strerror else (exc.strerror or str(exc))


def rename_files(plans: List[FilePlan], progress: Optional[Callable[[int, int, str], None]] = None,
                 playing: Optional[Callable[[], str]] = None, cfg=None) -> List[RenameOutcome]:
    """Rename the files of a plan (`plan_rename()`), one outcome per file that gets a new
    name.  A file is never replaced (`move_file()`); the song that plays (`playing()`,
    asked again for each file) is left alone; a song's lyrics files follow it, and when
    one of them cannot follow, everything of that song is put back as it was.  What the
    library keeps under the path (the index, the play history, the moods, the loudness…)
    follows through `Library.rename_path()`, and with `cfg` the saved quality check
    results through `ResultStore.rename_path()`; the caller carries the player state
    (`PlayerState.rename_path()`).  Never raises."""
    from . import musiclib, store as store_mod

    todo = [p for p in plans if p.new_path]
    try:
        lib = musiclib.Library()
    except Exception:  # noqa: BLE001
        lib = None
    try:
        results = store_mod.open_store(cfg) if cfg is not None and getattr(cfg, "save_results", True) else None
    except Exception:  # noqa: BLE001
        results = None
    out: List[RenameOutcome] = []
    try:
        for i, p in enumerate(todo):
            if progress is not None:
                progress(i, len(todo), p.path)
            name = os.path.basename(p.path)
            if playing is not None and playing() == p.path:
                out.append(RenameOutcome(p.path, p.path, False, f"{name} is playing, so it was not renamed."))
                continue
            done: List[Tuple[str, str]] = []
            try:
                move_file(p.path, p.new_path)
                done.append((p.path, p.new_path))
                for old, new in p.sidecars:
                    if os.path.lexists(old):
                        move_file(old, new)
                        done.append((old, new))
            except OSError as exc:
                left = []
                for old, new in reversed(done):
                    try:
                        move_file(new, old)
                    except OSError:
                        left.append(new)
                message = f"Could not rename {name}: {_reason(exc)}."
                if left:
                    message += f" It could not be put back either, so {os.path.basename(left[0])} keeps its new name."
                out.append(RenameOutcome(p.path, p.new_path if p.new_path in left else p.path, False, message))
            else:
                out.append(RenameOutcome(p.path, p.new_path, True, "", done[1:]))
            if out[-1].new_path != p.path:
                for kept in (lib, results):
                    if kept is not None:
                        try:
                            kept.rename_path(p.path, p.new_path)
                        except Exception:  # noqa: BLE001 - the next update reads the file under its new name
                            pass
        if progress is not None:
            progress(len(todo), len(todo), "")
    finally:
        for kept in (lib, results):
            if kept is not None:
                kept.close()
    return out


def rename_summary(outcomes: List[RenameOutcome]) -> Tuple[str, List[str]]:
    """(headline, sentences) after renaming."""
    ok = sum(1 for o in outcomes if o.ok)
    n = len(outcomes)
    head = (f"Renamed {ok:,} file{'s' if ok != 1 else ''}." if ok and ok == n else
            f"Renamed {ok:,} of {n:,} files." if ok else "No file was renamed.")
    lines: List[str] = []
    for o in outcomes:
        if o.message and o.message not in lines:
            lines.append(o.message)
    return head, lines


# ------------------------------------------------------------ all tags ---
# Properties → All Tags: every tag a file holds.  FLAC, Ogg Vorbis and Opus keep free
# fields as Vorbis comments of any name, MP3 as TXXX frames; those can be added, changed
# and removed here, with the tag writers of embed.py and tagedit.py (the audio never
# changes).  Pictures and lyrics are shown but kept for the Cover window and Get lyrics…;
# values of several lines can be removed but not typed over; every other format is
# written through FFmpeg, which keeps only the usual fields, so its tags are only shown.
PROTECTED = {"METADATA_BLOCK_PICTURE": "picture", "COVERART": "picture", "COVERARTMIME": "picture",
             "LYRICS": "lyrics", "UNSYNCEDLYRICS": "lyrics"}
FREE_KINDS = ("text", "long")
MAX_TAG_NAME = 64
SHOWN_CHARS = 80
VORBIS_EXTS = (".flac", ".ogg", ".oga", ".opus")


@dataclass
class TagRow:
    """One row of the All Tags view.  kind: "text" (can be changed and removed), "long"
    (several lines or very long: shown shortened, can be removed), "fixed" (shown only),
    "picture", "lyrics" (kept by the app: shown as such) or "data" (value: its size in
    bytes)."""
    name: str
    value: str
    kind: str = "text"


def _shown(value: str) -> Tuple[str, str]:
    if "\n" not in value and "\r" not in value and len(value) <= tagedit.MAX_VALUE:
        return value, "text"
    first = value.replace("\r", "\n").split("\n", 1)[0]
    return clean_value(first)[:SHOWN_CHARS] + " …", "long"


def vorbis_rows(comments: List[bytes]) -> List[TagRow]:
    """The rows of a FLAC, Ogg Vorbis or Opus file's comments, in the file's order."""
    rows = []
    for c in comments:
        key, _, value = c.partition(b"=")
        name = key.decode("utf-8", "replace")
        kind = PROTECTED.get(key.upper().decode("utf-8", "replace"))
        if kind:
            rows.append(TagRow(name, "", kind))
        else:
            rows.append(TagRow(name, *_shown(value.decode("utf-8", "replace"))))
    return rows


def _id3_text(data: bytes, enc: int) -> str:
    if enc in (1, 2):
        data = data[:len(data) & ~1]
        text = data.decode("utf-16" if enc == 1 else "utf-16-be", "replace")
    else:
        text = data.decode("utf-8" if enc == 3 else "latin-1", "replace")
    return " / ".join(part for part in text.replace("﻿", "").split("\x00") if part)


def id3_rows(major: int, frames: List[Tuple[bytes, bytes, bytes]]) -> List[TagRow]:
    """The rows of an MP3 file's ID3v2.3/2.4 frames, in the tag's order: TXXX frames
    under their description (free fields), text frames under their frame id (shown
    only), pictures, lyrics, and the size of everything else."""
    rows = []
    for fid, flags, body in frames:
        name = fid.decode("latin-1")
        packed = len(flags) > 1 and bool(flags[1] & (0xE0 if major == 3 else 0x4F))
        if packed or not body:
            rows.append(TagRow(name, str(len(body)), "data"))
        elif fid == b"APIC":
            rows.append(TagRow(name, "", "picture"))
        elif fid in (b"USLT", b"SYLT"):
            rows.append(TagRow(name, "", "lyrics"))
        elif fid == b"TXXX":
            desc, rest = embed._split_text(body[1:], body[0])
            rows.append(TagRow(desc, *_shown(_id3_text(rest, body[0]))))
        elif name.startswith("T"):
            rows.append(TagRow(name, _shown(_id3_text(body[1:], body[0]))[0], "fixed"))
        elif fid == b"COMM" and len(body) > 4:
            _, rest = embed._split_text(body[4:], body[0])
            rows.append(TagRow(name, _shown(_id3_text(rest, body[0]))[0], "fixed"))
        else:
            rows.append(TagRow(name, str(len(body)), "data"))
    return rows


def check_free_tag(kind: str, name: str, value: str) -> Tuple[str, str]:
    """A free field as it is written: (name, value), or TagError.  Vorbis comment names
    are plain ASCII without "=" and written in capitals; a TXXX description is one line."""
    value = clean_value(value)
    if kind == "vorbis":
        name = name.strip()
        if any(not (" " <= c <= "}") or c == "=" for c in name):
            raise TagError("A field's name can hold plain letters, digits, spaces and signs (no “=”, no accents).")
        name = name.upper()
        if name in PROTECTED:
            raise TagError(f"{name} is kept by the app itself (pictures and lyrics) and cannot be added here.")
    else:
        name = clean_value(name)
    if not name:
        raise TagError("Give the field a name.")
    if len(name) > MAX_TAG_NAME:
        raise TagError(f"The field's name is too long: at most {MAX_TAG_NAME} characters fit.")
    if not value:
        raise TagError("Write a value, or remove the field.")
    if len(value) > tagedit.MAX_VALUE:
        raise TagError(f"The value is too long: at most {tagedit.MAX_VALUE:,} characters fit.")
    return name, value


Free = Tuple[Optional[int], str, str]   # (the free row it was, counted from 0, or None for a new one; name; value)


def _new_free(kind: str, rows: List[TagRow], new: List[Free], make: Callable, old_of: Callable) -> Tuple[list, list]:
    """The file's free fields after the edit, in the order of `new`, and their names: a
    row that is as it was keeps its bytes, the others are checked and made."""
    slots = [i for i, r in enumerate(rows) if r.kind in FREE_KINDS]
    made, names = [], []
    for origin, name, value in new:
        if origin is not None and 0 <= origin < len(slots):
            old = rows[slots[origin]]
            if old.name == name and old.value == value:
                made.append(old_of(slots[origin]))
                names.append(name)
                continue
            if old.kind == "long":
                raise TagError("A value of several lines cannot be changed here; it can be removed.")
        name, value = check_free_tag(kind, name, value)
        made.append(make(name, value))
        names.append(name)
    return made, names


def _in_slots(items: list, rows: List[TagRow], made: list) -> list:
    out, k = [], 0
    for item, row in zip(items, rows):
        if row.kind in FREE_KINDS:
            if k < len(made):
                out.append(made[k])
            k += 1
        else:
            out.append(item)
    return out + made[k:]


def edit_vorbis(comments: List[bytes], new: List[Free]) -> List[bytes]:
    """Vorbis comments with their free fields replaced by `new`; pictures and lyrics
    stay where they are."""
    rows = vorbis_rows(comments)
    made, _ = _new_free("vorbis", rows, new, lambda n, v: f"{n}={v}".encode("utf-8"), lambda i: comments[i])
    return _in_slots(comments, rows, made)


def edit_id3(major: int, frames: list, new: List[Free]) -> list:
    """ID3v2 frames with their TXXX frames replaced by `new` (each description once);
    every other frame stays where it is."""
    rows = id3_rows(major, frames)

    def make(name: str, value: str) -> tuple:
        enc, desc, term = embed._enc(name, major)
        return b"TXXX", b"\x00\x00", bytes([enc]) + desc + term + embed._enc(value, major)[1]

    made, names = _new_free("id3", rows, new, make, lambda i: frames[i])
    for name in names:
        if names.count(name) > 1:
            raise TagError(f"There are two fields called “{name}”; an MP3 file can hold each name once.")
    return _in_slots(frames, rows, made)


@dataclass
class AllTags:
    kind: str                 # "vorbis", "id3" or "other"
    rows: List[TagRow]
    note: str = ""            # why nothing, or not everything, can be changed (a sentence)

    @property
    def writable(self) -> bool:
        return self.kind != "other"

    def free(self) -> List[TagRow]:
        return [r for r in self.rows if r.kind in FREE_KINDS]


ID3_NOTE = ("In MP3 files the free fields (TXXX) can be added, changed and removed here; the other frames are "
            "shown as they are.")
# the ID3 frames that hold the fields of Properties: the All Tags view names them beside their id
ID3_FIELDS = {"TIT2": "title", "TPE1": "artist", "TALB": "album", "TPE2": "album_artist", "TCON": "genre",
              "TDRC": "date", "TYER": "date", "TRCK": "track", "TPOS": "disc", "TCOM": "composer"}
PROTECTED_NOTE = "Pictures and lyrics are changed with Change Cover… and Get lyrics…."


def other_note(path: str) -> str:
    ext = os.path.splitext(path)[1][1:].upper() or "These"
    return (f"{ext} files are written through FFmpeg, which keeps only the usual fields, so their tags are shown "
            f"here but cannot be changed.")


def all_tags_kind(path: str) -> str:
    ext = os.path.splitext(path)[1].lower()
    return "vorbis" if ext in VORBIS_EXTS else "id3" if ext == ".mp3" else "other"


def _file_comments(path: str) -> List[bytes]:
    got: List[bytes] = []

    def keep(comments):
        got.extend(comments)
        return comments

    if os.path.splitext(path)[1].lower() == ".flac":
        embed.flac_rewrite(embed._tag_bytes(path, ".flac"), keep)
    else:
        with open(path, "rb") as fh:
            tagedit.ogg_rewrite(fh.read(), keep)
    return got


def read_all_tags(path: str) -> AllTags:
    """Every tag the file holds, for the All Tags view.  Never raises: a file whose tag
    cannot be read directly is shown as FFmpeg reads it, and cannot be changed."""
    kind = all_tags_kind(path)
    note = ""
    try:
        if kind == "vorbis":
            return AllTags(kind, vorbis_rows(_file_comments(path)))
        if kind == "id3":
            major, frames, _ = embed._id3_frames(embed._tag_bytes(path, ".mp3"))
            return AllTags(kind, id3_rows(major, frames), ID3_NOTE)
    except (TagError, embed.EmbedError, OSError) as exc:
        note = f"The tags of this file cannot be changed here: {exc}"
    try:
        rows = [TagRow(k, _shown(v)[0], "fixed") for k, v in raw_tags(path)]
    except Exception as exc:  # noqa: BLE001
        return AllTags("other", [], f"The tags of this file could not be read: {exc}")
    return AllTags("other", rows, note or other_note(path))


def write_all_tags(path: str, new: List[Free], seen: int, cfg=None) -> tagedit.TagOutcome:
    """Replace the file's free fields by `new` (`edit_vorbis()` / `edit_id3()`); `seen` is
    the number of free fields the view showed, and a file that holds another number by
    now is left as it is.  The audio is never changed; the saved results and the library
    follow, as after `tagedit.save_tags()`.  Never raises."""
    from . import musiclib, store as store_mod
    from .probe import probe

    name = os.path.basename(path)
    kind = all_tags_kind(path)
    new = list(new)

    def check(rows: List[TagRow]) -> None:
        if sum(1 for r in rows if r.kind in FREE_KINDS) != seen:
            raise TagError("The file's tags were changed in the meantime; open All Tags again.")

    def vorbis(comments):
        check(vorbis_rows(comments))
        return edit_vorbis(comments, new)

    def id3(major, frames):
        check(id3_rows(major, frames))
        return edit_id3(major, frames, new)

    try:
        if kind == "other":
            raise TagError(other_note(path))
        before = os.stat(path)
        with open(path, "rb") as fh:
            data = fh.read()
        ext = os.path.splitext(path)[1].lower()
        if ext == ".flac":
            data = embed.flac_rewrite(data, vorbis, "The tags are too long for a FLAC file.")
        elif kind == "vorbis":
            data = tagedit.ogg_rewrite(data, vorbis)
        else:
            data = embed.mp3_rewrite(data, id3, "The tags are too long for an ID3 tag.")
        embed.replace_file(path, data)
    except (TagError, embed.EmbedError, OSError) as exc:
        return tagedit.TagOutcome(path, False, f"The tags of {name} could not be saved: {exc}")
    try:
        tags = probe(path).tags or {}
    except Exception:  # noqa: BLE001
        tags = {}
    st = store_mod.open_store(cfg) if cfg is not None and getattr(cfg, "save_results", True) else None
    if st is not None:
        try:
            st.retag(path, before.st_size, before.st_mtime_ns, tags=tags)
        finally:
            st.close()
    try:
        lib = musiclib.Library()
    except Exception:  # noqa: BLE001
        lib = None
    if lib is not None:
        try:
            lib.update_file(path)
        finally:
            lib.close()
    return tagedit.TagOutcome(path, True, "", tags)
