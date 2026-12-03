"""Hiding the pointer on Now Playing when the mouse rests (2.6, item 1w of
docs/player-spec.md), as video players do.

On Now Playing, in every layout (the two halves, the cover centred, an instrumental song
or one without lyrics, Lyrics only, Up Next or Details), the pointer is hidden once it has
not moved for `HIDE_AFTER_S` seconds over the window.  Any movement, click, scroll or key
shows it again at once.  It is never hidden while a menu, another window of the app, a
tooltip or a drag is open or a mouse button is held, nor on any other page.

How (Tk): the window and every widget of it that has a cursor of its own get the cursor
"none" (the others take their parent's); showing the pointer gives each of them its own
cursor back, unless the widget changed it meanwhile (a link keeps its hand).  While the
pointer is hidden, every widget of the window has the bind tag `WAKE_TAG` first, so a
key or a click shows it even where a binding ends the event with "break" (Space, the
arrows).  The input is seen through the "all" bind tag, and the 3-second mark through the
player's 100 ms tick (`PlayerApp._tick()` calls `tick()`).  The Rust app's twin is
`rust/crates/gui/src/pointer.rs`."""

import time
import tkinter as tk
from typing import Callable, Dict, List

HIDE_AFTER_S = 3.0           # the rest after which the pointer is hidden
WAKE_TAG = "RealHiResPointerWake"  # the bind tag every widget has first while the pointer is hidden
HELD = 0x1F00                # Button1..Button5 in an event's state

_popups = 0                  # pop-up menus open now (Windows and macOS: tk_popup() waits for them)
_popups_counted = False


def count_popups() -> None:
    """Know when a pop-up menu is open.  On Windows and macOS `tk_popup()` returns only when
    its menu closes, and Tk's timers still run meanwhile, so the calls under way are counted;
    on X11 it returns at once and the menu holds a grab (see `PointerHider.allowed()`).
    Installed once, for every Tk menu."""
    global _popups_counted
    if _popups_counted:
        return
    _popups_counted = True
    popup = tk.Menu.tk_popup

    def counted_popup(self, x, y, entry=""):
        global _popups
        _popups += 1
        try:
            return popup(self, x, y, entry)
        finally:
            _popups -= 1

    tk.Menu.tk_popup = counted_popup


def menu_open() -> bool:
    """A `tk_popup()` menu is open (Windows and macOS)."""
    return _popups > 0


def _widgets(root: tk.Misc):
    """The window's widgets: `root` and its descendants, without other windows and menus."""
    todo = [root]
    while todo:
        w = todo.pop()
        yield w
        for c in w.winfo_children():
            if not isinstance(c, (tk.Toplevel, tk.Menu)):
                todo.append(c)


class PointerHider:
    """The pointer of the player's main window (`PlayerApp.pointer`)."""

    def __init__(self, app, clock: Callable[[], float] = time.monotonic):
        self.app = app
        self.root: tk.Tk = app.root
        self.clock = clock               # tests replace it
        self.last_input = clock()        # the last movement, click, scroll or key
        self.hidden = False
        self.held = False                # a mouse button is held
        self.broken = False              # this Tk has no cursor "none": the pointer always stays
        self.saved: Dict[tk.Misc, str] = {}  # widget -> its own cursor, while "none" replaces it
        self.tagged: List[tk.Misc] = []      # the widgets given WAKE_TAG
        count_popups()
        handlers = (("<Motion>", self._motion), ("<ButtonPress>", self._press),
                    ("<ButtonRelease>", self._release), ("<MouseWheel>", self.input), ("<KeyPress>", self.input))
        for seq, fn in handlers:
            self.root.bind_all(seq, fn, add="+")
            self.root.bind_class(WAKE_TAG, seq, fn)

    # ---- input ----------------------------------------------------------
    def input(self, _e=None) -> None:
        """A movement, click, scroll or key: the pointer shows, and the wait starts again."""
        self.last_input = self.clock()
        if self.hidden:
            self.show()

    def _motion(self, e) -> None:
        if isinstance(e.state, int):  # a button held while moving (a drag)
            self.held = bool(e.state & HELD)
        self.input()

    def _press(self, _e) -> None:
        self.held = True
        self.input()

    def _release(self, _e) -> None:
        self.held = False
        self.input()

    # ---- the wait -------------------------------------------------------
    def tick(self) -> None:
        """Called every 100 ms: hide the pointer at the 3-second mark, show it again when
        that is no longer allowed (another page, a window or menu opened by itself)."""
        if self.hidden:
            if not self.allowed():
                self.show()
            return
        if self.clock() - self.last_input >= HIDE_AFTER_S and not self.broken and self.allowed() \
                and self.over_window():
            self.hide()

    def allowed(self) -> bool:
        """Now Playing is shown and nothing else wants the pointer: no menu, other window or
        tooltip open (a tooltip and the genre drag's copy are windows too), no grab (a menu
        posted on X11, a modal window) and no mouse button held (a drag)."""
        app = self.app
        if app.page_name != "nowplaying" or self.held or menu_open():
            return False
        qc = getattr(app, "qc", None)
        if qc is not None and qc.active:
            return False
        r = self.root
        try:
            if r.tk.splitlist(r.tk.call("grab", "current")):
                return False
            return len(r.tk.splitlist(r.tk.call("wm", "stackorder", r._w))) <= 1  # only the main window
        except tk.TclError:
            return False

    def over_window(self) -> bool:
        """The pointer is over the main window."""
        r = self.root
        try:
            x, y = r.winfo_pointerxy()
            w = str(r.tk.call("winfo", "containing", x, y))
            return bool(w) and str(r.tk.call("winfo", "toplevel", w)) == r._w
        except tk.TclError:
            return False

    # ---- hiding and showing ---------------------------------------------
    def hide(self) -> None:
        if self.hidden:
            return
        saved: Dict[tk.Misc, str] = {}
        tagged: List[tk.Misc] = []
        try:
            for w in _widgets(self.root):
                try:
                    own = str(w.cget("cursor"))
                except tk.TclError:  # (a widget without a cursor of its own)
                    own = ""
                if own or w is self.root:  # the others take their parent's cursor
                    saved[w] = own
                tags = w.bindtags()
                if WAKE_TAG not in tags:
                    w.bindtags((WAKE_TAG,) + tuple(tags))
                    tagged.append(w)
            self.saved, self.tagged, self.hidden = saved, tagged, True
            for w in saved:
                w.configure(cursor="none")
        except tk.TclError:  # a Tk without the cursor "none": the pointer stays
            self.saved, self.tagged, self.hidden, self.broken = saved, tagged, True, True
            self.show()

    def show(self) -> None:
        if not self.hidden:
            return
        self.hidden = False
        for w, own in self.saved.items():
            try:
                if w.winfo_exists() and str(w.cget("cursor")) == "none":  # unless the widget changed it
                    w.configure(cursor=own)
            except tk.TclError:
                pass
        for w in self.tagged:
            try:
                if w.winfo_exists():
                    w.bindtags(tuple(t for t in w.bindtags() if t != WAKE_TAG))
            except tk.TclError:
                pass
        self.saved, self.tagged = {}, []
