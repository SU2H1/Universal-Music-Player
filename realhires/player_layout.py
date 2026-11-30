"""A layout of your own in the Tk player (2.5, docs/player-spec.md item 11e).

* `LayoutMixin` (a base of `PlayerApp`): the layout of `player.json`
  (`PlayerState.layout`, see realhires/layout.py) applied to the running window at once:
  the sidebar on the left or the right and its width (its edge can be dragged), the
  playback bar at the top or the bottom, the sidebar's and the Library page's entries,
  Now Playing's cover on the left or the right, comfortable or compact rows in song
  lists, and the page the app starts on (`open_start_page()`; the page open last is
  kept as `PlayerState.last_page`).  Reset, export and import.
* `layout_section()`: Settings → Appearance → Layout.
* `LayoutWindow`: Customize Layout (Settings, or a right-click on the sidebar), one at a
  time: the choices, and the sidebar's and the Library page's entries as lists with a box
  per entry (shown or hidden), dragged or moved with Up and Down.
"""

from __future__ import annotations

import os
import tkinter as tk
from tkinter import filedialog, ttk
from typing import TYPE_CHECKING, Callable, Dict, List, Optional, Tuple

from . import APP_NAME
from . import layout as layout_mod
from .i18n import N_, tr, tr_text
from .player_pages import frame, label, text_width
from .player_theme import PillButton, draw_icon, fit_text, round_rect
from .player_widgets import bind_wheel, show_scrollbar
from .player_windows import _window, close_window

if TYPE_CHECKING:  # pragma: no cover
    from .player_gui import PlayerApp

ROW_COMFORTABLE = 32  # the rows of song lists, in pixels
ROW_COMPACT = 24
GRIP = 5  # the width of the sidebar's edge that can be dragged

# the Tk icons of the fixed entries (the sidebar's own)
ICONS = {"library": "library", "songs": "note", "folders": "folder", "albums": "album", "artists": "artist",
         "album_artists": "mic", "genres": "genre", "years": "calendar", "composers": "piano", "moods": "mood",
         "playlists": "playlist", "foryou": "sparkle", "liked": "heart", "disliked": "thumbs_down",
         "new_playlist": "plus", "new_tab": "plus", "played": "history", "recent": "clock", "stats": "stats",
         "quality": "check", "settings": "gear"}

# the choices of the Layout section and the window: (layout key, label, {value: label})
CHOICES = [("sidebar_side", N_("Sidebar"), layout_mod.SIDE_LABELS),
           ("bar", N_("Playback bar"), layout_mod.BAR_LABELS),
           ("cover", N_("Now Playing cover"), layout_mod.COVER_LABELS),
           ("rows", N_("Song lists"), layout_mod.ROW_LABELS)]
HINT = N_("Drag an entry to move it, or use Up and Down; click its box to show or hide it. "
          "Library and Settings always stay in the sidebar.")


class LayoutMixin:
    """The layout of the window (see the module's docstring)."""

    # ---- what there is ---------------------------------------------------------
    def _init_layout(self: "PlayerApp") -> None:
        self.layout_window: Optional[LayoutWindow] = None
        self.layout_message = ""  # what the last export or import said (Settings and the window show it)
        self._grip_from: Optional[Tuple[int, int]] = None  # a drag of the sidebar's edge: (pointer x, width)

    def sidebar_available(self: "PlayerApp") -> List[str]:
        return layout_mod.sidebar_entries([p["id"] for p in self.state.playlists], [t["name"] for t in self.tabs])

    def library_available(self: "PlayerApp") -> List[str]:
        return layout_mod.library_entries([t["name"] for t in self.tabs])

    def row_height(self: "PlayerApp") -> int:
        """The rows of song lists: comfortable or compact (Settings → Appearance → Layout)."""
        return ROW_COMPACT if self.state.layout["rows"] == "compact" else ROW_COMFORTABLE

    def cover_right(self: "PlayerApp") -> bool:
        return self.state.layout["cover"] == "right"

    def entry_label(self: "PlayerApp", key: str) -> str:
        """An entry's name as the lists show it (a playlist's or a tab's own name)."""
        if key.startswith(layout_mod.PLAYLIST_PREFIX):
            p = self.state.playlist(key[len(layout_mod.PLAYLIST_PREFIX):])
            return p["name"] if p else key
        if key.startswith(layout_mod.TAB_PREFIX):
            return key[len(layout_mod.TAB_PREFIX):]
        return tr(layout_mod.entry_name(key)) if layout_mod.entry_name(key) else key

    def entry_icon(self: "PlayerApp", key: str) -> str:
        if key.startswith(layout_mod.PLAYLIST_PREFIX):
            return "playlist"
        if key.startswith(layout_mod.TAB_PREFIX):
            return "filter"
        return ICONS.get(key, "")

    def open_entry(self: "PlayerApp", key: str) -> None:
        if key.startswith(layout_mod.PLAYLIST_PREFIX):
            self.open_playlist(key[len(layout_mod.PLAYLIST_PREFIX):])
        elif key.startswith(layout_mod.TAB_PREFIX):
            self.open_tab(key[len(layout_mod.TAB_PREFIX):])
        elif key in self.factories or key == "quality":
            self.show_page(key)

    # ---- the start page and the page open last ------------------------------------
    def start_page_key(self: "PlayerApp") -> str:
        return layout_mod.start_page(self.state.layout, self.state.last_page, self.sidebar_available())

    def open_start_page(self: "PlayerApp") -> None:
        key = self.start_page_key()
        if key == "library":
            self.show_page("library")
        else:
            self.open_entry(key)
            if not self.page_name:
                self.show_page("library")

    def page_entry(self: "PlayerApp", name: str) -> str:
        """The entry a page belongs to, as it is kept as the page open last ("" for Settings,
        Now Playing and Search, which are never started on)."""
        p = self.pages.get(name)
        if name == "playlist":
            pid = getattr(p, "pid", "")
            return f"{layout_mod.PLAYLIST_PREFIX}{pid}" if pid else ""
        if name == "tab":
            tab = getattr(p, "name", "")
            return f"{layout_mod.TAB_PREFIX}{tab}" if tab else ""
        if name == "group":
            return getattr(p, "kind", "") or ""
        key = {"album": "albums", "mood": "moods", "foryou_mix": "foryou", "stats_details": "stats",
               "most_played": "stats", "place": "stats"}.get(name, name)
        return key if layout_mod.page_key(key) else ""

    def remember_page(self: "PlayerApp", name: str) -> None:
        key = self.page_entry(name)
        if key:
            self.state.last_page = key

    # ---- changes -----------------------------------------------------------------------
    def set_layout(self: "PlayerApp", new: dict) -> None:
        """A new layout, applied to the window at once and saved."""
        old = self.state.layout
        new = layout_mod.clean_layout(new)
        if new == old:
            return
        self.state.layout = new
        self.save_state()
        self.apply_layout(old)

    def change_layout(self: "PlayerApp", name: str, value) -> None:
        self.set_layout(layout_mod.set_value(self.state.layout, name, value))

    def apply_layout(self: "PlayerApp", old: Optional[dict] = None) -> None:
        new = self.state.layout
        changed = (lambda k: True) if old is None else (lambda k: old.get(k) != new.get(k))
        if changed("sidebar_side") or changed("sidebar_width"):
            self.place_sidebar()
        if changed("bar"):
            self.place_bar()
        if changed("sidebar_order") or changed("sidebar_hidden"):
            self.sidebar.layout_changed()
        if changed("library_order") or changed("library_hidden"):
            page = self.pages.get("library")
            if page is not None:
                page.area.redraw()
        if changed("rows"):
            h = self.row_height()
            for table in getattr(self, "song_tables", []):
                try:
                    if table.winfo_exists():
                        table.set_row_height(h)
                except tk.TclError:
                    pass
        if changed("cover"):
            page = self.pages.get("nowplaying")
            if page is not None:
                page.tab_changed()
        if self.layout_window is not None:
            self.layout_window.refresh()
        page = self.pages.get("settings")
        if page is not None and getattr(page, "layout_box", None) is not None:
            page.layout_box.refresh()

    def place_sidebar(self: "PlayerApp") -> None:
        """The sidebar on its side at its width (packed again: the main area keeps its pages)."""
        right = self.state.layout["sidebar_side"] == "right"
        self.sidebar.set_width(self.state.layout["sidebar_width"])
        for w in (self.sidebar, self.sidebar_grip, self.sidebar_sep, self.main):
            w.pack_forget()
        side = "right" if right else "left"
        self.sidebar.pack(side=side, fill="y")
        self.sidebar_grip.pack(side=side, fill="y")
        self.sidebar_sep.pack(side=side, fill="y")
        self.main.pack(side=side, fill="both", expand=True)

    def place_bar(self: "PlayerApp") -> None:
        """The playback bar at the top or the bottom of the main area."""
        bottom = self.state.layout["bar"] == "bottom"
        for w in (self.bar, self.bar_sep, self.body):
            w.pack_forget()
        side = "bottom" if bottom else "top"
        self.bar.pack(side=side, fill="x")
        self.bar_sep.pack(side=side, fill="x")
        self.body.pack(side=side, fill="both", expand=True)

    def make_sidebar_grip(self: "PlayerApp") -> tk.Frame:
        """The sidebar's edge, which can be dragged to make it wider or narrower (kept)."""
        g = tk.Frame(self.root, width=GRIP, bd=0, highlightthickness=0, cursor="sb_h_double_arrow")
        self.theme.reg(g, bg="sidebar")
        g.bind("<ButtonPress-1>", self._grip_press)
        g.bind("<B1-Motion>", self._grip_motion)
        g.bind("<ButtonRelease-1>", self._grip_release)
        return g

    def _grip_width(self: "PlayerApp", x_root: int) -> int:
        x0, w0 = self._grip_from or (x_root, self.state.layout["sidebar_width"])
        d = x_root - x0
        if self.state.layout["sidebar_side"] == "right":
            d = -d
        return layout_mod.clean_width(w0 + d)

    def _grip_press(self: "PlayerApp", e) -> None:
        self._grip_from = (e.x_root, self.state.layout["sidebar_width"])

    def _grip_motion(self: "PlayerApp", e) -> None:
        if self._grip_from is not None:
            self.sidebar.set_width(self._grip_width(e.x_root))

    def _grip_release(self: "PlayerApp", e) -> None:
        if self._grip_from is not None:
            width = self._grip_width(e.x_root)
            self._grip_from = None
            self.change_layout("sidebar_width", width)

    def layout_tab_renamed(self: "PlayerApp", old: str, new: str) -> None:
        """A tab was renamed: its place in the lists, whether it is shown, the start page
        and the page open last follow it."""
        lay = layout_mod.rename_tab(self.state.layout, old, new)
        last = self.state.last_page
        if last == layout_mod.TAB_PREFIX + old and old != new:
            self.state.last_page = layout_mod.TAB_PREFIX + new
        if lay != self.state.layout or last != self.state.last_page:
            self.state.layout = lay
            self.save_state()

    # ---- Reset, Export, Import ------------------------------------------------------
    def reset_layout(self: "PlayerApp") -> None:
        self.layout_message = tr("The layout is the default one again.")
        if layout_mod.is_default(self.state.layout):
            self.apply_layout(self.state.layout)
            return
        self.set_layout(layout_mod.default_layout())

    def export_layout_file(self: "PlayerApp", path: Optional[str] = None) -> Optional[str]:
        if path is None:
            path = filedialog.asksaveasfilename(parent=self.root, title=tr("Export the layout"),
                                                initialfile=tr("Layout") + ".json", defaultextension=".json",
                                                filetypes=[(tr("{app} layout", app=APP_NAME), "*.json")])
        if not path:
            return None
        try:
            layout_mod.export_layout(self.state.layout, path)
        except layout_mod.LayoutError as exc:
            self._layout_said(tr_text(str(exc)))
            return None
        self._layout_said(tr("The layout was exported to {file}.", file=os.path.basename(path)))
        return path

    def import_layout_file(self: "PlayerApp", path: Optional[str] = None) -> Optional[dict]:
        """A layout file's layout, applied at once (entries this library does not have are
        left as they are; the library's own come after the known ones)."""
        if path is None:
            path = filedialog.askopenfilename(parent=self.root, title=tr("Import a layout"),
                                              filetypes=[(tr("{app} layout", app=APP_NAME), "*.json"),
                                                         (tr("All files"), "*")])
        if not path:
            return None
        try:
            new = layout_mod.import_layout(path)
        except layout_mod.LayoutError as exc:
            self._layout_said(tr_text(str(exc)))
            return None
        self.layout_message = tr("The layout of {file} is used now.", file=os.path.basename(path))
        if new == self.state.layout:
            self.apply_layout(new)
        else:
            self.set_layout(new)
        return new

    def layout_sidebar_redrawn(self: "PlayerApp") -> None:
        """The sidebar was drawn again: an open Customize Layout window follows new, renamed
        and deleted playlists and tabs."""
        w = self.layout_window
        if w is None:
            return
        seen = (self.sidebar_available(), [p["name"] for p in self.state.playlists])
        if seen != w.seen:
            w.refresh()

    def _layout_said(self: "PlayerApp", text: str) -> None:
        self.layout_message = text
        if self.layout_window is not None:
            self.layout_window.refresh()
        page = self.pages.get("settings")
        if page is not None and getattr(page, "layout_box", None) is not None:
            page.layout_box.refresh()

    # ---- the window and the sidebar's menu ----------------------------------------------
    def customize_layout(self: "PlayerApp") -> "LayoutWindow":
        """Customize Layout (Settings → Appearance → Layout, a right-click on the sidebar); one at a time."""
        w = self.layout_window
        if w is not None and w.win.winfo_exists():
            w.win.deiconify()
            w.win.lift()
            w.refresh()
            return w
        self.layout_window = LayoutWindow(self)
        return self.layout_window

    def add_layout_menu(self: "PlayerApp", menu: tk.Menu, separator: bool = True) -> tk.Menu:
        if separator:
            menu.add_separator()
        menu.add_command(label=tr("Customize Layout…"), command=self.customize_layout)
        return menu

    def sidebar_menu(self: "PlayerApp", key: Optional[str]) -> tk.Menu:
        """A right-click on the sidebar: a playlist's or a tab's menu with Customize Layout…
        at its end, else Customize Layout… alone."""
        if key and key.startswith(layout_mod.PLAYLIST_PREFIX):
            return self.add_layout_menu(self.playlist_menu(key[len(layout_mod.PLAYLIST_PREFIX):]))
        if key and key.startswith(layout_mod.TAB_PREFIX):
            return self.add_layout_menu(self.tab_menu(key[len(layout_mod.TAB_PREFIX):]))
        m = tk.Menu(self.root, tearoff=False)
        self.theme_menu(m)
        return self.add_layout_menu(m, separator=False)


# ------------------------------------------------------------------- the choices ---
class LayoutChoices(tk.Frame):
    """The choices (sidebar, playback bar, Now Playing's cover, song lists, start page) as
    menus, `columns` per row; the Settings section (one, so that they fit beside the
    settings' list at 1024 pixels) and the window (two) both show them."""

    def __init__(self, master, app: "PlayerApp", bg: str = "bg", columns: int = 2):
        super().__init__(master, bd=0, highlightthickness=0)
        self.app, t = app, app.theme
        t.reg(self, bg=bg)
        self.vars: Dict[str, tk.StringVar] = {}  # kept alive: Tk forgets a variable Python no longer holds
        self.boxes: Dict[str, ttk.Combobox] = {}
        self.values: Dict[str, List] = {}
        rows = [(k, tr(text), [(v, tr(lab)) for v, lab in labels.items()]) for k, text, labels in CHOICES]
        for i, (key, text, choices) in enumerate(rows + [("start", tr("Start page"), [])]):
            r, col = divmod(i, columns)
            label(self, t, text, "body", fg="text2", bg=bg).grid(row=r, column=2 * col, sticky="w",
                                                                  padx=(0 if col == 0 else 24, 8), pady=4)
            var = tk.StringVar(master=self)
            self.vars[key] = var
            cb = ttk.Combobox(self, textvariable=var, state="readonly", style="P.TCombobox", font=t.f("body"),
                              width=18)
            cb.grid(row=r, column=2 * col + 1, sticky="w", pady=4)
            cb.bind("<<ComboboxSelected>>", lambda e, key=key: self._chosen(key))
            if key == "start":
                cb.configure(postcommand=self._fill_start)
            else:
                self.values[key] = [v for v, _ in choices]
                shown = [lab for _, lab in choices]
                cb.configure(values=shown, width=max(14, max(text_width(s) for s in shown) + 2))
            self.boxes[key] = cb
        self.refresh()

    def _fill_start(self) -> None:
        keys = layout_mod.start_choices(self.app.sidebar_available())
        names = [tr("Library") if k == "library" else tr(layout_mod.START_LAST_LABEL) if k == "last"
                 else self.app.entry_label(k) for k in keys]
        self.values["start"] = keys
        self.boxes["start"].configure(values=names, width=max(18, min(30, max(text_width(n) for n in names) + 2)))

    def _chosen(self, key: str) -> None:
        i = self.boxes[key].current()
        if 0 <= i < len(self.values.get(key, [])):
            self.app.change_layout(key, self.values[key][i])

    def refresh(self) -> None:
        lay = self.app.state.layout
        self._fill_start()
        for key, cb in self.boxes.items():
            vals = self.values.get(key, [])
            if lay[key] in vals:
                cb.current(vals.index(lay[key]))


class LayoutSection(tk.Frame):
    """Settings → Appearance → Layout: the choices, the width, Customize Layout…, Reset
    layout, Export layout… and Import layout…."""

    def __init__(self, master, app: "PlayerApp", wraplength: int = 600):
        super().__init__(master, bd=0, highlightthickness=0)
        self.app, t = app, app.theme
        t.reg(self, bg="bg")
        label(self, t, tr("Layout"), "body_b").pack(anchor="w", pady=(0, 4))
        label(self, t, tr("Where the sidebar, the playback bar and Now Playing's cover are, how tall the rows of "
                          "song lists are, which entries the sidebar and the Library page show, and the page the "
                          "app starts on."), "small", fg="text2", wraplength=wraplength,
              justify="left").pack(anchor="w", pady=(0, 6))
        self.choices = LayoutChoices(self, app, columns=1)
        self.choices.pack(anchor="w")
        self.width_l = label(self, t, "", "small", fg="text2", wraplength=wraplength, justify="left")
        self.width_l.pack(anchor="w", pady=(4, 0))
        row = frame(self, t)
        row.pack(anchor="w", pady=(10, 0))
        buttons = [(tr("Customize Layout…"), app.customize_layout), (tr("Reset layout"), app.reset_layout),
                   (tr("Export layout…"), app.export_layout_file), (tr("Import layout…"), app.import_layout_file)]
        for i, (text, cmd) in enumerate(buttons):  # two per row, so they never run off the page
            PillButton(row, t, text, kind="accent" if i == 0 else "plain", command=cmd).grid(
                row=i // 2, column=i % 2, sticky="w", padx=(0, 10), pady=(0, 8))
        self.note = label(self, t, "", "small", fg="accent", wraplength=wraplength, justify="left")
        self.note.pack(anchor="w")
        self.refresh()

    def refresh(self) -> None:
        if not self.winfo_exists():
            return
        self.choices.refresh()
        self.width_l.configure(text=tr("The sidebar is {n} pixels wide; drag its edge to change it.",
                                       n=self.app.state.layout["sidebar_width"]))
        self.note.configure(text=self.app.layout_message)


def layout_section(page, parent) -> LayoutSection:
    """The Layout section of Settings → Appearance (`page` is the Settings page)."""
    box = LayoutSection(parent, page.app, wraplength=page.HELP_WIDTH)
    box.pack(anchor="w", fill="x", pady=(16, 4))
    page.layout_box = box
    return box


# -------------------------------------------------------------------- the lists ---
class EntryList(tk.Frame):
    """The entries of the sidebar or the Library page: a box (shown or hidden), the icon and
    the name per row; a click selects a row, a click on its box shows or hides it, and a
    drag moves it (a line in the accent colour shows where it goes)."""

    ROW = 28
    BOX = 16
    DRAG_START = 5

    def __init__(self, master, app: "PlayerApp", part: str):
        super().__init__(master, bd=0, highlightthickness=0)
        self.app, self.part, t = app, part, app.theme
        t.reg(self, bg="bg")
        self.c = tk.Canvas(self, highlightthickness=1, bd=0, height=200, width=260)
        t.reg(self.c, bg="lcd", highlightbackground="sep", highlightcolor="sep")
        self.sb = ttk.Scrollbar(self, orient="vertical", command=self.c.yview, style="P.Vertical.TScrollbar")
        self.c.configure(yscrollcommand=lambda a, b: (self.sb.set(a, b), show_scrollbar(
            self.sb, float(a) > 0.0 or float(b) < 1.0)))
        self.sb.pack(side="right", fill="y")
        self.c.pack(side="left", fill="both", expand=True)
        self.rows: List[Tuple[str, bool]] = []
        self.selected: Optional[str] = None
        self._press: Optional[Tuple[int, float]] = None  # (row, y) of a press that may become a drag
        self.drag_from: Optional[int] = None
        self.drop_at: Optional[int] = None
        self._fit: dict = {}
        self.c.bind("<Configure>", lambda e: self.redraw())
        self.c.bind("<ButtonPress-1>", self._down)
        self.c.bind("<B1-Motion>", self._move)
        self.c.bind("<ButtonRelease-1>", self._up)
        bind_wheel(self.c, lambda n: self.c.yview_scroll(n, "units"))
        t.on_change(self.redraw, self)

    def available(self) -> List[str]:
        return self.app.sidebar_available() if self.part == "sidebar" else self.app.library_available()

    def refresh(self) -> None:
        lay = self.app.state.layout
        self.rows = layout_mod.rows(lay, self.part, self.available())
        if self.part == "sidebar":  # Quality Check and Settings, at the bottom (they are not moved)
            foot = layout_mod.shown_foot(lay)
            self.rows += [(k, k in foot) for k, _ in layout_mod.FOOT]
        if self.selected not in [k for k, _ in self.rows]:
            self.selected = None
        self.redraw()

    def movable(self) -> List[str]:
        """The rows that can be moved (not the sidebar's bottom ones)."""
        return [k for k, _ in self.rows if k not in dict(layout_mod.FOOT)]

    def keys(self) -> List[str]:
        return [k for k, _ in self.rows]

    def row_text(self, key: str) -> str:
        if layout_mod.is_heading(key):
            return tr("Heading: {name}", name=tr(layout_mod.entry_name(key)))
        if self.part == "sidebar" and key in dict(layout_mod.FOOT):
            return tr("{name} (at the bottom)", name=self.app.entry_label(key))
        return self.app.entry_label(key)

    def box_of(self, i: int) -> Tuple[int, int, int, int]:
        """Where row i's box is (canvas coordinates)."""
        y = i * self.ROW + (self.ROW - self.BOX) // 2
        return 10, y, 10 + self.BOX, y + self.BOX

    def row_y(self, i: int) -> float:
        """The middle of row i on the screen (canvas coordinates as shown)."""
        return i * self.ROW + self.ROW / 2 - self.c.canvasy(0)

    def redraw(self) -> None:
        t, c = self.app.theme, self.c
        c.delete("all")
        W = c.winfo_width()
        if W <= 1:
            return
        for i, (key, on) in enumerate(self.rows):
            y = i * self.ROW
            if key == self.selected:
                round_rect(c, 3, y + 1, W - 3, y + self.ROW - 1, 6, fill=t.c("side_sel"), outline="")
            fixed = key in layout_mod.ALWAYS
            x0, y0, x1, y1 = self.box_of(i)
            if on:
                round_rect(c, x0, y0, x1, y1, 4, fill=t.c("disabled" if fixed else "accent"), outline="",
                           tags=("box", f"box:{key}"))
                c.create_line(x0 + 4, y0 + 8, x0 + 7, y0 + 11, x0 + 12, y0 + 5, fill=t.c("on_accent"), width=2,
                              capstyle="round", joinstyle="round")
            else:
                round_rect(c, x0, y0, x1, y1, 4, fill=t.c("bg"), outline=t.c("text2"), tags=("box", f"box:{key}"))
            text = self.row_text(key)
            if layout_mod.is_heading(key):
                c.create_text(36, y + self.ROW / 2, text=fit_text(t.f("side_head"), text, W - 44, self._fit),
                              anchor="w", fill=t.c("text2"), font=t.f("side_head"), tags=("name", f"name:{key}"))
            else:
                icon = self.app.entry_icon(key)
                if icon:
                    draw_icon(c, icon, 46, y + self.ROW / 2, 14, t.c("accent") if on else t.c("text2"),
                              filled=icon == "heart")
                c.create_text(62, y + self.ROW / 2, text=fit_text(t.f("side"), text, W - 70, self._fit), anchor="w",
                              fill=t.c("text") if on else t.c("text2"), font=t.f("side"), tags=("name", f"name:{key}"))
            if self.part == "sidebar" and key == layout_mod.FOOT[0][0]:  # the line above the bottom rows
                c.create_line(8, y, W - 8, y, fill=t.c("sep"))
        if self.drop_at is not None:
            y = self.drop_at * self.ROW
            c.create_line(8, y, W - 8, y, fill=t.c("accent"), width=2, tags=("drop",))
        c.configure(scrollregion=(0, 0, W, max(len(self.rows) * self.ROW, c.winfo_height())),
                    yscrollincrement=self.ROW)

    def _index(self, y: float) -> int:
        return int(self.c.canvasy(y) // self.ROW)

    def _down(self, e) -> None:
        i = self._index(e.y)
        self._press = None
        if not 0 <= i < len(self.rows):
            return
        key, on = self.rows[i]
        x0, _, x1, _ = self.box_of(i)
        if x0 - 4 <= e.x <= x1 + 4:  # the box: shown or hidden
            if key not in layout_mod.ALWAYS:
                self.app.set_layout(layout_mod.set_shown(self.app.state.layout, self.part, key, not on))
            return
        self.selected = key
        self._press = (i, self.c.canvasy(e.y)) if key in self.movable() else None
        self.redraw()
        if self.app.layout_window is not None:
            self.app.layout_window.update_buttons()

    def _move(self, e) -> None:
        if self._press is None:
            return
        y = self.c.canvasy(e.y)
        if self.drag_from is None and abs(y - self._press[1]) < self.DRAG_START:
            return
        self.drag_from = self._press[0]
        self.drop_at = min(max(int(round(y / self.ROW)), 0), len(self.movable()))
        H = self.c.winfo_height()
        if e.y < 10:
            self.c.yview_scroll(-1, "units")
        elif e.y > H - 10:
            self.c.yview_scroll(1, "units")
        self.redraw()

    def _up(self, e) -> None:
        src, gap = self.drag_from, self.drop_at
        self._press, self.drag_from, self.drop_at = None, None, None
        if src is None or gap is None:
            return
        dst = gap - 1 if gap > src else gap
        if dst != src:
            self.drop(self.rows[src][0], dst)
        else:
            self.redraw()

    def drop(self, key: str, index: int) -> None:
        """The entry dragged to the place `index` (its index after the move)."""
        self.selected = key
        self.app.set_layout(layout_mod.move_to(self.app.state.layout, self.part, self.available(), key, index))

    def step(self, delta: int) -> None:
        """Up (-1) or Down (+1) for the selected entry."""
        if self.selected is None or self.selected not in self.movable():
            return
        self.app.set_layout(layout_mod.move(self.app.state.layout, self.part, self.available(), self.selected,
                                            delta))
        keys = self.keys()
        if self.selected in keys:  # keep it in view
            i = keys.index(self.selected)
            top, bottom = self.c.canvasy(0), self.c.canvasy(self.c.winfo_height())
            if i * self.ROW < top or (i + 1) * self.ROW > bottom:
                self.c.yview_moveto(max(0.0, (i - 2) * self.ROW / max(1, len(keys) * self.ROW)))
                self.redraw()


class LayoutWindow:
    """Customize Layout (see the module's docstring)."""

    def __init__(self, app: "PlayerApp"):
        self.app, t = app, app.theme
        self.win = _window(app, tr("Customize Layout"))
        self.win.protocol("WM_DELETE_WINDOW", self.close)
        self.win.bind("<<Close>>", lambda e: self.close())
        box = frame(self.win, t)
        box.pack(fill="both", expand=True, padx=20, pady=14)
        # the bottom first, so that a small screen shortens the lists and never hides it
        bottom = frame(box, t)
        bottom.pack(side="bottom", fill="x", pady=(10, 0))
        PillButton(bottom, t, tr("Done"), command=self.close).pack(side="right")
        self.buttons = []
        for text, cmd in ((tr("Reset layout"), app.reset_layout), (tr("Export layout…"), app.export_layout_file),
                          (tr("Import layout…"), app.import_layout_file)):
            b = PillButton(bottom, t, text, kind="plain", command=cmd)
            b.pack(side="left", padx=(0, 8))
            self.buttons.append(b)
        self.note = label(box, t, "", "small", fg="accent", justify="left", wraplength=700)
        self.note.pack(side="bottom", anchor="w", pady=(6, 0))
        label(box, t, tr(HINT), "small", fg="text2", justify="left", wraplength=700).pack(side="bottom", anchor="w",
                                                                                         pady=(8, 0))
        self.choices = LayoutChoices(box, app)
        self.choices.pack(side="top", anchor="w")
        self.width_l = label(box, t, "", "small", fg="text2")
        self.width_l.pack(side="top", anchor="w", pady=(2, 10))
        cols = frame(box, t)
        cols.pack(side="top", fill="both", expand=True)
        self.lists: Dict[str, EntryList] = {}
        self.moves: Dict[str, Tuple[PillButton, PillButton]] = {}
        for i, (part, title) in enumerate((("sidebar", tr("Sidebar entries")),
                                          ("library", tr("Library page entries")))):
            col = frame(cols, t)
            col.pack(side="left", fill="both", expand=True, padx=(0 if i == 0 else 20, 0))
            label(col, t, title, "body_b").pack(side="top", anchor="w", pady=(0, 4))
            row = frame(col, t)
            row.pack(side="bottom", anchor="w", pady=(6, 0))
            lst = EntryList(col, app, part)
            lst.pack(side="top", fill="both", expand=True)
            up = PillButton(row, t, tr("Up"), kind="plain", command=lambda p=part: self.lists[p].step(-1))
            down = PillButton(row, t, tr("Down"), kind="plain", command=lambda p=part: self.lists[p].step(1))
            up.pack(side="left")
            down.pack(side="left", padx=(8, 0))
            self.lists[part], self.moves[part] = lst, (up, down)
        w = min(820, self.win.winfo_screenwidth() - 40)
        h = min(700, self.win.winfo_screenheight() - 110)
        self.win.geometry(f"{w}x{h}")
        self.win.minsize(min(640, w), min(480, h))
        self.refresh()

    def refresh(self) -> None:
        if not self.win.winfo_exists():
            return
        self.seen = (self.app.sidebar_available(), [p["name"] for p in self.app.state.playlists])
        self.choices.refresh()
        self.width_l.configure(text=tr("The sidebar is {n} pixels wide; drag its edge to change it.",
                                       n=self.app.state.layout["sidebar_width"]))
        for lst in self.lists.values():
            lst.refresh()
        self.note.configure(text=self.app.layout_message)
        self.update_buttons()

    def update_buttons(self) -> None:
        for part, (up, down) in self.moves.items():
            lst = self.lists[part]
            keys = lst.movable()
            i = keys.index(lst.selected) if lst.selected in keys else None
            up.set(enabled=i is not None and i > 0)
            down.set(enabled=i is not None and i < len(keys) - 1)

    def close(self) -> None:
        if self.app.layout_window is self:
            self.app.layout_window = None
        close_window(self.win)


__all__ = ["LayoutMixin", "LayoutWindow", "LayoutSection", "LayoutChoices", "EntryList", "layout_section",
           "ROW_COMFORTABLE", "ROW_COMPACT"]
