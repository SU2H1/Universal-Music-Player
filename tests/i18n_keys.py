"""The texts the desktop apps translate (2.1), for the catalog check and for translators.

    python tests/i18n_keys.py            # every text missing from realhires/assets/lang/ja.json
    python tests/i18n_keys.py --all      # every text, with where it is used
    python tests/i18n_keys.py --unused   # catalog entries no app uses any more
    python tests/i18n_keys.py --merge    # rebuild realhires/assets/lang/ja.json from i18n/ja/*.json

The translations are kept in ``i18n/ja/*.json`` (one file per part of the
apps, each ``{"strings": {...}, "patterns": {...}}``); ``--merge`` joins them,
in file-name order, into the catalog the apps read.  A text translated in two
files keeps the first file's translation, and ``--merge`` names such texts.

Texts come from the literal first argument of ``tr("…")`` calls in the Python
apps (read with ``ast``, so implicitly joined literals count as one text), of
``tr!("…")`` calls in the Rust apps, and from the tables of the shared core
that the apps show translated: the Settings fields (groups, labels, help,
choices), the shuffle and repeat modes, the equalizer's presets and band
types, the theme colours and built-in themes, the Edit Info labels and hints,
the Your Stats periods, the verdict names and the placeholder names such as
"Unknown Album"; since 2.2 also the bit-perfect texts the apps show as they are
(the Equalizer's note, the Windows format note, "On"/"Off" and the fixed
reasons), the lyrics labels of Now Playing (`lyrics.shown_label()`) and the
calendar's month names.  The finished texts the core builds with values (the
"Bit-perfect" line, the Quality tooltip, the calendar's titles, the Cover
window, renaming...) are translated by the `patterns` of ``00-core.json``.
"""

from __future__ import annotations

import ast
import json
import os
import re
import sys
from typing import Dict, List, Set

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)

PY_FILES = ["realhires/gui.py", "realhires/player_gui.py", "realhires/player_pages.py",
            "realhires/player_collections.py", "realhires/player_widgets.py", "realhires/player_windows.py",
            "realhires/player_theme.py", "realhires/player_mb.py", "realhires/player_tabs.py",
            "realhires/player_places.py"]
PY_FILES += ["realhires/player_moods.py"]  # 2.4
PY_FILES += ["realhires/player_stats.py"]  # 2.5: the leaderboard's controls
PY_FILES += ["realhires/player_foryou.py"]  # 2.5
PY_FILES += ["realhires/player_audio.py"]  # 2.5: Playback info's controls, ReplayGain
PY_FILES += ["realhires/player_tagtools.py"]  # 2.5: Tag Tools
PY_FILES += ["realhires/taskbar.py"]  # 2.5: the Windows taskbar's tooltips (the playback bar's)
PY_FILES += ["realhires/player_dsp.py"]  # 2.5: the DSP Manager
PY_FILES += ["realhires/player_layout.py"]  # 2.5: a layout of your own
PY_FILES += ["realhires/player_vst.py"]  # 2.5: VST plugins
RUST_DIR = "rust/crates/gui/src"
TR_NAMES = {"tr", "N_"}
CATALOG = os.path.join(ROOT, "realhires", "assets", "lang", "ja.json")
SOURCES = os.path.join(ROOT, "i18n", "ja")


def python_keys(path: str) -> Dict[str, List[str]]:
    out: Dict[str, List[str]] = {}
    with open(os.path.join(ROOT, path), encoding="utf-8") as fh:
        tree = ast.parse(fh.read(), path)
    for node in ast.walk(tree):
        if not isinstance(node, ast.Call) or not node.args:
            continue
        f = node.func
        name = f.id if isinstance(f, ast.Name) else f.attr if isinstance(f, ast.Attribute) else ""
        if name not in TR_NAMES:
            continue
        a = node.args[0]
        if isinstance(a, ast.Constant) and isinstance(a.value, str):
            out.setdefault(a.value, []).append(f"{path}:{node.lineno}")
    return out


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


def core_keys() -> Dict[str, List[str]]:
    """The core's tables that the apps show translated."""
    from realhires import (bitperfect, eq, i18n, lyrics, musiclib, playerstate, playqueue, settings,  # noqa: F401
                           stats, tagedit, themes)
    out: Dict[str, List[str]] = {}

    def add(text: str, where: str) -> None:
        if text and text.strip():
            out.setdefault(text, []).append(where)

    for g in settings.GROUPS:
        add(g, "settings.GROUPS")
    for f in settings.Settings.field_info():
        add(f["label"], f"settings.{f['name']}.label")
        if f["name"] != "jobs":  # names this computer's CPU count: translated by a pattern
            add(f["help"], f"settings.{f['name']}.help")
        if f["kind"] in ("choice", "multi") and f["name"] not in ("colormap", "language", "shown_verdicts"):
            for c in f["choices"] or []:
                add(c, f"settings.{f['name']}.choices")
    for v in playqueue.SHUFFLE_LABELS.values():
        add(v, "playqueue.SHUFFLE_LABELS")
    for v in playqueue.REPEAT_LABELS.values():
        add(v, "playqueue.REPEAT_LABELS")
    for name in eq.PRESET_NAMES:
        add(name, "eq.PRESETS")
    add(eq.CUSTOM, "eq.CUSTOM")
    for v in eq.BAND_TYPE_LABELS.values():
        add(v, "eq.BAND_TYPE_LABELS")
    for v in themes.COLOR_LABELS.values():
        add(v, "themes.COLOR_LABELS")
    for v in themes.EXTRA_COLOR_LABELS.values():  # 2.3: More colours
        add(v, "themes.EXTRA_COLOR_LABELS")
    for name, _ in playerstate.LABEL_COLORS:  # 2.3: the Colour Label menu
        add(name, "playerstate.LABEL_COLORS")
    for name in themes.BUILTIN:
        add(name, "themes.BUILTIN")
    add(themes.SYSTEM, "themes.SYSTEM")
    for v in tagedit.LABELS.values():
        add(v, "tagedit.LABELS")
    for v in tagedit.HINTS.values():
        add(v, "tagedit.HINTS")
    for label in stats.PERIODS:
        add(label, "stats.PERIODS")
    for label in stats.WEEKDAYS + stats.MONTHS:
        add(label, "stats.WEEKDAYS/MONTHS")
    for label in stats.FULL_MONTHS:  # 2.2: the calendar's month names
        add(label, "stats.FULL_MONTHS")
    # 2.2: bit-perfect playback's texts that the apps show as they are
    for text in (bitperfect.OFF, bitperfect.ON_IDLE, bitperfect.EQ_NOTE, bitperfect.WASAPI_FORMAT_NOTE,
                 bitperfect.BUSY, bitperfect.LOSSY_NOTE, bitperfect.failure_reason(),
                 bitperfect.access_label(bitperfect.WASAPI, 0), bitperfect.access_label(bitperfect.ALSA, 0),
                 bitperfect.access_label(bitperfect.DIRECT, 0)):
        add(text, "bitperfect")
    # 2.2: the label above the lyrics on Now Playing and where they come from
    for v in lyrics.SHOWN_LABELS.values():
        add(v, "lyrics.SHOWN_LABELS")
    for file in ("song.lrc", "song.txt", "song.flac"):
        add(lyrics.shown_label(lyrics.SYNCED, "song.flac", file)[1], "lyrics.shown_label")
    # 2.3: custom tabs (the tab window's menus, the templates, the fixed messages of check_tab())
    from realhires import smarttabs

    for v in smarttabs.FIELD_LABELS.values():
        add(v, "smarttabs.FIELD_LABELS")
    for table in (smarttabs.TEXT_OP_LABELS, smarttabs.NUMBER_OP_LABELS, smarttabs.YESNO_OP_LABELS,
                  smarttabs.MATCH_LABELS):
        for v in table.values():
            add(v, "smarttabs labels")
    for v in (smarttabs.YES, smarttabs.NO) + smarttabs.QUALITY_VALUES + smarttabs.FIXED_MESSAGES:
        add(v, "smarttabs")
    for t in smarttabs.TEMPLATES:
        add(t["name"], "smarttabs.TEMPLATES")
    # 2.4: moods (the labels, the keys, the cards' notes and playlist names, the estimate note)
    from realhires import moods

    for v in moods.MOODS + moods.TEMPOS + moods.ENERGIES + moods.KEY_NAMES + moods.PLAYLIST_NAMES:
        add(v, "moods")
    for v in moods.CARD_NOTES.values():
        add(v, "moods.CARD_NOTES")
    add(moods.ESTIMATE_NOTE, "moods.ESTIMATE_NOTE")
    # 2.5: For You (the mixes' names and descriptions, the page's two notes)
    from realhires import recommend

    for _mid, name, text in recommend.MIXES:
        add(name, "recommend.MIXES")
        add(text, "recommend.MIXES")
    add(recommend.HOW_NOTE, "recommend.HOW_NOTE")
    add(recommend.EMPTY_NOTE, "recommend.EMPTY_NOTE")
    # 2.6 (1ab): Delete Song… (the place files go, and the sentences of a refusal)
    from realhires import trash

    for v in (trash.RECYCLE_BIN, trash.TRASH) + trash.MESSAGES:
        add(v, "trash")

    # 2.5: ReplayGain, resampling, the output format and dither (the fixed texts of Playback info)
    from realhires import audioout
    from realhires import replaygain

    for v in (replaygain.NOT_KNOWN, replaygain.NOT_PLAYING, replaygain.NO_ALBUM_GAIN, replaygain.CHANGES,
              "No: " + replaygain.CHANGES, audioout.VOLUME_OFF, audioout.FORMAT_OFF, audioout.DITHER_OFF,
              audioout.resampling_text(44100, 44100, True, "High", 0) + ".", "This rate is chosen in Settings."):
        add(v, "replaygain/audioout")

    # 2.5: Tag Tools (the names of the cases; its fixed sentences are patterns)
    from realhires import tagformat

    for v in tagformat.CASE_LABELS.values():
        add(v, "tagformat.CASE_LABELS")
    # 2.5: the DSP chain (the built-in components' names, descriptions and parameters, and the
    # fixed messages of check_component() and the chain files; those with values are patterns)
    from realhires import dspchain

    for c in dspchain.BUILTIN:
        add(c["name"], "dspchain.BUILTIN")
        add(c["description"], "dspchain.BUILTIN")
        for p in c["params"]:
            add(p["label"], "dspchain.BUILTIN params")
            for ch in p.get("choices", []):
                add(ch["label"], "dspchain.BUILTIN choices")
    for v in dspchain.FIXED_MESSAGES:
        add(v, "dspchain.FIXED_MESSAGES")
    # 2.5: a layout of your own (the entries' names, the choices and the fixed messages of the
    # layout files; the export's error is a pattern)
    from realhires import layout as layout_mod

    for _, name in layout_mod.SIDEBAR + layout_mod.FOOT + layout_mod.LIBRARY:
        add(name, "layout entries")
    for table in (layout_mod.SIDE_LABELS, layout_mod.BAR_LABELS, layout_mod.COVER_LABELS, layout_mod.ROW_LABELS):
        for v in table.values():
            add(v, "layout choices")
    add(layout_mod.START_LAST_LABEL, "layout.START_LAST_LABEL")
    for v in layout_mod.FIXED_MESSAGES:
        add(v, "layout.FIXED_MESSAGES")
    # 2.5 (11c): the VST adapter's fixed sentences (those with values are patterns)
    from realhires import vsthost

    for v in vsthost.FIXED_MESSAGES:
        add(v, "vsthost.FIXED_MESSAGES")
    # 2.6 (1z): the sentence of a song that cannot be played, shown in the LCD
    from realhires import playerror

    for v in list(playerror.SENTENCES.values()) + list(playerror.CAUSES.values()):
        add(v, "playerror.SENTENCES/CAUSES")
    for name in i18n.PLACEHOLDER_NAMES:
        add(name, "i18n.PLACEHOLDER_NAMES")
    for v in i18n.VERDICT_NAMES:
        add(v, "i18n.VERDICT_NAMES")
    return out


def all_keys() -> Dict[str, List[str]]:
    keys: Dict[str, List[str]] = {}

    def merge(d: Dict[str, List[str]]) -> None:
        for k, v in d.items():
            keys.setdefault(k, []).extend(v)

    for p in PY_FILES:
        if os.path.exists(os.path.join(ROOT, p)):
            merge(python_keys(p))
    for name in sorted(os.listdir(os.path.join(ROOT, RUST_DIR))):
        if name.endswith(".rs"):
            merge(rust_keys(f"{RUST_DIR}/{name}"))
    merge(core_keys())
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
