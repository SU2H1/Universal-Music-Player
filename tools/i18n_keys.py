"""The texts the desktop app translates, for translators and for the catalog.

    python3 tools/i18n_keys.py            # every text of the app missing from assets/lang/ja.json
    python3 tools/i18n_keys.py --all      # every text, with where it is used
    python3 tools/i18n_keys.py --unused   # catalog entries no tr!() literal uses (core tables included)
    python3 tools/i18n_keys.py --merge    # rebuild assets/lang/ja.json from i18n/ja/*.json

The translations are kept in ``i18n/ja/*.json`` (one file per part of the app,
each ``{"strings": {...}, "patterns": {...}}``); ``--merge`` joins them, in
file-name order, into the catalog the app includes at build time.  A text
translated in two files keeps the first file's translation, and ``--merge``
names such texts.

Texts come from the literal first argument of ``tr!("…")`` and ``n_!("…")`` in
``rust/crates/gui/src``.  The core's tables that the app shows translated
(Settings fields, presets, theme names, Your Stats' periods, verdict names...)
and the patterns are checked by ``rust/crates/core/tests/i18n_catalog.rs``,
which fails with the list of missing texts.  Until 2026-12-03 this script also
read the Python apps (``tests/i18n_keys.py``); development is Rust-only since.
"""

from __future__ import annotations

import json
import os
import re
import sys
from typing import Dict, List

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RUST_DIR = "rust/crates/gui/src"
CATALOG = os.path.join(ROOT, "assets", "lang", "ja.json")
SOURCES = os.path.join(ROOT, "i18n", "ja")


_RUST_TR = re.compile(r'\b(?:tr|n_)!\(\s*"((?:[^"\\]|\\.)*)"', re.S)


def _rust_unescape(s: str) -> str:
    out, i = [], 0
    while i < len(s):
        c = s[i]
        if c != "\\":
            out.append(c)
            i += 1
            continue
        n = s[i + 1]
        if n == "\n":  # a line continuation: the newline and the next line's indent are dropped
            i += 2
            while i < len(s) and s[i] in " \t\n\r":
                i += 1
            continue
        if n == "u" and s[i + 2] == "{":
            end = s.index("}", i)
            out.append(chr(int(s[i + 3:end], 16)))
            i = end + 1
            continue
        out.append({"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}[n])
        i += 2
    return "".join(out)


def rust_keys(path: str) -> Dict[str, List[str]]:
    out: Dict[str, List[str]] = {}
    with open(os.path.join(ROOT, path), encoding="utf-8") as fh:
        src = fh.read()
    for m in _RUST_TR.finditer(src):
        line = src.count("\n", 0, m.start()) + 1
        out.setdefault(_rust_unescape(m.group(1)), []).append(f"{path}:{line}")
    return out


def all_keys() -> Dict[str, List[str]]:
    keys: Dict[str, List[str]] = {}
    for name in sorted(os.listdir(os.path.join(ROOT, RUST_DIR))):
        if name.endswith(".rs"):
            for k, v in rust_keys(f"{RUST_DIR}/{name}").items():
                keys.setdefault(k, []).extend(v)
    return keys


def catalog() -> dict:
    with open(CATALOG, encoding="utf-8") as fh:
        return json.load(fh)


def merged() -> tuple:
    """The catalog built from i18n/ja/*.json, and the texts translated differently in two files."""
    strings: Dict[str, str] = {}
    patterns: Dict[str, str] = {}
    origin: Dict[str, str] = {}
    conflicts: List[str] = []
    for name in sorted(os.listdir(SOURCES)) if os.path.isdir(SOURCES) else []:
        if not name.endswith(".json"):
            continue
        with open(os.path.join(SOURCES, name), encoding="utf-8") as fh:
            part = json.load(fh)
        for table, out in (("strings", strings), ("patterns", patterns)):
            for k, v in (part.get(table) or {}).items():
                if not isinstance(v, str) or not v:
                    continue
                if k in out:
                    if out[k] != v:
                        conflicts.append(f"{k!r}: {origin[table + k]} {out[k]!r} / {name} {v!r}")
                    continue
                out[k] = v
                origin[table + k] = name
    return {"language": "日本語", "strings": strings, "patterns": patterns}, conflicts


def catalog_text(data: dict) -> str:
    return json.dumps(data, ensure_ascii=False, indent=1) + "\n"


def main(argv: List[str]) -> int:
    if "--merge" in argv:
        data, conflicts = merged()
        with open(CATALOG + ".tmp", "w", encoding="utf-8", newline="\n") as fh:
            fh.write(catalog_text(data))
        os.replace(CATALOG + ".tmp", CATALOG)
        for c in conflicts:
            print("translated differently:", c, file=sys.stderr)
        print(f"{CATALOG}: {len(data['strings'])} texts, {len(data['patterns'])} patterns", file=sys.stderr)
        return 0
    keys = all_keys()
    cat = merged()[0]  # the sources, so a translation counts before --merge has run
    strings: Dict[str, str] = cat.get("strings", {})
    if "--unused" in argv:
        unused = [k for k in strings if k not in keys]
        print(json.dumps(unused, ensure_ascii=False, indent=1))
        return 0
    if "--all" in argv:
        for k, where in keys.items():
            print(json.dumps(k, ensure_ascii=False), "  #", ", ".join(where[:3]))
        return 0
    files = [a for a in argv if not a.startswith("--")]
    missing = {k: w for k, w in keys.items() if k not in strings
               and (not files or any(any(x.startswith(f) for f in files) for x in w))}
    print(json.dumps({k: "" for k in missing}, ensure_ascii=False, indent=1))
    print(f"{len(missing)} of {len(keys)} texts have no Japanese translation", file=sys.stderr)
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
