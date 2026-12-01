"""The Tag Tools window and the All Tags window (2.5, docs/player-spec.md "11d").

**Tag Tools…** (every song menu, the album and group menus, a button in Properties)
works on a list of songs with one of six operations (`OPS`): fill tags from file
names, set a field from a pattern, find and replace, change case, number the tracks,
and rename files from tags.  The songs' tags are read in a thread; every change of an
option makes the plan again (`realhires/tagformat.py`, pure functions) and shows it in
the preview table: file, field, before, after, the skipped files with the reason, and
"N of M files will change".  Apply writes in a thread (`tagformat.apply_tags()`, which
is `tagedit.save_tags_each()`, or `tagformat.rename_files()`); a failure on one file is
listed and does not stop the others.  The window stays open for the next operation.

Renamed files take what the app keeps under their path along: the library index, the
play history, the moods and the loudness (`Library.rename_path()`) and the saved quality
check results (`ResultStore.rename_path()`) in the thread, and the likes, dislikes,
playlists, colour labels, the last song, the queue and the moods and loudness the window
holds in memory here (`paths_renamed()`).

**All Tags…** (a button in the Properties window of one song) lists every tag the file
holds (`tagformat.read_all_tags()`); in FLAC, Ogg and Opus files every field, in MP3
files the free ones (TXXX), can be added, changed and removed, and Save writes them
(`tagformat.write_all_tags()`).  Pictures and lyrics are shown but not edited here.
"""

from __future__ import annotations

import os
import queue
import threading
import tkinter as tk
from concurrent.futures import ThreadPoolExecutor
from tkinter import ttk
from typing import TYPE_CHECKING, Dict, List, Optional, Tuple

from . import tagedit, tagformat
from .i18n import N_, tr, tr_name, tr_text
from .player_pages import frame, label
from .player_theme import PillButton, Segmented
from .player_windows import _window, close_window

if TYPE_CHECKING:  # pragma: no cover
    from .player_gui import PlayerApp

OPS = ("names", "set", "replace", "case", "numbers", "rename")
OP_LABELS = {"names": N_("Fill tags from file names"), "set": N_("Set a field from a pattern"),
             "replace": N_("Find and replace"), "case": N_("Change case"), "numbers": N_("Number the tracks"),
             "rename": N_("Rename files from tags")}
NAME_PRESETS = ("%track%. %artist% - %title%", "%track% - %title%", "%track% %title%", "%artist% - %title%",
                "%artist%/%album%/%track% %title%", "%album artist%/%year% - %album%/%track% - %title%")
SET_PRESETS = ("%artist%", "$caps(%title%)", "$trim(%title%)", "%filename%", "$num(%track%,2)",
               "$if2(%album artist%,%artist%)")
RENAME_PRESETS = ("$num(%track%,2). %title%", "$num(%track%,2) - %title%", "$num(%track%,2) - %artist% - %title%",
                  "%artist% - %title%", "%title%")
ALL_TEXT = "all"            # Find and replace → In: all text fields
SET_FIELD = "album_artist"  # Set a field from a pattern: the field it starts with
MAX_ROWS = 600              # rows the preview shows; the rest is counted
MAX_LINES = 6               # sentences of the summary after Apply
DELAY_MS = 250              # typing pauses this long before the preview follows
FILE_FIELD = N_("File name")


def field_label(f: str) -> str:
    """The name of a preview row's field: a tag's label, or "File name"."""
    return tr(FILE_FIELD) if f == "file" else tr(tagedit.LABELS[f]) if f in tagedit.LABELS else f


def count_text(plans: list) -> str:
    """"3 of 12 files will change", with the skipped files after it."""
    changing, skipped, total = tagformat.plan_counts(plans)
    text = tr("{n} of {m} files will change", n=f"{changing:,}", m=f"{total:,}")
    if skipped:
        text += " · " + tr("{n} skipped", n=f"{skipped:,}")
    return text


def paths_renamed(app: "PlayerApp", pairs: List[Tuple[str, str]]) -> None:
    """Files were renamed (old path, new path): the likes, dislikes, playlists, colour
    labels, the last song, the queue, and the moods and loudness kept in memory follow
    them, the pages of the play history are drawn again, and the library is read again
    (its index already knows the new paths)."""
    changed = False
    moods = getattr(app, "moods", None)
    loudness, lock = getattr(app, "loudness", None), getattr(app, "_loud_lock", None)
    for old, new in pairs:
        changed = app.state.rename_path(old, new) or changed
        if app.queue is not None:
            app.queue.rename_path(old, new)
        t = app.by_path.pop(old, None)
        if t is not None:  # until the library has been read again
            t.path = new
            app.by_path[new] = t
        if isinstance(moods, dict) and old in moods:  # 2.4: the songs' moods
            moods[new] = moods.pop(old)
        if isinstance(loudness, dict) and lock is not None:  # 2.5: ReplayGain's measurements
            with lock:
                if old in loudness:
                    loudness[new] = loudness.pop(old)
    if changed:
        app.save_state()
    # an open Properties or All Tags window (Tag Tools… is one of their buttons) goes on with the new names
    moved = dict(pairs)
    e = getattr(app, "edit_window", None)
    if e is not None:
        e.paths = [moved.get(p, p) for p in e.paths]
    a = getattr(app, "alltags_window", None)
    if a is not None and a.path in moved:
        a.renamed(moved[a.path])
    if pairs:
        app._update_next()  # the engine may hold the song that follows gaplessly under its old path
        if getattr(app, "up_next_shown", False):
            app.up_next.refresh()
        app.foryou_changed()  # the play history now names the new paths
        app._refresh_pages({"played", "stats", "stats_details", "most_played", "place"})
        app.refresh_library()


def open_tag_tools(app: "PlayerApp", tracks: list, heading: str = "", rows=None) -> Optional["TagToolsWindow"]:
    """The Tag Tools window for these songs (`rows`: the list a song's menu was opened
    in, which the window can work on instead); one at a time: while one is open it is
    brought to the front."""
    w = getattr(app, "tagtools_window", None)
    if w is not None:
        try:
            if w.win.winfo_exists():
                w.win.lift()
                w.win.focus_force()
                return w
        except tk.TclError:
            pass
        app.tagtools_window = None
    tracks = [t for t in tracks if not getattr(t, "missing", False) and os.path.exists(t.path)]
    if not tracks:
        return None
    rows = [t for t in (rows or []) if not getattr(t, "missing", False) and hasattr(t, "path")
            and os.path.exists(t.path)]
    app.tagtools_window = TagToolsWindow(app, tracks, heading, rows if len(rows) > len(tracks) else None)
    return app.tagtools_window


def open_all_tags(app: "PlayerApp", track) -> Optional["AllTagsWindow"]:
    """The All Tags window of a song; one at a time."""
    w = getattr(app, "alltags_window", None)
    if w is not None:
        try:
            if w.win.winfo_exists():
                if w.path == track.path or w.saving:
                    w.win.lift()
                    w.win.focus_force()
                    return w
                w.close()
        except tk.TclError:
            pass
        app.alltags_window = None
    if not os.path.exists(track.path):
        return None
    app.alltags_window = AllTagsWindow(app, track)
    return app.alltags_window


def properties_buttons(window, parent) -> list:
    """The buttons the Properties window gets at its bottom left, after Acquire
    Metadata…: All Tags… (one song) and Tag Tools… (its songs)."""
    app, t = window.app, window.app.theme
    out = []
    if len(window.tracks) == 1:
        out.append(PillButton(parent, t, tr("All Tags…"), kind="plain",
                              command=lambda: open_all_tags(app, window.tracks[0])))
    out.append(PillButton(parent, t, tr("Tag Tools…"), kind="plain",
                          command=lambda: open_tag_tools(app, window.tracks, window.heading)))
    for b in out:
        b.pack(side="left", padx=(8, 0))
    return out


class TagToolsWindow:
    """See the module's header.  `self.v` holds the options' Tk variables, `self.plans`
    the plan on show, `self.error` what is wrong with the options; tests set the
    variables, call `replan()` and `apply()`, and wait for `self.busy` to end."""

    TITLE = N_("Tag Tools")

    def __init__(self, app: "PlayerApp", tracks: list, heading: str = "", rows=None):
        from .settings import Settings

        self.app, t = app, app.theme
        self.cfg = Settings.from_dict(app.cfg.to_dict())  # the threads get their own copy
        self.own: List[str] = [x.path for x in tracks]
        self.listed: Optional[List[str]] = [x.path for x in rows] if rows else None
        self.items: Dict[str, tagformat.Item] = {}
        self.existing: List[str] = []
        self.plans: list = []
        self.rows: list = []
        self.error = ""
        self.busy = "read"          # "read", "apply" or ""
        self.outcomes: list = []
        self.headline, self.lines = "", []
        self.gen = 0                # readings started; an older one's answer is dropped
        self.q: "queue.Queue" = queue.Queue()
        self._job: Optional[str] = None
        self.win = _window(app, tr(self.TITLE))
        self.win.protocol("WM_DELETE_WINDOW", self.close)
        self.win.bind("<<Close>>", lambda e: self.close())
        box = frame(self.win, t)
        box.pack(fill="both", expand=True, padx=22, pady=16)
        head = frame(box, t)
        head.pack(fill="x")
        if not heading and len(tracks) == 1:
            heading = tracks[0].display_title
        self.heading = label(head, t, tr_name(heading) if heading else tr(self.TITLE), "h2")
        self.heading.pack(side="left")
        self.scope = tk.StringVar(value="own")
        if self.listed:
            self.scope_names = {tr("This song") if len(self.own) == 1 else tr("{n} songs", n=f"{len(self.own):,}"): "own",
                                tr("All {n} songs of this list", n=f"{len(self.listed):,}"): "listed"}
            self.scope_shown = tk.StringVar(value=next(iter(self.scope_names)))
            self.scope_w = Segmented(head, t, list(self.scope_names), self.scope_shown, command=self._scope_changed)
            self.scope_w.pack(side="right")
        top = frame(box, t)
        top.pack(fill="x", pady=(12, 0))
        # the operations, on the left
        left = frame(top, t)
        left.pack(side="left", anchor="n", padx=(0, 22))
        memory = getattr(app, "tagtools_memory", None) or {}
        self.auto_names = "names_pattern" not in memory
        self.op = tk.StringVar(value=memory.get("op", OPS[0]))
        for op in OPS:
            ttk.Radiobutton(left, text=tr(OP_LABELS[op]), value=op, variable=self.op, style="P.TRadiobutton",
                            command=self._op_changed).pack(anchor="w", pady=2)
        # its options, on the right
        self.panel = frame(top, t)
        self.panel.pack(side="left", fill="both", expand=True, anchor="n")
        self.v: Dict[str, tk.Variable] = {}
        self.case_fields: Dict[str, tk.BooleanVar] = {}
        self.frames: Dict[str, tk.Frame] = {op: self._options(op, memory) for op in OPS}
        self.help = label(box, t, "", "small", fg="text2", justify="left", wraplength=780)
        self.help.pack(anchor="w", fill="x", pady=(8, 0))
        self.error_l = label(box, t, "", "small", fg="error", justify="left", wraplength=780)
        self.error_l.pack(anchor="w", fill="x")
        # the buttons and the lines above them are packed from the bottom, so a small window
        # shortens the preview and never hides them
        btns = frame(box, t)
        btns.pack(side="bottom", fill="x", pady=(10, 0))
        self.close_b = PillButton(btns, t, tr("Close"), kind="plain", command=self.close)
        self.close_b.pack(side="right")
        self.apply_b = PillButton(btns, t, tr("Apply"), command=self.apply)
        self.apply_b.pack(side="right", padx=(0, 8))
        self.apply_b.set(enabled=False)
        self.summary = label(box, t, "", "small", fg="text2", justify="left", wraplength=780)
        self.summary.pack(side="bottom", anchor="w", fill="x")
        self.bar = ttk.Progressbar(box, maximum=1, mode="determinate")
        self.status = label(box, t, "", "body", justify="left", wraplength=780)
        self.status.pack(side="bottom", anchor="w", fill="x", pady=(4, 0))
        # the row chosen in the preview, in full (a skipped file's reason is longer than its cell)
        self.detail = label(box, t, "", "small", fg="text2", justify="left", wraplength=780)
        self.detail.pack(side="bottom", anchor="w", fill="x", pady=(6, 0))
        # the preview
        holder = frame(box, t)
        holder.pack(fill="both", expand=True, pady=(6, 0))
        cols = (("file", tr("File"), 230), ("field", tr("Field"), 100), ("before", tr("Before"), 190),
                ("after", tr("After"), 310))
        self.tree = ttk.Treeview(holder, columns=[c[0] for c in cols], show="headings", style="P.Treeview",
                                 selectmode="browse", height=4)
        for key, text, width in cols:
            self.tree.heading(key, text=text, anchor="w")
            self.tree.column(key, width=width, minwidth=70, anchor="w", stretch=key != "field")
        sb = ttk.Scrollbar(holder, orient="vertical", command=self.tree.yview, style="P.Vertical.TScrollbar")
        self.tree.configure(yscrollcommand=sb.set)
        sb.pack(side="right", fill="y")
        self.tree.pack(side="left", fill="both", expand=True)
        self.tree.bind("<<TreeviewSelect>>", lambda e: self._show_detail())
        self._tag_colours()
        t.on_change(self._tag_colours, self.tree)
        box.bind("<Configure>", self._wrap, add="+")
        w, h = min(900, self.win.winfo_screenwidth() - 60), min(640, self.win.winfo_screenheight() - 90)
        self.win.geometry(f"{w}x{h}")
        self.win.minsize(min(700, w), min(520, h))
        self._show_op()
        self.read()
        self.win.after(80, self._poll)

    # ---- the options ---------------------------------------------------------
    def _var(self, name: str, default, memory: dict, kind=tk.StringVar) -> tk.Variable:
        v = kind(master=self.win, value=memory.get(name, default))
        v.trace_add("write", lambda *a: self.schedule())
        self.v[name] = v
        return v

    def _row(self, parent, text: str) -> tk.Frame:
        row = frame(parent, self.app.theme)
        row.pack(fill="x", pady=3)
        label(row, self.app.theme, text, "body", fg="text2", width=14).pack(side="left")
        return row

    def _pattern(self, parent, name: str, presets, memory: dict) -> ttk.Combobox:
        t = self.app.theme
        row = self._row(parent, tr("Pattern"))
        cb = ttk.Combobox(row, textvariable=self._var(name, presets[0], memory), values=list(presets),
                          style="P.TCombobox", font=t.f("body"))
        cb.pack(side="left", fill="x", expand=True)
        return cb

    def _choice(self, parent, text: str, name: str, values: list, labels: list, memory: dict,
                default: Optional[str] = None) -> ttk.Combobox:
        """A drop-down that shows `labels` and keeps the value of `values` in self.v[name]."""
        t = self.app.theme
        var = self._var(name, default or values[0], memory)
        if var.get() not in values:
            var.set(values[0])
        row = self._row(parent, text)
        shown = tk.StringVar(master=self.win, value=labels[values.index(var.get())])
        cb = ttk.Combobox(row, textvariable=shown, values=labels, state="readonly", style="P.TCombobox",
                          font=t.f("body"), width=max(len(x) for x in labels) + 4)
        cb.pack(side="left")
        cb.bind("<<ComboboxSelected>>", lambda e: var.set(values[cb.current()]))
        # the label follows the value when it is set from elsewhere (the session's memory, tests)
        var.trace_add("write", lambda *a: var.get() in values and shown.set(labels[values.index(var.get())]))
        cb.shown = shown  # type: ignore[attr-defined]
        return cb

    def _options(self, op: str, memory: dict) -> tk.Frame:
        t = self.app.theme
        f = frame(self.panel, t)
        fields = list(tagedit.FIELDS)
        names = [tr(tagedit.LABELS[x]) for x in fields]
        if op == "names":
            self._pattern(f, "names_pattern", NAME_PRESETS, memory)
        elif op == "set":
            # the spec's example, Album artist ← %artist%, rather than overwriting every title
            self._choice(f, tr("Field"), "set_field", fields, names, memory, default=SET_FIELD)
            self._pattern(f, "set_pattern", SET_PRESETS, memory)
        elif op == "replace":
            self._choice(f, tr("In"), "replace_in", [ALL_TEXT] + fields, [tr("All text fields")] + names, memory)
            for text, name in ((tr("Find"), "find"), (tr("Replace with"), "replacement")):
                row = self._row(f, text)
                ttk.Entry(row, textvariable=self._var(name, "", memory), style="P.TEntry",
                          font=t.f("body")).pack(side="left", fill="x", expand=True)
            row = self._row(f, "")
            ttk.Checkbutton(row, text=tr("Match case"), variable=self._var("match_case", False, memory, tk.BooleanVar),
                            style="P.TCheckbutton").pack(side="left", padx=(0, 16))
            ttk.Checkbutton(row, text=tr("Whole text only"), variable=self._var("whole", False, memory, tk.BooleanVar),
                            style="P.TCheckbutton").pack(side="left")
        elif op == "case":
            modes = list(tagformat.CASE_MODES)
            self._choice(f, tr("Case"), "case_mode", modes, [tr(tagformat.CASE_LABELS[m]) for m in modes], memory)
            row = self._row(f, tr("Fields"))
            grid = frame(row, t)
            grid.pack(side="left")
            chosen = memory.get("case_fields", ["title"])
            for i, x in enumerate(tagformat.TEXT_FIELDS):
                v = tk.BooleanVar(master=self.win, value=x in chosen)
                v.trace_add("write", lambda *a: self.schedule())
                self.case_fields[x] = v
                ttk.Checkbutton(grid, text=tr(tagedit.LABELS[x]), variable=v,
                                style="P.TCheckbutton").grid(row=i // 3, column=i % 3, sticky="w", padx=(0, 14))
        elif op == "numbers":
            row = self._row(f, tr("Start at"))
            ttk.Spinbox(row, from_=0, to=9999, width=6, textvariable=self._var("start", "1", memory),
                        style="P.TSpinbox", font=t.f("body")).pack(side="left")
            row = self._row(f, "")
            ttk.Checkbutton(row, text=tr("Write the number of tracks too (3/12)"),
                            variable=self._var("total", False, memory, tk.BooleanVar),
                            style="P.TCheckbutton").pack(side="left")
            row = self._row(f, tr("Disc"))
            ttk.Entry(row, textvariable=self._var("disc", "", memory), width=8, style="P.TEntry",
                      font=t.f("body")).pack(side="left")
            label(row, t, tr("empty: the disc number stays as it is"), "small", fg="text2").pack(side="left", padx=8)
        else:
            self._pattern(f, "rename_pattern", RENAME_PRESETS, memory)
        return f

    def help_text(self) -> str:
        op = self.op.get()
        if op == "names":
            return tr("Fields: {fields}. Put a / between folder names and the file's name, as in "
                      "%artist%/%album%/%track% %title%.", fields=tagformat.NAME_FIELD_LIST)
        if op in ("set", "rename"):
            text = tr("Fields: {fields}. Functions: {functions}. Write %% for a percent sign, and put other signs "
                      "between apostrophes.", fields=tagformat.FIELD_LIST, functions=tagformat.FUNCTION_LIST)
            if op == "rename":
                text += " " + tr("A file keeps its folder and its extension, its lyrics files (.lrc, .txt) follow "
                                 "it, a name that is taken gets “ (2)”, and the song that is playing is left alone.")
            return text
        if op == "numbers":
            return tr("The songs are numbered in the order of the list below.")
        if op == "case":
            return tr("Title Case gives every word a capital; Sentence case only the first. Words written all in "
                      "capitals (USA) stay as they are unless the whole text is.")
        return ""

    def _wrap(self, e) -> None:
        for w in (self.help, self.error_l, self.detail, self.status, self.summary):
            w.configure(wraplength=max(e.width - 10, 200))

    def row_text(self, row: tuple) -> Tuple[str, str, str, str]:
        """A preview row as the table shows it: file, field, before, after."""
        kind, path, f, before, after = row
        if kind == "skip":
            after = tr("Skipped: {reason}", reason=tr_text(after))
        elif kind == "same":
            after = tr("No change")
        return os.path.basename(path), field_label(f) if f else "", before, after

    def _show_detail(self) -> None:
        sel = self.tree.selection()
        i = self.tree.index(sel[0]) if sel else -1
        if not 0 <= i < min(len(self.rows), MAX_ROWS):
            self.detail.configure(text="")
            return
        name, f, before, after = self.row_text(self.rows[i])
        self.detail.configure(text=f"{name}: {f}: {before} → {after}" if f else f"{name}: {after}")

    def _tag_colours(self) -> None:
        t = self.app.theme
        self.tree.tag_configure("change", foreground=t.c("text"))
        self.tree.tag_configure("side", foreground=t.c("text2"))
        self.tree.tag_configure("same", foreground=t.c("disabled"))
        self.tree.tag_configure("skip", foreground=t.c("error"))
        self.tree.tag_configure("more", foreground=t.c("text2"))

    def _show_op(self) -> None:
        for op, f in self.frames.items():
            if op == self.op.get():
                f.pack(fill="x")
            else:
                f.pack_forget()
        self.help.configure(text=self.help_text())

    def _op_changed(self) -> None:
        self._show_op()
        self.replan()

    def set_op(self, op: str) -> None:
        self.op.set(op)
        self._op_changed()

    def _scope_changed(self) -> None:
        self.scope.set(self.scope_names[self.scope_shown.get()])
        self.read()

    def set_scope(self, scope: str) -> None:
        """"own" (the songs the window was opened for) or "listed" (the whole list)."""
        if self.listed:
            self.scope_shown.set(next(k for k, v in self.scope_names.items() if v == scope))
            self._scope_changed()

    @property
    def paths(self) -> List[str]:
        return list(self.listed) if self.listed and self.scope.get() == "listed" else list(self.own)

    # ---- reading ----------------------------------------------------------------
    def read(self) -> None:
        """Read the songs' tags, and what is in their folders, in a thread."""
        self.gen += 1
        gen, paths = self.gen, self.paths
        todo = [p for p in paths if p not in self.items]
        self.busy = "read"
        self._buttons()
        n = len(todo)
        self.status.configure(text=tr("Reading the tags of 1 song…") if n == 1 else
                              tr("Reading the tags of {n} songs…", n=f"{n:,}") if n else "")

        def work() -> None:
            try:
                with ThreadPoolExecutor(max_workers=4) as pool:
                    items = list(pool.map(tagformat.read_item, todo))
                existing = tagformat.folder_paths(paths)
            except Exception:  # noqa: BLE001 - shown as songs without tags; nothing is written from here
                items, existing = [tagformat.Item(p, {}) for p in todo], list(paths)
            self.q.put(("read", gen, items, existing))

        threading.Thread(target=work, daemon=True, name="realhires-tagtools-read").start()

    def _poll(self) -> None:
        try:
            if not self.win.winfo_exists():
                return
        except tk.TclError:
            return
        try:
            while True:
                kind, *rest = self.q.get_nowait()
                if kind == "read":
                    gen, items, existing = rest
                    for it in items:
                        self.items[it.path] = it
                    if gen == self.gen:
                        self.existing = existing
                        self.busy = ""
                        self._first_pattern()
                        self.replan()
                elif kind == "progress":
                    i, n = rest
                    self.bar.configure(maximum=max(n, 1), value=i)
                    if i < n:
                        self.status.configure(text=(tr("Renaming {i} of {n}…", i=f"{i + 1:,}", n=f"{n:,}")
                                                    if self.applying == "rename" else
                                                    tr("Saving {i} of {n}…", i=f"{i + 1:,}", n=f"{n:,}")))
                elif kind == "applied":
                    self._applied(rest[0])
        except queue.Empty:
            pass
        self.win.after(80, self._poll)

    def _first_pattern(self) -> None:
        """Until a pattern was chosen, Fill tags from file names starts with the first of
        its patterns that fits the first song's file name."""
        if not self.auto_names or not self.paths:
            return
        self.auto_names = False
        for preset in NAME_PRESETS:
            if tagformat.parse_name(preset, self.paths[0]) is not None:
                self.v["names_pattern"].set(preset)
                break

    # ---- the plan ---------------------------------------------------------------
    def schedule(self) -> None:
        """An option changed: make the plan again once typing pauses."""
        if self._job is not None:
            try:
                self.win.after_cancel(self._job)
            except tk.TclError:
                pass
        self._job = self.win.after(DELAY_MS, self.replan)

    def options(self) -> dict:
        """The options as plain values (kept for the session in `app.tagtools_memory`)."""
        out = {"op": self.op.get(), "case_fields": [f for f, v in self.case_fields.items() if v.get()]}
        for name, v in self.v.items():
            try:
                out[name] = v.get()
            except tk.TclError:
                out[name] = ""
        return out

    def make_plan(self) -> list:
        """The plan of the chosen operation for the songs (PatternError when an option is wrong)."""
        o = self.options()
        items = [self.items.get(p) or tagformat.Item(p, {}) for p in self.paths]
        op = o["op"]
        if op == "names":
            return tagformat.plan_from_names(items, o["names_pattern"])
        if op == "set":
            return tagformat.plan_set_field(items, o["set_field"], o["set_pattern"])
        if op == "replace":
            fields = tagformat.TEXT_FIELDS if o["replace_in"] == ALL_TEXT else [o["replace_in"]]
            return tagformat.plan_replace(items, fields, o["find"], o["replacement"], bool(o["match_case"]),
                                          bool(o["whole"]))
        if op == "case":
            return tagformat.plan_case(items, o["case_fields"], o["case_mode"])
        if op == "numbers":
            start = str(o["start"]).strip()
            if not (start.isascii() and start.isdigit()):
                raise tagformat.PatternError("Write the number to start at, such as 1.")
            return tagformat.plan_numbers(items, int(start), bool(o["total"]), o["disc"])
        return tagformat.plan_rename(items, o["rename_pattern"], self.existing, self.app.current or "")

    def replan(self) -> None:
        """Make the plan from the options and show it."""
        self._job = None
        if self.busy:
            return
        self.app.tagtools_memory = self.options()
        try:
            self.plans, self.error = self.make_plan(), ""
        except tagformat.PatternError as exc:
            self.plans, self.error = [], str(exc)
        self.rows = tagformat.plan_rows(self.plans)
        self.error_l.configure(text=tr_text(self.error))
        self.tree.delete(*self.tree.get_children())
        self.detail.configure(text="")
        for row in self.rows[:MAX_ROWS]:
            self.tree.insert("", "end", values=self.row_text(row), tags=(row[0],))
        if len(self.rows) > MAX_ROWS:
            self.tree.insert("", "end", values=(tr("… and {n} more.", n=f"{len(self.rows) - MAX_ROWS:,}"), "", "", ""),
                             tags=("more",))
        self.status.configure(text="" if self.error else count_text(self.plans))
        self._buttons()

    def _buttons(self) -> None:
        self.apply_b.set(enabled=not self.busy and not self.error and any(p.changed for p in self.plans))
        self.close_b.set(enabled=self.busy != "apply")

    # ---- applying ---------------------------------------------------------------
    def apply(self) -> bool:
        """Write the plan on show in a thread; False when there is nothing to do."""
        if self._job is not None:  # an option was just changed: its plan first
            self.win.after_cancel(self._job)
            self.replan()
        if self.busy or self.error or not any(p.changed for p in self.plans):
            return False
        plans, cfg, app = list(self.plans), self.cfg, self.app
        self.applying = "rename" if self.op.get() == "rename" else "tags"
        self.busy = "apply"
        self._buttons()
        self.summary.configure(text="")
        self.bar.configure(value=0, maximum=max(sum(1 for p in plans if p.changed), 1))
        self.bar.pack(side="bottom", fill="x", pady=(4, 0), after=self.summary)
        self.status.configure(text=tr("Starting…"))

        def progress(i: int, n: int, path: str) -> None:
            self.q.put(("progress", i, n))

        def work() -> None:
            try:
                if self.applying == "rename":
                    out = tagformat.rename_files(plans, progress, playing=lambda: app.current or "", cfg=cfg)
                else:
                    out = tagformat.apply_tags(plans, cfg, progress)
            except Exception as exc:  # noqa: BLE001 (neither raises; this is a last resort)
                out = [tagedit.TagOutcome(p.path, False, tr("Could not save the information: {error}", error=exc))
                       for p in plans if p.changed]
            self.q.put(("applied", out))

        threading.Thread(target=work, daemon=True, name="realhires-tagtools-apply").start()
        return True

    def _applied(self, outcomes: list) -> None:
        self.outcomes = outcomes
        self.bar.pack_forget()
        if self.applying == "rename" and all(isinstance(o, tagformat.RenameOutcome) for o in outcomes):
            self.headline, self.lines = tagformat.rename_summary(outcomes)
            pairs = [(o.path, o.new_path) for o in outcomes if o.new_path != o.path]
            moved = dict(pairs)
            self.own = [moved.get(p, p) for p in self.own]
            if self.listed:
                self.listed = [moved.get(p, p) for p in self.listed]
            for old in moved:
                self.items.pop(old, None)
            paths_renamed(self.app, pairs)
        else:
            self.headline, self.lines = tagedit.save_summary(outcomes)
            done = [o.path for o in outcomes if o.ok]
            for p in done:
                self.items.pop(p, None)
            self.app.tags_saved(done)
        more = len(self.lines) - MAX_LINES
        self.summary.configure(text="\n".join([tr_text(self.headline)] + [tr_text(x) for x in self.lines[:MAX_LINES]]
                                              + ([tr("… and {n} more.", n=f"{more:,}")] if more > 0 else [])))
        self.read()  # the files as they are now, for the next operation

    def close(self) -> None:
        if self.busy == "apply":
            return  # the files are being written; the window closes when that is done
        if getattr(self.app, "tagtools_window", None) is self:
            self.app.tagtools_window = None
        close_window(self.win)


class FieldDialog:
    """Asks for a field's name and value (All Tags → Add…, Edit…); `check(name, value)`
    returns them cleaned or raises TagError, whose message is shown under the fields."""

    def __init__(self, app: "PlayerApp", parent, title: str, name: str, value: str, check, ok: str = N_("OK")):
        self.app, t = app, app.theme
        self.check = check
        self.result: Optional[Tuple[str, str]] = None
        self.win = _window(app, title)
        self.win.transient(parent)
        self.win.protocol("WM_DELETE_WINDOW", self.cancel)
        self.win.bind("<<Close>>", lambda e: self.cancel())
        box = frame(self.win, t)
        box.pack(fill="both", expand=True, padx=22, pady=18)
        self.name, self.value = tk.StringVar(value=name), tk.StringVar(value=value)
        for i, (text, var) in enumerate(((tr("Name"), self.name), (tr("Value"), self.value))):
            label(box, t, text, "body", fg="text2").grid(row=i, column=0, sticky="w", padx=(0, 14), pady=4)
            e = ttk.Entry(box, textvariable=var, width=44, style="P.TEntry", font=t.f("body"))
            e.grid(row=i, column=1, sticky="we", pady=4)
            e.bind("<Return>", lambda ev: self.submit())
            e.bind("<KP_Enter>", lambda ev: self.submit())
            if i == (1 if name else 0):
                e.focus_set()
                e.select_range(0, "end")
        box.columnconfigure(1, weight=1)
        self.error = label(box, t, "", "small", fg="error", wraplength=420, justify="left")
        self.error.grid(row=2, column=0, columnspan=2, sticky="w")
        btns = frame(box, t)
        btns.grid(row=3, column=0, columnspan=2, sticky="e", pady=(10, 0))
        PillButton(btns, t, tr(ok), command=self.submit).pack(side="right")
        PillButton(btns, t, tr("Cancel"), kind="plain", command=self.cancel).pack(side="right", padx=(0, 8))

    def submit(self) -> None:
        try:
            self.result = self.check(self.name.get(), self.value.get())
        except tagedit.TagError as exc:
            self.error.configure(text=tr_text(str(exc)))
            return
        close_window(self.win)

    def cancel(self) -> None:
        self.result = None
        close_window(self.win)

    def run(self) -> Optional[Tuple[str, str]]:
        try:
            self.win.grab_set()
        except tk.TclError:
            pass
        self.win.wait_window()
        return self.result


class AllTagsWindow:
    """Properties → All Tags…: every tag the song's file holds, as name and value.
    `self.work` holds the rows on show, each [origin, name, value, kind] (origin: which
    of the file's free fields it was, None for an added one, -1 for a row that is only
    shown); `add()`, `edit()` and `remove()` change it, `save()` writes it in a thread."""

    TITLE = N_("All Tags")

    def __init__(self, app: "PlayerApp", track):
        from .settings import Settings

        self.app, t = app, app.theme
        self.path = track.path
        self.cfg = Settings.from_dict(app.cfg.to_dict())
        self.tags: Optional[tagformat.AllTags] = None
        self.work: List[list] = []
        self.initial: List[list] = []
        self.seen = 0
        self.saving = False
        self.outcome = None
        self.q: "queue.Queue" = queue.Queue()
        self.win = _window(app, tr(self.TITLE))
        self.win.protocol("WM_DELETE_WINDOW", self.close)
        self.win.bind("<<Close>>", lambda e: self.close())
        box = frame(self.win, t)
        box.pack(fill="both", expand=True, padx=22, pady=16)
        label(box, t, track.display_title, "h2").pack(anchor="w")
        self.file_l = label(box, t, os.path.basename(self.path), "small", fg="text2")
        self.file_l.pack(anchor="w")
        self.note = label(box, t, tr("Reading the tags of 1 song…"), "small", fg="text2", justify="left",
                          wraplength=600)
        self.note.pack(anchor="w", fill="x", pady=(6, 0))
        holder = frame(box, t)
        holder.pack(fill="both", expand=True, pady=(8, 0))
        self.tree = ttk.Treeview(holder, columns=("name", "value"), show="headings", style="P.Treeview",
                                 selectmode="browse", height=12)
        self.tree.heading("name", text=tr("Name"), anchor="w")
        self.tree.heading("value", text=tr("Value"), anchor="w")
        self.tree.column("name", width=220, minwidth=90, anchor="w", stretch=False)
        self.tree.column("value", width=400, minwidth=120, anchor="w")
        sb = ttk.Scrollbar(holder, orient="vertical", command=self.tree.yview, style="P.Vertical.TScrollbar")
        self.tree.configure(yscrollcommand=sb.set)
        sb.pack(side="right", fill="y")
        self.tree.pack(side="left", fill="both", expand=True)
        self.tree.bind("<<TreeviewSelect>>", lambda e: self._buttons())
        self.tree.bind("<Double-Button-1>", lambda e: self.edit_selected())
        self._tag_colours()
        t.on_change(self._tag_colours, self.tree)
        self.error = label(box, t, "", "small", fg="error", justify="left", wraplength=600)
        self.error.pack(anchor="w", fill="x", pady=(6, 0))
        btns = frame(box, t)
        btns.pack(fill="x", pady=(8, 0))
        self.add_b = PillButton(btns, t, tr("Add…"), kind="plain", command=self.add_dialog)
        self.edit_b = PillButton(btns, t, tr("Edit…"), kind="plain", command=self.edit_selected)
        self.remove_b = PillButton(btns, t, tr("Remove"), kind="plain", command=self.remove_selected)
        for b in (self.add_b, self.edit_b, self.remove_b):
            b.pack(side="left", padx=(0, 8))
            b.set(enabled=False)
        self.close_b = PillButton(btns, t, tr("Close"), kind="plain", command=self.close)
        self.close_b.pack(side="right")
        self.save_b = PillButton(btns, t, tr("Save"), command=self.save)
        self.save_b.pack(side="right", padx=(0, 8))
        self.save_b.set(enabled=False)
        box.bind("<Configure>", lambda e: [w.configure(wraplength=max(e.width - 10, 200))
                                           for w in (self.note, self.error)], add="+")
        w, h = min(700, self.win.winfo_screenwidth() - 60), min(560, self.win.winfo_screenheight() - 90)
        self.win.geometry(f"{w}x{h}")
        self.win.minsize(min(520, w), min(400, h))
        self.read()
        self.win.after(80, self._poll)

    def renamed(self, path: str) -> None:
        """The song's file was renamed (Tag Tools): the window goes on with its new name."""
        self.path = path
        self.file_l.configure(text=os.path.basename(path))

    def _tag_colours(self) -> None:
        t = self.app.theme
        self.tree.tag_configure("free", foreground=t.c("text"))
        self.tree.tag_configure("fixed", foreground=t.c("text2"))

    def read(self) -> None:
        path = self.path
        threading.Thread(target=lambda: self.q.put(("read", tagformat.read_all_tags(path))), daemon=True,
                         name="realhires-alltags-read").start()

    def _poll(self) -> None:
        try:
            if not self.win.winfo_exists():
                return
        except tk.TclError:
            return
        try:
            while True:
                kind, value = self.q.get_nowait()
                if kind == "read":
                    self._loaded(value)
                else:
                    self._saved(value)
        except queue.Empty:
            pass
        self.win.after(80, self._poll)

    def _loaded(self, tags: tagformat.AllTags) -> None:
        self.tags = tags
        self.work, k = [], 0
        for r in tags.rows:
            free = r.kind in tagformat.FREE_KINDS and tags.writable
            self.work.append([k if free else -1, r.name, r.value, r.kind if free or r.kind not in tagformat.FREE_KINDS
                              else "fixed"])
            k += free
        self.seen = k
        self.initial = [list(w) for w in self.work]
        notes = [tr_text(tags.note)] if tags.note else []
        if tags.writable and any(r.kind in ("picture", "lyrics") for r in tags.rows):
            notes.append(tr_text(tagformat.PROTECTED_NOTE))
        if tags.writable and not tags.rows:
            notes.append(tr("This file has no tags yet."))
        self.note.configure(text=" ".join(notes))
        self._draw()

    def shown_name(self, row: list) -> str:
        """A row's name: an MP3 frame that holds a field of Properties gets the field's name
        beside its id ("TIT2 (Title)")."""
        field = tagformat.ID3_FIELDS.get(row[1]) if self.tags is not None and self.tags.kind == "id3" else None
        return f"{row[1]} ({tr(tagedit.LABELS[field])})" if field else row[1]

    def shown_value(self, row: list) -> str:
        _, _, value, kind = row
        if kind == "picture":
            return tr("(a picture)")
        if kind == "lyrics":
            return tr("(lyrics)")
        if kind == "data":
            return tr("({n} bytes)", n=value)
        return value

    def _draw(self) -> None:
        self.tree.delete(*self.tree.get_children())
        for i, row in enumerate(self.work):
            self.tree.insert("", "end", iid=str(i), values=(self.shown_name(row), self.shown_value(row)),
                             tags=("free" if row[3] in tagformat.FREE_KINDS else "fixed",))
        self._buttons()

    def selected(self) -> Optional[int]:
        sel = self.tree.selection()
        return int(sel[0]) if sel else None

    @property
    def dirty(self) -> bool:
        return self.work != self.initial

    def _buttons(self) -> None:
        ok = self.tags is not None and self.tags.writable and not self.saving
        i = self.selected()
        kind = self.work[i][3] if i is not None and i < len(self.work) else ""
        self.add_b.set(enabled=ok)
        self.edit_b.set(enabled=ok and kind == "text")
        self.remove_b.set(enabled=ok and kind in tagformat.FREE_KINDS)
        self.save_b.set(enabled=ok and self.dirty)
        self.close_b.set(enabled=not self.saving)

    # ---- changing the rows --------------------------------------------------------
    def _check(self, name: str, value: str) -> Tuple[str, str]:
        return tagformat.check_free_tag(self.tags.kind if self.tags else "vorbis", name, value)

    def add(self, name: str, value: str) -> None:
        """A new field (TagError when its name or value cannot be written)."""
        name, value = self._check(name, value)
        self.work.append([None, name, value, "text"])
        self._draw()
        self.tree.selection_set(str(len(self.work) - 1))
        self.tree.see(str(len(self.work) - 1))

    def edit(self, index: int, name: str, value: str) -> None:
        row = self.work[index]
        if row[3] != "text":
            raise tagedit.TagError("A value of several lines cannot be changed here; it can be removed.")
        if (name, value) != (row[1], row[2]):
            row[1], row[2] = self._check(name, value)
        self._draw()
        self.tree.selection_set(str(index))

    def remove(self, index: int) -> None:
        if self.work[index][3] in tagformat.FREE_KINDS:
            del self.work[index]
            self._draw()

    def add_dialog(self) -> None:
        if self.tags is None or not self.tags.writable or self.saving:
            return
        got = FieldDialog(self.app, self.win, tr("Add a field"), "", "", self._check, ok=N_("Add")).run()
        if got:
            self.add(*got)

    def edit_selected(self) -> None:
        i = self.selected()
        if i is None or self.saving or self.tags is None or not self.tags.writable or self.work[i][3] != "text":
            return
        row = self.work[i]
        got = FieldDialog(self.app, self.win, tr("Edit the field"), row[1], row[2],
                          lambda n, v: (n, v) if (n, v) == (row[1], row[2]) else self._check(n, v)).run()
        if got:
            self.edit(i, *got)

    def remove_selected(self) -> None:
        i = self.selected()
        if i is not None and not self.saving:
            self.remove(i)

    # ---- saving ------------------------------------------------------------------
    def free_rows(self) -> list:
        """What `write_all_tags()` gets: the free fields on show, in their order."""
        return [(row[0], row[1], row[2]) for row in self.work if row[3] in tagformat.FREE_KINDS]

    def save(self) -> bool:
        if self.saving or self.tags is None or not self.tags.writable or not self.dirty:
            return False
        self.saving = True
        self.error.configure(text="")
        self._buttons()
        path, new, seen, cfg = self.path, self.free_rows(), self.seen, self.cfg
        threading.Thread(target=lambda: self.q.put(("saved", tagformat.write_all_tags(path, new, seen, cfg))),
                         daemon=True, name="realhires-alltags-save").start()
        return True

    def _saved(self, outcome) -> None:
        self.saving = False
        self.outcome = outcome
        if outcome.ok:
            self.app.tags_saved([self.path])
            self.note.configure(text=tr("Saved."))
            self.read()
        else:
            self.error.configure(text=tr_text(outcome.message))
        self._buttons()

    def close(self) -> None:
        if self.saving:
            return
        if getattr(self.app, "alltags_window", None) is self:
            self.app.alltags_window = None
        close_window(self.win)
