"""The DSP chain and the DSP Manager in the Tk player (2.5, docs/player-spec.md "11a. The
DSP chain and its components" and "11b. Third-party components").

* `DspMixin` (which `PlayerApp` inherits): the components (`self.components`, the
  built-in ones and those of the components folder, `dspchain.load_components()`; read at
  start, after changes in the app and when the DSP Manager opens), the filters of the
  FFmpeg in use (`self.dsp_filters`, asked in a thread at start: a component whose filter
  this FFmpeg lacks is shown as unavailable and left out), and the chain the engine runs
  (`apply_dsp()`, `dspchain.active()` over `self.state.dsp`).  `dsp_changed()` applies and
  saves a change (heard at once: the engine restarts the song at its position).
* `DspManager` (`open_dsp()`, one at a time): "DSP on"; Active (the chain in order: a
  switch per entry in its On column, drag to reorder or Up/Down, Remove, and the selected
  entry's parameters as sliders and menus with Reset); Available (built-in, then installed
  components, with author and description; double-click or Add; Import component…, Open
  components folder, Remove, which deletes the file); named chain presets (save, load,
  delete, export and import as `universal-music-player-dsp-chain` files).
* VST plugins (2.5 item 11c, `player_vst.VstMixin`): Available's "VST plugins" group holds
  Add VST plugin… (a file dialog, the question `vsthost.QUESTION`, then the check in a
  process of its own); the plugins follow the chain in Active (rows ``v<i>``), each with
  its On switch, moved among themselves (drag, Up/Down), removed, and set with sliders that
  show the plugin's own names and value texts (asked from the plugin), with Reset (the
  values the plugin had when it was loaded).  "DSP on" switches them too.
"""

from __future__ import annotations

import copy
import os
import threading
import tkinter as tk
from tkinter import filedialog, messagebox, ttk
from typing import TYPE_CHECKING, Dict, List, Optional, Tuple

from . import APP_NAME
from . import dspchain as d
from . import vsthost
from .i18n import N_, tr, tr_text
from .player_pages import frame, label
from .player_theme import PillButton, Slider
from .player_windows import _window, ask_name, close_window
from .player_vst import VstMixin

if TYPE_CHECKING:  # pragma: no cover
    from .player_gui import PlayerApp

POLL_MS = 150          # how often the app looks whether the thread knows FFmpeg's filters
STATUS_MS = 1000       # how often the Manager's status line looks at the engine
PARAMS_HEIGHT = 230    # the parameters' area scrolls above this height
WRAP = 380             # the widest the notes are
DSP_MANAGER = N_("DSP Manager…")


def comp_text(comp: Optional[dict], text: str) -> str:
    """A text of a component as shown: translated for the built-in ones, as written for
    those of other authors."""
    if comp is not None and comp.get("builtin"):
        return tr(text)
    return text


def vst_value_text(p: dict) -> str:
    """A VST parameter's value as its plugin writes it ("-6.0 dB"), else as a percentage."""
    text = " ".join(x for x in (p.get("display", ""), p.get("label", "")) if x)
    return text or f"{round(float(p.get('value', 0.0)) * 100)} %"


def value_shown(p: dict, value) -> str:
    """A parameter's value as the Manager shows it ("4 dB", "Normal")."""
    if p["kind"] == "choice":
        c = next((c for c in p["choices"] if c["value"] == value), None)
        return tr(c["label"]) if c is not None and p.get("_builtin") else (c["label"] if c else d.value_text(value))
    unit = p.get("unit", "")
    text = d.fmt(float(value))
    return f"{text} {unit}".strip() if unit and unit not in ("×", ":1") else text + unit


class DspMixin(VstMixin):
    """The DSP chain of the Tk player: its components, FFmpeg's filters, the engine's chain
    (and the VST plugins, `VstMixin`)."""

    def _init_dsp(self: "PlayerApp") -> None:
        self.components, self.component_problems = d.load_components()
        self.dsp_filters = None            # the FFmpeg's filters (None until known, or unknown)
        self.dsp_window: Optional["DspManager"] = None
        self._dsp_found: Optional[tuple] = None
        threading.Thread(target=self._ask_dsp_filters, name="dsp-filters", daemon=True).start()
        self.root.after(POLL_MS, self._wait_dsp_filters)
        self.apply_dsp()
        self._init_vst()  # 2.5 (11c): the VST plugins (player_vst.py)

    def _ask_dsp_filters(self: "PlayerApp") -> None:
        self._dsp_found = (d.ffmpeg_filters(),)

    def _wait_dsp_filters(self: "PlayerApp") -> None:
        if self._dsp_found is None:
            self.root.after(POLL_MS, self._wait_dsp_filters)
            return
        self.dsp_filters = self._dsp_found[0]
        self.apply_dsp()
        if self.dsp_window is not None:
            self.dsp_window.refresh()

    def reload_components(self: "PlayerApp") -> None:
        """The components folder read again (the Manager opens, a component was imported or removed)."""
        self.components, self.component_problems = d.load_components()
        self.apply_dsp()

    def dsp_active(self: "PlayerApp") -> Optional[d.Active]:
        return d.active(self.state.dsp, self.components, self.dsp_filters)

    def apply_dsp(self: "PlayerApp") -> None:
        self.engine.set_dsp(self.dsp_active())

    def dsp_changed(self: "PlayerApp", save: bool = True) -> None:
        """The chain was changed in the Manager: heard at once, saved (`save`), and Playback
        info's DSP row follows."""
        self.apply_dsp()
        self.apply_vst()  # ("DSP on" switches the VST plugins too)
        if save:
            self.save_state()
        if self.info_window is not None and self.info_window.win.winfo_exists():
            self.info_window.refresh()

    def dsp_summary(self: "PlayerApp") -> str:
        """Playback info's DSP row: "Off" or "3 active" (translated; the VST plugins that are on count too)."""
        n = d.count_active(self.state.dsp, self.components, self.dsp_filters) + len(self.vst_names())
        return tr_text(f"{n} active" if n else d.OFF)

    def dsp_row(self: "PlayerApp") -> str:
        """The DSP row's text (what Copy copies): the summary, and why FFmpeg refused the chain."""
        err = self.engine.dsp_error
        if not err:
            return self.dsp_summary()
        return tr("{value}. {note}", value=self.dsp_summary(), note=tr_text(d.REFUSED))

    def open_dsp(self: "PlayerApp") -> "DspManager":
        """The DSP Manager (Settings → Playback, Playback info's DSP row, a right-click on the
        equalizer button); one at a time."""
        w = self.dsp_window
        if w is not None and w.win.winfo_exists():
            w.win.deiconify()
            w.win.lift()
            w.reload()
            return w
        self.dsp_window = DspManager(self)
        return self.dsp_window


class DspManager:
    """The DSP Manager window (see the module's docstring)."""

    def __init__(self, app: "PlayerApp"):
        self.app, t = app, app.theme
        self.win = _window(app, tr("DSP Manager"))
        self.win.protocol("WM_DELETE_WINDOW", self.close)
        self.win.bind("<<Close>>", lambda e: self.close())
        self.selected: Optional[int] = None     # the Active entry shown below the list
        self.vst_sel: Optional[int] = None      # or the VST plugin (11c)
        self._drag: Optional[int] = None
        self._drag_vst = False
        self._dragged = False
        box = frame(self.win, t)
        box.pack(fill="both", expand=True, padx=20, pady=14)
        # the bottom first, so that a small screen shortens the lists and never hides it
        bottom = frame(box, t)
        bottom.pack(side="bottom", fill="x", pady=(10, 0))
        PillButton(bottom, t, tr("Done"), command=self.close).pack(side="right")
        self.note = label(bottom, t, "", "small", fg="text2", justify="left", wraplength=640)
        self.note.pack(side="left", fill="x")
        top = frame(box, t)
        top.pack(fill="x")
        self.v_on = tk.BooleanVar(master=self.win, value=bool(app.state.dsp.get("on")))
        ttk.Checkbutton(top, text=tr("DSP on"), variable=self.v_on, style="P.TCheckbutton",
                        command=self._toggle_on).pack(side="left")
        self.status = label(top, t, "", "small", fg="text2", justify="left", wraplength=560)
        self.status.pack(side="left", padx=(16, 0))
        # the chain presets
        pre = frame(box, t)
        pre.pack(fill="x", pady=(10, 0))
        label(pre, t, tr("Chain preset"), "body", fg="text2").pack(side="left", padx=(0, 8))
        self.v_preset = tk.StringVar(master=self.win, value="")
        self.preset_box = ttk.Combobox(pre, textvariable=self.v_preset, state="readonly", style="P.TCombobox",
                                       font=t.f("body"), width=22, postcommand=self._fill_presets)
        self.preset_box.pack(side="left")
        self.preset_box.bind("<<ComboboxSelected>>", lambda e: self.load_preset(self.v_preset.get()))
        for text, cmd in ((tr("Save as preset…"), self.save_preset), (tr("Delete…"), self.delete_preset),
                          (tr("Import…"), self.import_chain), (tr("Export…"), self.export_chain)):
            PillButton(pre, t, text, kind="plain", command=cmd).pack(side="left", padx=(8, 0))
        # the two columns
        cols = frame(box, t)
        cols.pack(fill="both", expand=True, pady=(12, 0))
        left, right = frame(cols, t), frame(cols, t)
        left.pack(side="left", fill="both", expand=True)
        right.pack(side="left", fill="both", expand=True, padx=(24, 0))
        self._build_active(left)
        self._build_available(right)
        w = min(960, self.win.winfo_screenwidth() - 40)
        h = min(680, self.win.winfo_screenheight() - 110)
        self.win.geometry(f"{w}x{h}")
        self.win.minsize(min(820, w), min(560, h))
        app.reload_components()
        self.refresh()
        self.win.after(STATUS_MS, self._tick)

    # ---- building ---------------------------------------------------------
    def _tree(self, parent, cols, height: int, show: str = "headings") -> ttk.Treeview:
        holder = frame(parent, self.app.theme)
        holder.pack(fill="both", expand=True)
        tree = ttk.Treeview(holder, columns=[c[0] for c in cols], show=show, style="P.Treeview",
                            selectmode="browse", height=height)
        for key, text, width, stretch in cols:
            tree.heading(key, text=text, anchor="w")
            tree.column(key, width=width, minwidth=40, anchor="w", stretch=stretch)
        sb = ttk.Scrollbar(holder, orient="vertical", command=tree.yview, style="P.Vertical.TScrollbar")
        tree.configure(yscrollcommand=sb.set)
        sb.pack(side="right", fill="y")
        tree.pack(side="left", fill="both", expand=True)
        return tree

    def _build_active(self, parent) -> None:
        t = self.app.theme
        label(parent, t, tr("Active"), "h2").pack(anchor="w", pady=(0, 4))
        self.active = self._tree(parent, [("on", tr("On"), 60, False), ("name", tr("Component"), 260, True)], 7)
        self.active.bind("<<TreeviewSelect>>", lambda e: self._active_selected())
        self.active.bind("<ButtonPress-1>", self._press)
        self.active.bind("<B1-Motion>", self._motion)
        self.active.bind("<ButtonRelease-1>", self._release)
        self.active.bind("<Delete>", lambda e: self.remove_entry())
        btns = frame(parent, t)
        btns.pack(fill="x", pady=(6, 0))
        self.up_b = PillButton(btns, t, tr("Up"), kind="plain", command=lambda: self.move(-1))
        self.down_b = PillButton(btns, t, tr("Down"), kind="plain", command=lambda: self.move(1))
        self.remove_b = PillButton(btns, t, tr("Remove"), kind="plain", command=self.remove_entry)
        for b in (self.up_b, self.down_b, self.remove_b):
            b.pack(side="left", padx=(0, 8))
        label(parent, t, tr("Drag a component to change the order: the chain runs from the top down, after the "
                            "equalizer."), "small", fg="text2", wraplength=WRAP, justify="left").pack(
            anchor="w", pady=(6, 0))
        # the selected entry's parameters
        head = frame(parent, t)
        head.pack(fill="x", pady=(10, 2))
        self.p_title = label(head, t, "", "body_b")
        self.p_title.pack(side="left")
        self.reset_b = PillButton(head, t, tr("Reset"), kind="plain", command=self.reset_params)
        self.reset_b.pack(side="right")
        self.v_entry_on = tk.BooleanVar(master=self.win, value=True)
        self.entry_on = ttk.Checkbutton(head, text=tr("On"), variable=self.v_entry_on, style="P.TCheckbutton",
                                        command=self._entry_toggled)
        self.entry_on.pack(side="right", padx=(0, 10))
        outer = frame(parent, t)
        outer.pack(fill="x")
        self.p_canvas = tk.Canvas(outer, height=PARAMS_HEIGHT, highlightthickness=0, bd=0)
        t.reg(self.p_canvas, bg="bg")
        self.p_scroll = ttk.Scrollbar(outer, orient="vertical", command=self.p_canvas.yview,
                                      style="P.Vertical.TScrollbar")
        self.p_canvas.configure(yscrollcommand=self.p_scroll.set)
        self.p_canvas.pack(side="left", fill="x", expand=True)
        self.params = frame(self.p_canvas, t)
        self.p_window = self.p_canvas.create_window(0, 0, window=self.params, anchor="nw")
        self.params.bind("<Configure>", lambda e: self._params_size())
        self.p_canvas.bind("<Configure>", lambda e: self.p_canvas.itemconfigure(self.p_window, width=e.width))
        self.p_rows: Dict[str, Tuple[object, tk.Label]] = {}

    def _build_available(self, parent) -> None:
        t = self.app.theme
        label(parent, t, tr("Available"), "h2").pack(anchor="w", pady=(0, 4))
        self.avail = self._tree(parent, [("author", tr("Author"), 150, False)], 9, show="tree headings")
        self.avail.heading("#0", text=tr("Component"), anchor="w")
        self.avail.column("#0", width=230, minwidth=120, stretch=True)
        self.avail.bind("<<TreeviewSelect>>", lambda e: self._available_selected())
        self.avail.bind("<Double-Button-1>", lambda e: self.add_selected())
        self.avail.bind("<Return>", lambda e: self.add_selected())
        self.desc = label(parent, t, "", "small", fg="text2", justify="left", wraplength=WRAP)
        self.desc.pack(anchor="w", fill="x", pady=(6, 0))
        btns = frame(parent, t)
        btns.pack(fill="x", pady=(6, 0))
        self.add_b = PillButton(btns, t, tr("Add"), command=self.add_selected)
        self.add_b.grid(row=0, column=0, sticky="w", padx=(0, 8), pady=(0, 6))
        self.rm_comp_b = PillButton(btns, t, tr("Remove…"), kind="plain", command=self.remove_component)
        self.rm_comp_b.grid(row=0, column=1, sticky="w", pady=(0, 6))
        PillButton(btns, t, tr("Import component…"), kind="plain", command=self.import_component).grid(
            row=1, column=0, sticky="w", padx=(0, 8))
        PillButton(btns, t, tr("Open components folder"), kind="plain", command=self.open_folder).grid(
            row=1, column=1, sticky="w")
        PillButton(btns, t, tr("Add VST plugin…"), kind="plain", command=self.add_vst_plugin).grid(
            row=2, column=0, sticky="w", pady=(6, 0))
        self.problems = label(parent, t, "", "small", fg="error", justify="left", wraplength=WRAP)
        self.problems.pack(anchor="w", fill="x", pady=(6, 0))

    def _params_size(self) -> None:
        self.p_canvas.configure(scrollregion=self.p_canvas.bbox("all"))
        need = self.params.winfo_reqheight()
        self.p_canvas.configure(height=min(PARAMS_HEIGHT, max(need, 1)))
        if need > PARAMS_HEIGHT:
            if not self.p_scroll.winfo_manager():
                self.p_scroll.pack(side="right", fill="y")
        elif self.p_scroll.winfo_manager():
            self.p_scroll.pack_forget()

    # ---- the state ---------------------------------------------------------
    @property
    def dsp(self) -> dict:
        return self.app.state.dsp

    @property
    def chain(self) -> List[dict]:
        return self.dsp.setdefault("chain", [])

    def comp(self, cid: str) -> Optional[dict]:
        return d.component(self.app.components, cid)

    def changed(self, save: bool = True) -> None:
        self.app.dsp_changed(save)
        self._show_status()

    def reload(self) -> None:
        """The components folder read again (the Manager was opened again)."""
        self.app.reload_components()
        self.refresh()

    def refresh(self) -> None:
        self.v_on.set(bool(self.dsp.get("on")))
        self._fill_active()
        self._fill_available()
        self._fill_presets()
        self._show_status()
        problems = self.app.component_problems
        self.problems.configure(text="\n".join(tr("{file}: {why}", file=n, why=tr_text(why)) for n, why in problems))

    def _show_status(self) -> None:
        text = self.app.dsp_summary()
        if self.app.engine.dsp_error:
            text = tr("{value}. {note}", value=text, note=tr_text(d.REFUSED))
        error = bool(self.app.engine.dsp_error)
        if self.app.vst_checking:
            text = tr("{value}. {note}", value=text, note=tr("Checking {file}…",
                                                               file=vsthost.file_name(self.app.vst_checking)))
        elif self.app.vst_note:
            text, error = tr("{value}. {note}", value=text, note=tr_text(self.app.vst_note)), True
        if self.status.cget("text") != text:
            self.status.configure(text=text, fg=self.app.theme.c("error" if error else "text2"))

    def _tick(self) -> None:
        try:
            if self.win.winfo_exists():
                self._show_status()
                self.win.after(STATUS_MS, self._tick)
        except tk.TclError:
            pass

    def say(self, text: str, error: bool = False) -> None:
        self.note.configure(text=text, fg=self.app.theme.c("error" if error else "text2"))

    # ---- Active ---------------------------------------------------------------
    def _entry_name(self, e: dict) -> str:
        c = self.comp(e["id"])
        if c is None:
            return tr("{id} (not installed)", id=e["id"])
        why = d.unavailable(c, self.app.dsp_filters)
        name = comp_text(c, c["name"])
        return tr("{name} (not in this FFmpeg)", name=name) if why else name

    @property
    def slots(self) -> List[vsthost.Slot]:
        return self.app.vst_rack.slots if self.app.vst_loaded else []

    def _vst_name(self, slot: vsthost.Slot) -> str:
        name = vsthost.shown_name(slot.entry)
        if slot.missing:
            return tr_text(vsthost.SHOWN_NOT_FOUND.format(name=name))
        if slot.plugin is None and not slot.waiting:
            return tr_text(vsthost.SHOWN_FAILED.format(name=name))
        return tr("{name} (VST)", name=name)

    def _fill_active(self) -> None:
        tree = self.active
        tree.delete(*tree.get_children())
        for i, e in enumerate(self.chain):
            tree.insert("", "end", iid=f"e{i}", values=(tr("On") if e.get("on", True) else tr("Off"),
                                                        self._entry_name(e)))
        for i, slot in enumerate(self.slots):     # 2.5 (11c): the VST plugins, after the chain
            tree.insert("", "end", iid=f"v{i}", values=(tr("On") if slot.on else tr("Off"), self._vst_name(slot)))
        if self.selected is not None and self.selected >= len(self.chain):
            self.selected = len(self.chain) - 1 if self.chain else None
        if self.vst_sel is not None and self.vst_sel >= len(self.slots):
            self.vst_sel = len(self.slots) - 1 if self.slots else None
        iid = f"e{self.selected}" if self.selected is not None else \
            f"v{self.vst_sel}" if self.vst_sel is not None else None
        if iid is not None:
            tree.selection_set(iid)
            tree.see(iid)
        self._show_params()

    def _select(self, iid: Optional[str]) -> None:
        self.selected = int(iid[1:]) if iid and iid[0] == "e" else None
        self.vst_sel = int(iid[1:]) if iid and iid[0] == "v" else None

    def _active_selected(self) -> None:
        sel = self.active.selection()
        self._select(sel[0] if sel else None)
        self._show_params()

    def _press(self, e) -> None:
        row = self.active.identify_row(e.y)
        self._drag = int(row[1:]) if row else None
        self._drag_vst = bool(row) and row[0] == "v"
        self._dragged = False

    def _motion(self, e) -> None:
        if self._drag is None:
            return
        row = self.active.identify_row(e.y)
        if not row or (row[0] == "v") != self._drag_vst:   # each kind moves among its own
            return
        to = int(row[1:])
        if to != self._drag:
            if self._drag_vst:
                self.app.vst_rack.move(self._drag, to - self._drag)
                self._drag = self.vst_sel = to
            else:
                self.chain.insert(to, self.chain.pop(self._drag))
                self._drag = self.selected = to
            self._dragged = True
            self._fill_active()
            if self._drag_vst:
                self.app.vst_changed(save=False)
            else:
                self.app.dsp_changed(save=False)

    def _release(self, e) -> None:
        if self._dragged:
            if self._drag_vst:
                self.vst_done()
            else:
                self.changed()
        elif self._drag is not None and self.active.identify_column(e.x) == "#1":
            if self._drag_vst:      # a click on the On column switches the entry
                self.toggle_vst(self._drag)
            else:
                self.toggle_entry(self._drag)
        self._drag, self._dragged = None, False

    def toggle_entry(self, i: int) -> None:
        if 0 <= i < len(self.chain):
            self.chain[i]["on"] = not self.chain[i].get("on", True)
            self._select(f"e{i}")
            self._fill_active()
            self.changed()

    def _entry_toggled(self) -> None:
        if self.vst_sel is not None:
            self.set_vst_on(self.vst_sel, bool(self.v_entry_on.get()))
            return
        if self.selected is not None and 0 <= self.selected < len(self.chain):
            self.chain[self.selected]["on"] = bool(self.v_entry_on.get())
            self._fill_active()
            self.changed()

    def move(self, step: int) -> None:
        if self.vst_sel is not None:
            if self.app.vst_rack.move(self.vst_sel, step):
                self.vst_sel += step
                self._fill_active()
                self.vst_done()
            return
        i = self.selected
        if i is None or not 0 <= i + step < len(self.chain):
            return
        self.chain.insert(i + step, self.chain.pop(i))
        self.selected = i + step
        self._fill_active()
        self.changed()

    def remove_entry(self) -> None:
        if self.vst_sel is not None:
            self.remove_vst(self.vst_sel)
            return
        i = self.selected
        if i is None or not 0 <= i < len(self.chain):
            return
        del self.chain[i]
        self.selected = min(i, len(self.chain) - 1) if self.chain else None
        self._fill_active()
        self.changed()

    # ---- 2.5 (11c): the VST plugins in Active ---------------------------------------
    def vst_done(self, save: bool = True) -> None:
        self.app.vst_changed(save)
        self._show_status()

    def toggle_vst(self, i: int) -> None:
        if 0 <= i < len(self.slots):
            self.set_vst_on(i, not self.slots[i].on)

    def set_vst_on(self, i: int, on: bool) -> None:
        if 0 <= i < len(self.slots):
            self.app.vst_rack.set_on(i, on)
            self._select(f"v{i}")
            self._fill_active()
            self.vst_done()

    def remove_vst(self, i: int) -> None:
        if 0 <= i < len(self.slots):
            name = vsthost.shown_name(self.slots[i].entry)
            self.app.vst_rack.remove(i)
            self.vst_sel = min(i, len(self.slots) - 1) if self.slots else None
            self._fill_active()
            self.vst_done()
            self.say(tr("{name} was removed.", name=name))

    def _show_vst_params(self, i: int) -> None:
        t = self.app.theme
        slot = self.slots[i]
        n = len(self.slots)
        self.up_b.set(enabled=i > 0)
        self.down_b.set(enabled=i < n - 1)
        self.remove_b.set(enabled=True)
        self.p_title.configure(text=self._vst_name(slot))
        self.v_entry_on.set(slot.on)
        if not self.entry_on.winfo_manager():
            self.entry_on.pack(side="right", padx=(0, 10))
        params = self.app.vst_rack.params(i)
        self.reset_b.set(enabled=bool(params))
        vendor = slot.entry.get("vendor", "")
        if vendor:
            label(self.params, t, tr("By {author}", author=vendor), "small", fg="text2").pack(anchor="w")
        if slot.error or slot.waiting:
            why = tr("Switch it on to load it.") if slot.waiting else tr_text(slot.error)
            label(self.params, t, why, "small", fg="text2" if slot.waiting else "error", wraplength=WRAP,
                  justify="left").pack(anchor="w")
        elif not params:
            label(self.params, t, tr("This plugin has nothing to set."), "small", fg="text2").pack(anchor="w")
        for k, p in enumerate(params):
            row = frame(self.params, t)
            row.pack(fill="x", pady=3)
            label(row, t, p["name"], "body", fg="text2", width=16, anchor="w").pack(side="left")
            val = label(row, t, vst_value_text(p), "small", fg="text", width=12, anchor="w")
            s = Slider(row, t, 0.0, 1.0, float(p["value"]),
                       command=lambda v, final, k=k: self.set_vst_param(k, v, final), length=170,
                       reset=slot.defaults[k] if k < len(slot.defaults) else None)
            s.pack(side="left", padx=(0, 8))
            val.pack(side="left")
            self.p_rows[f"vst:{k}"] = (s, val)
        self._params_size()

    def set_vst_param(self, k: int, value: float, final: bool) -> None:
        i = self.vst_sel
        if i is None:
            return
        p = self.app.vst_rack.set_param(i, k, value)
        widget, val = self.p_rows.get(f"vst:{k}", (None, None))
        if p is not None and val is not None:
            val.configure(text=vst_value_text(p))
        self.app.vst_changed(save=final)

    def add_vst_plugin(self, path: Optional[str] = None, confirm: bool = True) -> bool:
        """Add VST plugin…: choose the file, answer the question, then the plugin is checked
        in a process of its own and added only when it passed."""
        if self.app.vst_checking:
            return False
        if path is None:
            kinds = {"windows": "*.dll", "macos": "*.vst *.dylib", "linux": "*.so"}[vsthost.app_system()]
            path = filedialog.askopenfilename(parent=self.win, title=tr("Add VST plugin"),
                                              filetypes=[(tr("VST plugin"), kinds), (tr("All files"), "*")])
        if not path:
            return False
        if confirm and not messagebox.askokcancel(
                tr("Add VST plugin"), tr_text(vsthost.QUESTION) + "\n\n" + vsthost.file_name(path),
                icon="warning", parent=self.win):
            return False

        def done(slot: Optional[vsthost.Slot], why: str) -> None:
            if not self.win.winfo_exists():
                return
            if slot is None:
                self.say(tr_text(why), error=True)
            else:
                self.vst_sel, self.selected = len(self.slots) - 1, None
                self.v_on.set(bool(self.dsp.get("on")))
                self.say(tr("{name} was added after the chain.", name=vsthost.shown_name(slot.entry)))
            self._fill_active()
            self._show_status()
            self.add_b.set(enabled=self.selected_component() is not None or self._vst_row_chosen())

        if not self.app.add_vst(path, done):
            return False
        self.say(tr("Checking {file}…", file=vsthost.file_name(path)))
        self._show_status()
        self.add_b.set(enabled=False)
        return True

    def _show_params(self) -> None:
        t = self.app.theme
        for w in self.params.winfo_children():
            w.destroy()
        t.prune()
        self.p_rows = {}
        if self.vst_sel is not None and 0 <= self.vst_sel < len(self.slots):
            self._show_vst_params(self.vst_sel)
            return
        self.vst_sel = None
        i = self.selected
        e = self.chain[i] if i is not None and 0 <= i < len(self.chain) else None
        c = self.comp(e["id"]) if e is not None else None
        for b in (self.up_b, self.down_b, self.remove_b):
            b.set(enabled=e is not None)
        if e is not None:
            self.up_b.set(enabled=i > 0)
            self.down_b.set(enabled=i < len(self.chain) - 1)
        self.reset_b.set(enabled=c is not None and bool(c["params"]))
        if e is None:
            self.p_title.configure(text=tr("Choose a component of the chain to set it."))
            self.entry_on.pack_forget()
            self._params_size()
            return
        self.p_title.configure(text=self._entry_name(e))
        self.v_entry_on.set(bool(e.get("on", True)))
        if not self.entry_on.winfo_manager():
            self.entry_on.pack(side="right", padx=(0, 10))
        if c is None:
            label(self.params, t, tr("This component is not installed: import its file, or remove it from the chain."),
                  "small", fg="text2", wraplength=WRAP, justify="left").pack(anchor="w")
            self._params_size()
            return
        why = d.unavailable(c, self.app.dsp_filters)
        if why:
            label(self.params, t, tr_text(why), "small", fg="error", wraplength=WRAP, justify="left").pack(anchor="w")
        if not c["params"]:
            label(self.params, t, tr("This component has nothing to set."), "small", fg="text2").pack(anchor="w")
        values = d.clean_params(c, e.get("params"))
        for p in c["params"]:
            row = frame(self.params, t)
            row.pack(fill="x", pady=3)
            label(row, t, comp_text(c, p["label"]), "body", fg="text2", width=16).pack(side="left")
            shown = dict(p, _builtin=c.get("builtin"))
            if p["kind"] == "choice":
                names = [comp_text(c, ch["label"]) for ch in p["choices"]]
                var = tk.StringVar(master=self.win)
                box = ttk.Combobox(row, textvariable=var, values=names, state="readonly", style="P.TCombobox",
                                   font=t.f("body"), width=max(10, max(len(n) for n in names) + 2))
                box.pack(side="left")
                cur = next((k for k, ch in enumerate(p["choices"]) if ch["value"] == values[p["key"]]), 0)
                var.set(names[cur])
                box.bind("<<ComboboxSelected>>",
                         lambda ev, p=p, box=box: self.set_param(p, p["choices"][box.current()]["value"], True))
                box.var = var    # (the variable lives as long as its menu)
                self.p_rows[p["key"]] = (box, label(row, t, "", "small", fg="text2"))
            else:
                val = label(row, t, value_shown(shown, values[p["key"]]), "small", fg="text", width=10)
                s = Slider(row, t, p["min"], p["max"], float(values[p["key"]]),
                           command=lambda v, final, p=p: self.set_param(p, v, final), length=170,
                           reset=p["default"], origin=min(max(0.0, p["min"]), p["max"]))
                s.pack(side="left", padx=(0, 8))
                val.pack(side="left")
                self.p_rows[p["key"]] = (s, val)
        self._params_size()

    def set_param(self, p: dict, value, final: bool) -> None:
        i = self.selected
        if i is None or not 0 <= i < len(self.chain):
            return
        e = self.chain[i]
        c = self.comp(e["id"])
        if c is None:
            return
        v = d.clean_value(p, value)
        params = d.clean_params(c, e.get("params"))
        params[p["key"]] = v
        e["params"] = params
        widget, val = self.p_rows.get(p["key"], (None, None))
        if p["kind"] == "number" and val is not None:
            val.configure(text=value_shown(dict(p, _builtin=c.get("builtin")), v))
            if final and isinstance(widget, Slider):
                widget.set(float(v))      # onto its step
        self.changed(save=final)

    def reset_params(self) -> None:
        if self.vst_sel is not None:
            self.app.vst_rack.reset(self.vst_sel)
            self._show_params()
            self.vst_done()
            return
        i = self.selected
        if i is None or not 0 <= i < len(self.chain):
            return
        c = self.comp(self.chain[i]["id"])
        if c is None:
            return
        self.chain[i]["params"] = d.default_params(c)
        self._show_params()
        self.changed()

    def _toggle_on(self) -> None:
        self.dsp["on"] = bool(self.v_on.get())
        self.changed()

    # ---- Available ---------------------------------------------------------------
    def _fill_available(self) -> None:
        tree = self.avail
        keep = tree.selection()
        tree.delete(*tree.get_children())
        tree.insert("", "end", iid="g:builtin", text=tr("Built-in"), open=True)
        tree.insert("", "end", iid="g:installed", text=tr("Installed"), open=True)
        theirs = [c for c in self.app.components if not c["builtin"]]
        for c in self.app.components:
            parent = "g:builtin" if c["builtin"] else "g:installed"
            name = comp_text(c, c["name"])
            tags = ("off",) if d.unavailable(c, self.app.dsp_filters) else ()
            tree.insert(parent, "end", iid="c:" + c["id"], text=name,
                        values=(APP_NAME if c["builtin"] else c["author"],), tags=tags)
        if not theirs:
            tree.insert("g:installed", "end", iid="g:none", text=tr("None yet: import a component file."), tags=("off",))
        tree.insert("", "end", iid="g:vst", text=tr("VST plugins"), open=True)    # 2.5 (11c)
        tree.insert("g:vst", "end", iid="vst:add", text=tr("Add VST plugin…"), values=("",))
        tree.tag_configure("off", foreground=self.app.theme.c("text2"))
        if keep and tree.exists(keep[0]):
            tree.selection_set(keep[0])
            tree.see(keep[0])
        self._available_selected()

    def selected_component(self) -> Optional[dict]:
        sel = self.avail.selection()
        if not sel or not sel[0].startswith("c:"):
            return None
        return self.comp(sel[0][2:])

    def _vst_row_chosen(self) -> bool:
        sel = self.avail.selection()
        return bool(sel) and sel[0] in ("vst:add", "g:vst")

    def _available_selected(self) -> None:
        c = self.selected_component()
        self.add_b.set(enabled=c is not None or (self._vst_row_chosen() and not self.app.vst_checking))
        self.rm_comp_b.set(enabled=c is not None and not c["builtin"])
        if self._vst_row_chosen():
            self.desc.configure(text=tr_text(vsthost.NOTE))
            return
        if c is None:
            self.desc.configure(text=tr("Double-click a component, or choose it and click Add, to put it at the end "
                                        "of the chain."))
            return
        lines = [comp_text(c, c["description"]) if c["description"] else ""]
        if not c["builtin"]:
            lines.append(tr("By {author}", author=c["author"]) if c["author"] else "")
            lines.append(c["homepage"])
            lines.append(tr("File: {file}", file=os.path.basename(c.get("file", ""))))
        why = d.unavailable(c, self.app.dsp_filters)
        if why:
            lines.append(tr_text(why))
        self.desc.configure(text="\n".join(x for x in lines if x))

    def add_selected(self) -> None:
        if self._vst_row_chosen():
            self.add_vst_plugin()
            return
        c = self.selected_component()
        if c is None:
            return
        if len(self.chain) >= d.MAX_CHAIN:
            self.say(tr_text(d.CHAIN_TOO_LONG), error=True)
            return
        self.chain.append(d.new_entry(c))
        self.selected = len(self.chain) - 1
        if not self.dsp.get("on"):
            self.dsp["on"] = True       # adding a component means wanting to hear it
            self.v_on.set(True)
        self._fill_active()
        self.changed()
        self.say(tr("{name} was added to the chain.", name=comp_text(c, c["name"])))

    def import_component(self, path: Optional[str] = None) -> Optional[dict]:
        if path is None:
            path = filedialog.askopenfilename(parent=self.win, title=tr("Import component"),
                                              filetypes=[(tr("Component"), "*.json"), (tr("All files"), "*")])
        if not path:
            return None
        try:
            c = d.import_component(path)
        except d.ComponentError as exc:
            self.say(tr_text(str(exc)), error=True)
            return None
        self.app.reload_components()
        self.refresh()
        iid = "c:" + c["id"]
        if self.avail.exists(iid):
            self.avail.selection_set(iid)
            self.avail.see(iid)
        self.say(tr("{name} was installed.", name=c["name"]))
        return c

    def open_folder(self, opener=None) -> str:
        from . import gui

        folder = d.components_folder()
        try:
            os.makedirs(folder, exist_ok=True)
            (opener or gui.open_with_default_app)(folder)
        except OSError as exc:
            self.say(tr("The components folder {folder} could not be opened: {error}", folder=folder, error=exc),
                     error=True)
        return folder

    def remove_component(self, confirm: bool = True) -> bool:
        c = self.selected_component()
        if c is None or c["builtin"]:
            return False
        if confirm and not messagebox.askyesno(
                tr("Remove component"), tr("Remove the component “{name}”? Its file is deleted from the components "
                                           "folder.", name=c["name"]), parent=self.win):
            return False
        if not d.delete_component(c):
            self.say(tr("The file of {name} could not be deleted.", name=c["name"]), error=True)
            return False
        self.dsp["chain"] = [e for e in self.chain if e["id"] != c["id"]]
        self.app.reload_components()
        self.refresh()
        self.changed()
        self.say(tr("{name} was removed.", name=c["name"]))
        return True

    # ---- chain presets ------------------------------------------------------------
    def _fill_presets(self) -> None:
        names = [p["name"] for p in self.dsp.get("presets", [])]
        self.preset_box.configure(values=names)
        if self.v_preset.get() not in names:
            self.v_preset.set("")

    def load_preset(self, name: str) -> None:
        p = d.preset(self.dsp, name)
        if p is None:
            return
        self.dsp["chain"] = copy.deepcopy(p["chain"])
        self.dsp["on"] = True
        self.selected = 0 if self.chain else None
        self.v_preset.set(name)
        self.refresh()
        self.changed()
        self.say(tr("The chain “{name}” was loaded.", name=name))

    def save_preset(self, name: Optional[str] = None) -> Optional[str]:
        if name is None:
            name = ask_name(self.app, tr("Save DSP chain"), tr("Name of the chain:"), self.v_preset.get(),
                            check=lambda n: d.check_preset_name(self.dsp, n), ok=N_("Save"), parent=self.win)
        if not name:
            return None
        try:
            name = d.save_preset(self.dsp, name, self.chain)
        except d.ComponentError as exc:
            self.say(tr_text(str(exc)), error=True)
            return None
        self.v_preset.set(name)
        self._fill_presets()
        self.app.save_state()
        self.say(tr("The chain was saved as “{name}”.", name=name))
        return name

    def delete_preset(self, confirm: bool = True) -> None:
        name = self.v_preset.get()
        if not name:
            self.say(tr("Choose a chain preset first."), error=True)
            return
        if confirm and not messagebox.askyesno(tr("Delete chain preset"), tr("Delete the chain “{name}”?", name=name),
                                               parent=self.win):
            return
        d.delete_preset(self.dsp, name)
        self.v_preset.set("")
        self._fill_presets()
        self.app.save_state()
        self.say(tr("The chain “{name}” was deleted.", name=name))

    def export_chain(self, path: Optional[str] = None) -> Optional[str]:
        name = self.v_preset.get() or tr("DSP chain")
        if path is None:
            path = filedialog.asksaveasfilename(parent=self.win, title=tr("Export DSP chain"), defaultextension=".json",
                                                initialfile=name + ".json",
                                                filetypes=[(tr("DSP chain"), "*.json"), (tr("All files"), "*")])
        if not path:
            return None
        try:
            d.export_chain(name, self.chain, path)
        except d.ComponentError as exc:
            self.say(tr_text(str(exc)), error=True)
            return None
        self.say(tr("The chain was exported to {file}.", file=os.path.basename(path)))
        return path

    def import_chain(self, path: Optional[str] = None) -> Optional[str]:
        if path is None:
            path = filedialog.askopenfilename(parent=self.win, title=tr("Import DSP chain"),
                                              filetypes=[(tr("DSP chain"), "*.json"), (tr("All files"), "*")])
        if not path:
            return None
        try:
            name, chain, missing = d.import_chain(path, self.app.components)
        except d.ComponentError as exc:
            self.say(tr_text(str(exc)), error=True)
            return None
        name = d.unique_name(name, [p["name"] for p in self.dsp.get("presets", [])], d.MAX_PRESET_NAME)
        try:
            name = d.save_preset(self.dsp, name, chain)
        except d.ComponentError as exc:
            self.say(tr_text(str(exc)), error=True)
            return None
        self.load_preset(name)
        if missing:
            self.say(tr("The chain “{name}” was imported. Not installed, so left out: {ids}.", name=name,
                        ids=", ".join(missing)), error=True)
        else:
            self.say(tr("The chain “{name}” was imported.", name=name))
        return name

    # ---- closing ----------------------------------------------------------------
    def close(self) -> None:
        if self.app.dsp_window is self:
            self.app.dsp_window = None
        self.app.save_state()
        close_window(self.win)


__all__ = ["DspMixin", "DspManager", "DSP_MANAGER", "comp_text", "value_shown", "vst_value_text"]
