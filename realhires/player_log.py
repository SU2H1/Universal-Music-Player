"""Show Log… and Copy Diagnostic Information (2.6, item 12 of docs/player-spec.md),
in Settings under About.

The log itself is `applog.py` (shared with the Rust app, which writes the same files).
`LogWindow` shows it as it grows, like a terminal: the last entries when it opens, then
every half second what either app wrote since (`applog.Follower`), scrolling along while
the view is at the end.  Its level filter (Errors, Warnings, Everything) chooses which
entries are shown, Copy puts the shown entries on the clipboard, and Open Log Folder opens
the folder in the file manager.  Copy Diagnostic Information puts the app's version, the
system, FFmpeg, the sound output and the last errors on the clipboard, for an issue.
One window at a time (`PlayerApp.log_window`).

2.6, 1z: a click on a playback error in the LCD opens the window at that error's entry
(`show_playback_error()`, `LogWindow.show_entry()`): the entry is marked and scrolled into
view.
"""

from __future__ import annotations

import os
import tkinter as tk
import tkinter.font as tkfont
from tkinter import ttk
from typing import TYPE_CHECKING, Callable, List, Optional, Tuple

from . import applog
from .i18n import N_, tr
from .player_pages import frame, label
from .player_theme import PillButton
from .player_windows import _window, close_window

if TYPE_CHECKING:  # pragma: no cover
    from .player_gui import PlayerApp

POLL_MS = 500           # how often the window looks for new entries
COPIED_MS = 1500        # how long a Copy button says "Copied"
FILTER_LABELS = (N_("Errors"), N_("Warnings"), N_("Everything"))  # applog.FILTERS, translated when shown
assert FILTER_LABELS == applog.FILTERS


class LogMixin:
    """The two actions under About (see the module's docstring)."""

    def _init_log(self: "PlayerApp") -> None:
        self.log_window: Optional[LogWindow] = None
        self.folder_opener: Optional[Callable[[str], None]] = None  # how folders are opened (tests record them)

    def show_log(self: "PlayerApp", at: Optional[Tuple[str, str]] = None) -> "LogWindow":
        """Settings → Show Log…: the log window (raised when it is open already).  `at`:
        (time, source) of an entry to mark and scroll to (2.6, 1z)."""
        if self.log_window is not None and self.log_window.alive():
            self.log_window.win.deiconify()
            self.log_window.win.lift()
        else:
            self.log_window = LogWindow(self)
        if at is not None:
            self.log_window.show_entry(*at)
        return self.log_window

    def show_playback_error(self: "PlayerApp") -> "LogWindow":
        """A click on the playback error in the LCD (2.6, 1z): the log at its entry (at
        the end when it was not logged)."""
        entry = getattr(self, "error_entry", "")
        return self.show_log(at=(entry, "playback") if entry else None)

    def diagnostic_text(self: "PlayerApp") -> str:
        return applog.diagnostic_text(self.cfg.output_device)

    def copy_diagnostics(self: "PlayerApp") -> str:
        """Settings → Copy Diagnostic Information: the text on the clipboard."""
        text = self.diagnostic_text()
        self.root.clipboard_clear()
        self.root.clipboard_append(text)
        return text

    def open_log_folder(self: "PlayerApp") -> str:
        """Open Log Folder (made when it does not exist yet); returns the folder."""
        from tkinter import messagebox

        from . import gui

        where = applog.folder()
        try:
            os.makedirs(where, exist_ok=True)
            (self.folder_opener or gui.open_with_default_app)(where)
        except OSError as exc:
            messagebox.showerror(tr("Open Log Folder"), tr("The log folder {folder} could not be opened: {error}",
                                                          folder=where, error=exc), parent=self.root)
        return where


def copied_feedback(button: PillButton, text: str) -> None:
    """The button says "Copied" for a moment, then its own text again."""
    button.set(text=tr("Copied"))

    def back() -> None:
        try:
            if button.winfo_exists():
                button.set(text=text)
        except tk.TclError:
            pass

    button.after(COPIED_MS, back)


class LogWindow:
    """See the module's docstring."""

    def __init__(self, app: "PlayerApp"):
        self.app, t = app, app.theme
        self.follower = applog.Follower()
        self.entries: List[applog.Entry] = []
        self.choice = "Everything"
        self.mark: Optional[Tuple[str, str]] = None   # (time, source) of the entry shown marked (1z)
        self.marked: Optional[int] = None             # its index among the entries shown, None: not there
        self._job: Optional[str] = None
        self.win = _window(app, tr("Log"))
        self.win.protocol("WM_DELETE_WINDOW", self.close)
        self.win.bind("<<Close>>", lambda e: self.close())
        self.win.resizable(True, True)
        self.win.minsize(520, 320)
        box = frame(self.win, t)
        box.pack(fill="both", expand=True, padx=18, pady=14)
        top = frame(box, t)
        top.pack(fill="x")
        from .gui import segmented

        self.filter_var = tk.StringVar(self.win, value=self.choice)
        self.filter = segmented(top, t, self.filter_var, applog.FILTERS, command=self._filter_changed)
        self.filter.pack(side="left")
        self.folder_b = PillButton(top, t, tr("Open Log Folder"), kind="plain", command=app.open_log_folder)
        self.folder_b.pack(side="right")
        self.copy_b = PillButton(top, t, tr("Copy"), kind="plain", command=self.copy)
        self.copy_b.pack(side="right", padx=(0, 8))
        self.note = label(box, t, "", "small", fg="text2", wraplength=640, justify="left")
        self.note.pack(side="bottom", anchor="w", pady=(8, 0))
        body = frame(box, t, bg="sep")
        body.pack(fill="both", expand=True, pady=(10, 0))
        try:
            mono = tkfont.nametofont("TkFixedFont").copy()
        except tk.TclError:
            mono = tkfont.Font(family="Courier")
        mono.configure(size=-12)
        self.font = mono
        self.text = tk.Text(body, wrap="char", font=mono, bd=0, highlightthickness=0, padx=8, pady=6,
                            width=96, height=26, undo=False)
        t.reg(self.text, bg="field", fg="text", insertbackground="text", selectbackground="side_sel")
        sb = ttk.Scrollbar(body, orient="vertical", command=self.text.yview, style="P.Vertical.TScrollbar")
        self.text.configure(yscrollcommand=sb.set)
        sb.pack(side="right", fill="y", padx=(1, 1), pady=1)
        self.text.pack(side="left", fill="both", expand=True, padx=(1, 0), pady=1)
        self._colours()
        t.on_change(self._colours, self.win)
        # read-only, but the text can be chosen and copied with the keys
        self.text.bind("<Key>", self._key)
        self.entries = self.follower.start()
        self._fill()
        self._job = self.win.after(POLL_MS, self._poll)

    # ---- drawing ------------------------------------------------------------
    def _colours(self) -> None:
        t = self.app.theme
        self.text.tag_configure("ERROR", foreground=t.c("verdict_error"))
        self.text.tag_configure("WARNING", foreground=t.c("verdict_suspicious"))
        self.text.tag_configure("time", foreground=t.c("text2"))
        self.text.tag_configure("mark", background=t.c("selection"))
        self.text.tag_lower("mark")

    def _key(self, e) -> Optional[str]:
        if (e.state & 0x4 or e.state & 0x8) and e.keysym.lower() in ("c", "a"):
            return None  # copy and select all
        if e.keysym in ("Up", "Down", "Left", "Right", "Prior", "Next", "Home", "End", "Escape", "Tab"):
            return None
        return "break"

    def shown(self) -> List[applog.Entry]:
        return applog.shown(self.entries, self.choice)

    def _insert(self, entries: List[applog.Entry]) -> None:
        for e in entries:
            text = e.text()
            self.text.insert("end", text[:23], ("time",))
            self.text.insert("end", text[23:] + "\n", (e.level,))

    def _fill(self) -> None:
        self.text.delete("1.0", "end")
        shown = self.shown()
        self._insert(shown)
        self.marked = applog.find_entry(shown, *self.mark) if self.mark is not None else None
        if self.marked is None:
            self.text.see("end")
        else:  # 1z: the entry a playback error links to, marked, its first line in view
            first = 1 + sum(e.text().count("\n") + 1 for e in shown[:self.marked])
            last = first + shown[self.marked].text().count("\n") + 1
            self.text.tag_add("mark", f"{first}.0", f"{last}.0")
            self.text.see(f"{last}.0")
            self.text.see(f"{first}.0")
        self._note(len(shown))

    def show_entry(self, time: str, source: str) -> Optional[int]:
        """Mark the entry written at `time` by `source` and scroll to it (2.6, 1z); returns
        its index among the entries shown (None when it is not among them)."""
        self.mark = (time, source)
        try:
            self.poll()   # (it may have been written since the last look)
        except tk.TclError:
            pass
        self._fill()
        return self.marked

    def _note(self, count: int) -> None:
        if not self.entries:
            text = tr("Nothing has been written to the log yet. It is kept in {folder}.", folder=self.follower.folder())
        else:
            text = tr("{shown} of the last {total} entries are shown. The log is kept in {folder} for {days} days.",
                      shown=f"{count:,}", total=f"{len(self.entries):,}", folder=self.follower.folder(),
                      days=applog.KEEP_DAYS)
        self.note.configure(text=text)

    # ---- actions ------------------------------------------------------------
    def _filter_changed(self) -> None:
        self.choice = self.filter_var.get()
        self._fill()

    def set_filter(self, choice: str) -> None:
        self.filter_var.set(choice)
        self._filter_changed()

    def copy(self) -> str:
        """Copy: the entries shown, as the log holds them."""
        text = applog.entries_text(self.shown())
        self.win.clipboard_clear()
        self.win.clipboard_append(text)
        copied_feedback(self.copy_b, tr("Copy"))
        return text

    def poll(self) -> int:
        """Show what was written since; returns how many entries came."""
        new = self.follower.poll()
        if not new:
            return 0
        at_end = self.text.yview()[1] >= 0.999
        self.entries = (self.entries + new)[-applog.MAX_SHOWN:]
        shown = applog.shown(new, self.choice)
        if len(self.entries) >= applog.MAX_SHOWN:
            self._fill()  # (the oldest went)
        else:
            self._insert(shown)
            if at_end:
                self.text.see("end")
            self._note(len(self.shown()))
        return len(new)

    def _poll(self) -> None:
        self._job = None
        if not self.alive():
            return
        try:
            self.poll()
        except tk.TclError:
            return
        self._job = self.win.after(POLL_MS, self._poll)

    def alive(self) -> bool:
        try:
            return bool(self.win.winfo_exists())
        except tk.TclError:
            return False

    def close(self) -> None:
        if self._job is not None:
            try:
                self.win.after_cancel(self._job)
            except tk.TclError:
                pass
            self._job = None
        if self.app.log_window is self:
            self.app.log_window = None
        close_window(self.win)


__all__ = ["LogMixin", "LogWindow", "copied_feedback", "FILTER_LABELS", "POLL_MS"]
