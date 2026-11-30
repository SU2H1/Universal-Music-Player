"""Dragging a genre onto another to merge them (2.5, docs/player-spec.md → "10.
Genres: drag one onto another to merge"), as apps are merged into a folder on a
phone.

`CardDrag` is put on the Genres page's `AlbumGrid` by `GroupPage`.  A press on a
card becomes a drag once the pointer has moved `START` pixels: a small copy of the
card's cover (the cover at 80 %, `GHOST_ALPHA` opaque through `translucent()`, in a
2-pixel ring of the accent colour) follows the pointer, with a badge saying how
many genres are dragged when it is one of several selected ones.  The
card under the pointer shows that it will take them: its cover is drawn about 6 %
larger in a ring of the accent colour.  Letting go there calls `on_drop(dragged
cards, target card)`; letting go anywhere else, or Esc, does nothing.  Near the
grid's top or bottom edge (`EDGE` pixels) the grid scrolls along, and the wheel
scrolls it as always.  A press that never becomes a drag is the click it always
was (`AlbumGrid._click()`: open the genre, or select it in select mode), done when
the button is let go; Ctrl/Cmd-click and the right-click menu keep their own
bindings.
"""

from __future__ import annotations

import base64
import math
import re
import tkinter as tk
from types import SimpleNamespace
from typing import Callable, Dict, List, Optional

from .imaging import to_png
from .player_theme import draw_icon, round_rect
from .player_widgets import AlbumGrid

GHOST_ALPHA = 0.72  # how opaque the dragged copy of a cover is (as in the Rust app)


def scaled(img: tk.PhotoImage, num: int, den: int) -> tk.PhotoImage:
    """`img` at num/den of its size.  Tk only scales by whole numbers, so each direction is
    enlarged `num` times and every `den`-th pixel kept, one direction at a time (the
    picture in between stays small)."""
    wide = img.zoom(num, 1).subsample(den, 1)
    return wide.zoom(1, num).subsample(1, den)


def translucent(img: tk.PhotoImage, alpha: float, master: tk.Misc) -> Optional[tk.PhotoImage]:
    """`img` as a picture `alpha` opaque with rounded corners, as covers are drawn (Tk 8.6
    blends a picture's partly transparent pixels with what lies under it); None when Tk
    cannot give its pixels.  It reads them as PPM, which Tk writes in well under a
    millisecond."""
    import numpy as np

    try:
        ppm = img.tk.call(img.name, "data", "-format", "ppm")
        if isinstance(ppm, str):
            ppm = ppm.encode("latin-1")
        m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\s", ppm)
        if m is None:
            return None
        w, h = int(m.group(1)), int(m.group(2))
        rgb = np.frombuffer(ppm, dtype=np.uint8, count=w * h * 3, offset=m.end()).reshape(h, w, 3)
    except (tk.TclError, ValueError):
        return None
    r = max(3.0, round(min(w, h) * 0.045))
    x, y = np.arange(w) + 0.5, np.arange(h) + 0.5
    dx = np.maximum(np.maximum(r - x, x - (w - r)), 0.0)[None, :]
    dy = np.maximum(np.maximum(r - y, y - (h - r)), 0.0)[:, None]
    inside = dx * dx + dy * dy <= r * r
    a = np.where(inside, int(round(alpha * 255)), 0).astype(np.uint8)
    try:
        return tk.PhotoImage(master=master, data=base64.b64encode(to_png(np.dstack([rgb, a]))).decode("ascii"),
                             format="png")
    except tk.TclError:
        return None


class CardDrag:
    START = 5              # pixels before a press becomes a drag
    EDGE = 40              # pixels from the top or bottom edge where a drag scrolls the grid
    SCROLL_MS = 30
    SCROLL_STEP = 14       # pixels per step
    GHOST = (4, 5)         # the ghost: the cover at 80 %
    GROW = (17, 16)        # the target's cover: about 6 % larger
    GHOST_TAG, TARGET_TAG = "dragghost", "dragtarget"

    def __init__(self, grid: AlbumGrid, on_drop: Callable[[List[dict], dict], None],
                 on_escape: Optional[Callable[[], None]] = None):
        self.grid, self.on_drop, self.on_escape = grid, on_drop, on_escape
        self.press: Optional[tuple] = None    # (card index, x, y, the event) of a press that may become a drag
        self.items: List[int] = []            # the cards being dragged (empty: no drag)
        self.target: Optional[int] = None     # the card that would take them
        self._albums: Optional[list] = None   # the grid's cards when the drag began
        self._xy = (0, 0)                     # the pointer, in window coordinates
        self._job: Optional[str] = None
        self._images: Dict[tuple, tk.PhotoImage] = {}
        c = grid.canvas
        c.bind("<Button-1>", self._press)
        c.bind("<B1-Motion>", self._motion)
        c.bind("<ButtonRelease-1>", self._release)
        c.bind("<Escape>", self._escape)
        c.bind("<MouseWheel>", self._wheeled, add="+")
        if c.tk.call("tk", "windowingsystem") == "x11":
            c.bind("<Button-4>", self._wheeled, add="+")
            c.bind("<Button-5>", self._wheeled, add="+")

    # ---- the pointer ---------------------------------------------------------
    @property
    def dragging(self) -> bool:
        return bool(self.items)

    def _card_at(self, x: float, y: float) -> Optional[int]:
        i = self.grid._index_at(SimpleNamespace(x=x, y=y))
        return None if i is None or self.grid.albums[i].get("new") else i

    def _press(self, e) -> None:
        self.cancel()
        i = self._card_at(e.x, e.y)
        if i is None:
            self.grid._click(e)  # beside the cards: as always
            return
        self.grid.canvas.focus_set()
        self.press = (i, e.x, e.y, e)

    def _motion(self, e) -> None:
        if self.press is None:
            return
        i, x0, y0, _ev = self.press
        if not self.items:
            if math.hypot(e.x - x0, e.y - y0) < self.START or i >= len(self.grid.albums):
                return
            self._begin(i)
        self._xy = (e.x, e.y)
        self._update()
        if self._edge_step() and self._job is None:
            self._job = self.grid.after(self.SCROLL_MS, self._scroll)

    def _release(self, e) -> None:
        press, items, target, albums = self.press, list(self.items), self.target, self._albums
        was = self.cancel()
        if press is None:
            return
        if not was:
            self.grid._click(press[3])  # a click without a drag: open the genre, or select it
        elif target is not None and albums is self.grid.albums:
            self.on_drop([albums[i] for i in items], albums[target])

    def _escape(self, e=None) -> Optional[str]:
        if self.cancel():
            return "break"
        if self.on_escape is not None:
            self.on_escape()
        return None

    def _wheeled(self, e=None) -> None:
        if self.items:
            self.grid.after_idle(self._update)

    def cancel(self) -> bool:
        """End a drag (or a press that could become one) without merging anything; True
        when a drag was going on."""
        if self._job is not None:
            try:
                self.grid.after_cancel(self._job)
            except tk.TclError:
                pass
            self._job = None
        was = bool(self.items)
        self.press, self.items, self.target, self._albums = None, [], None, None
        self._images = {}
        if was:
            try:
                c = self.grid.canvas
                c.delete(self.GHOST_TAG)
                c.delete(self.TARGET_TAG)
                c.configure(cursor="")
            except tk.TclError:
                pass
        return was

    # ---- the drag ------------------------------------------------------------
    def _begin(self, i: int) -> None:
        g = self.grid
        key = g.albums[i]["key"]
        if key in g.selected and len(g.selected) > 1:  # one of several selected genres: all of them
            self.items = [n for n, a in enumerate(g.albums) if a["key"] in g.selected]
        else:
            self.items = [i]
        self._albums = g.albums
        g.canvas.configure(cursor="fleur")

    def _update(self) -> None:
        """The ghost under the pointer and the card that would take the dragged ones."""
        g = self.grid
        if not self.items:
            return
        if self._albums is not g.albums:  # the library changed under the drag
            self.cancel()
            return
        x, y = self._xy
        t = self._card_at(x, y)
        if t in self.items:
            t = None
        if t != self.target:
            self.target = t
            self._draw_target()
        self._draw_ghost()

    def _picture(self, a: dict) -> Optional[tk.PhotoImage]:
        """A card's cover as one picture of the grid's size; None when a part of it has
        no picture (then its placeholder is drawn)."""
        g, cs = self.grid, self.grid.COVER
        quarters = a.get("mosaic")
        if quarters is None:
            return g.covers.get(a["key"], [tr.path for tr in a["tracks"]], cs)
        if not quarters:
            return None
        if len(quarters) == 1:
            return g.covers.get(quarters[0][0], quarters[0][1], cs)
        halves = [g._half(key, paths) for key, paths in quarters]
        if any(h is None for h in halves):
            return None
        img = tk.PhotoImage(master=g.canvas, width=cs, height=cs)
        half = cs // 2
        for n in range(4):
            img.tk.call(img, "copy", halves[n % len(halves)], "-to", (n % 2) * half, (n // 2) * half)
        return img

    def _draw_cover(self, i: int, cx: float, cy: float, scale: tuple, tag: str) -> float:
        """Card i's cover at `scale` (num, den) of its size, centred on (cx, cy) in canvas
        coordinates; the size drawn."""
        g, c, t = self.grid, self.grid.canvas, self.grid.theme
        a = g.albums[i]
        size = g.COVER * scale[0] / scale[1]
        k = (a["key"], scale)
        img = self._images.get(k)
        if img is None:
            whole = self._picture(a)
            if whole is not None:
                try:
                    img = scaled(whole, *scale)
                except tk.TclError:
                    img = None
                if img is not None and tag == self.GHOST_TAG:
                    img = translucent(img, GHOST_ALPHA, c) or img  # "a slightly transparent copy"
                if img is not None:
                    self._images[k] = img
        if img is not None:
            size = img.width()
            c.create_image(cx - size / 2, cy - size / 2, image=img, anchor="nw", tags=tag)
        else:
            x, y = cx - size / 2, cy - size / 2
            round_rect(c, x, y, x + size, y + size, max(3, size * 0.045), fill=t.c("ph"), outline="", tags=tag)
            draw_icon(c, a.get("icon", "note"), cx, cy, size * 0.34, t.c("ph_icon"), tag=tag)
        return size

    def _draw_target(self) -> None:
        g, c, t = self.grid, self.grid.canvas, self.grid.theme
        c.delete(self.TARGET_TAG)
        if self.target is None:
            return
        x, y = g._pos(self.target)
        cs = g.COVER
        cx, cy = x + cs / 2, y + cs / 2
        size = self._draw_cover(self.target, cx, cy, self.GROW, self.TARGET_TAG)
        # the ring on the enlarged cover's edge, with its corners (so no corner shows between them)
        h = size / 2
        round_rect(c, cx - h, cy - h, cx + h, cy + h, max(3, round(size * 0.045)), fill="", outline=t.c("accent"),
                   width=3, tags=self.TARGET_TAG)

    def _draw_ghost(self) -> None:
        g, c, t = self.grid, self.grid.canvas, self.grid.theme
        c.delete(self.GHOST_TAG)
        cx, cy = c.canvasx(self._xy[0]), c.canvasy(self._xy[1])
        shown = self.press[0] if self.press is not None and self.press[0] in self.items else self.items[0]
        size = self._draw_cover(shown, cx, cy, self.GHOST, self.GHOST_TAG)
        h = size / 2 + 1
        round_rect(c, cx - h, cy - h, cx + h, cy + h, 8, fill="", outline=t.c("accent"), width=2,
                   tags=self.GHOST_TAG)
        if len(self.items) > 1:  # several selected genres are dragged together: how many
            bx, by = cx + h - 4, cy - h + 4
            c.create_oval(bx - 13, by - 13, bx + 13, by + 13, fill=t.c("accent"), outline=t.c("bg"), width=2,
                          tags=self.GHOST_TAG)
            c.create_text(bx, by, text=str(len(self.items)), fill=t.c("on_accent"), font=t.f("card_title"),
                          tags=(self.GHOST_TAG, "dragcount"))
        c.tag_raise(self.TARGET_TAG)
        c.tag_raise(self.GHOST_TAG)

    # ---- scrolling along -----------------------------------------------------
    def _edge_step(self) -> float:
        """How far to scroll for the pointer near an edge during a drag (0: not near one)."""
        c = self.grid.canvas
        if not self.items:
            return 0.0
        y, h = self._xy[1], c.winfo_height()
        first, last = c.yview()
        if y < self.EDGE and first > 0.0:
            return -float(self.SCROLL_STEP)
        if y > h - self.EDGE and last < 1.0:
            return float(self.SCROLL_STEP)
        return 0.0

    def _scroll(self) -> None:
        self._job = None
        step = self._edge_step()
        if not step:
            return
        c = self.grid.canvas
        try:
            total = float(str(c.cget("scrollregion")).split()[3])
        except (IndexError, ValueError):
            return
        if total <= 0:
            return
        self.grid._yview("moveto", max(0.0, (c.canvasy(0) + step) / total))
        self._update()
        self._job = self.grid.after(self.SCROLL_MS, self._scroll)


__all__ = ["CardDrag", "scaled"]
