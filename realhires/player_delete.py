"""Deleting songs and Remove from Library in the Tk player (2.6, item 1ab of
docs/player-spec.md): `DeleteMixin`, which `PlayerApp` inherits, and the Hidden songs rows
of Settings → Library.

Delete Song… and Delete Album… (the song and album menus, the Delete key in a song list)
ask first, naming the songs, then move the files to the Recycle Bin or Trash in a thread
(`trash.delete_songs()`: each song with its own lyrics files, then a song folder left
empty; a song the engine holds is let go of through `embed.retrying()`).  Before that the
songs leave Up Next and the queue, and when the song playing (or paused) is one of them,
playback moves on to the next song.  Afterwards the library forgets the songs
(`Library.forget()`, every table but the play history), their likes, dislikes and colour
labels go (`PlayerState.forget_song()`), and playlists show them as missing.  Songs the
system refused are named in a short message; the others still go.

Remove from Library keeps the file and hides the song (`Library.hide()`, the table
`hidden` of library.sqlite, shared with the Rust app); Settings → Library lists the hidden
songs, each with Bring Back."""

from __future__ import annotations

import os
import threading
from tkinter import messagebox
from typing import TYPE_CHECKING, Dict, List, Optional, Sequence

from . import trash
from .i18n import tr, tr_text
from .musiclib import Track
from .player_pages import frame, label, plural
from .player_theme import PillButton

if TYPE_CHECKING:  # pragma: no cover
    from .player_gui import PlayerApp

NAMES_SHOWN = 10     # songs named in a question or a message, then "and N more"
HIDDEN_SHOWN = 50    # hidden songs listed in Settings → Library, then "and N more"


def bin_text() -> str:
    """The Recycle Bin (Windows) or the Trash, translated."""
    return tr(trash.RECYCLE_BIN) if trash.bin_name() == trash.RECYCLE_BIN else tr(trash.TRASH)


def song_line(t: Track) -> str:
    """A song as the questions and Settings name it: “Title” — Artist."""
    artist = t.display_artist if (t.artist or t.album_artist) else ""
    return f"“{t.display_title}” — {artist}" if artist else f"“{t.display_title}”"


def name_lines(lines: Sequence[str]) -> str:
    shown = list(lines[:NAMES_SHOWN])
    if len(lines) > NAMES_SHOWN:
        shown.append(tr("and {n} more", n=f"{len(lines) - NAMES_SHOWN:,}"))
    return "\n".join(shown)


def question(tracks: Sequence[Track], album: Optional[dict] = None) -> tuple:
    """(title, text) of the question Delete Song… / Delete Album… asks."""
    where = bin_text()
    if album is not None:
        title = tr("Delete Album")
        first = tr("Move {songs} of “{album}” to the {bin}?", songs=plural(len(tracks), "song"),
                   album=album.get("title", ""), bin=where)
        last = tr("Their own lyrics files go with them, and the album's folder too when nothing else is left in it. "
                  "You can put them back from the {bin}.", bin=where)
        return title, f"{first}\n\n{name_lines([song_line(t) for t in tracks])}\n\n{last}"
    if len(tracks) == 1:
        title = tr("Delete Song")
        first = tr("Move {song} to the {bin}?", song=song_line(tracks[0]), bin=where)
        last = tr("Its own lyrics files go with it. You can put it back from the {bin}.", bin=where)
        return title, f"{first}\n\n{last}"
    title = tr("Delete Songs")
    first = tr("Move {songs} to the {bin}?", songs=plural(len(tracks), "song"), bin=where)
    last = tr("Their own lyrics files go with them. You can put them back from the {bin}.", bin=where)
    return title, f"{first}\n\n{name_lines([song_line(t) for t in tracks])}\n\n{last}"


def refused_text(refused, lines: Dict[str, str]) -> str:
    """The message naming the songs the system did not move."""
    head = tr("These songs could not be moved to the {bin}, so they stay where they are:", bin=bin_text())
    rows = [f"{lines.get(p) or os.path.basename(p)}: {tr_text(why)}" for p, why in refused]
    return f"{head}\n\n{name_lines(rows)}"


class DeleteMixin:
    """Delete Song…, Delete Album… and Remove from Library."""

    def _init_delete(self: "PlayerApp") -> None:
        self.delete_thread: Optional[threading.Thread] = None
        self.delete_last: Optional[trash.DeleteOutcome] = None  # the last outcome (tests)
        self.delete_message = ""  # the last message about refused songs (tests)
        self.hidden_set = set(self.lib.hidden_paths())  # Remove from Library (playlists leave them out)

    def delete_busy(self: "PlayerApp") -> bool:
        return self.delete_thread is not None and self.delete_thread.is_alive()

    def deletable(self: "PlayerApp", tracks) -> List[Track]:
        return [t for t in tracks if not getattr(t, "missing", False) and getattr(t, "path", "")
                and os.path.lexists(t.path)]

    def delete_songs(self: "PlayerApp", tracks, album: Optional[dict] = None, confirm: bool = True) -> bool:
        """Delete Song… / Delete Album…: ask, then move the songs to the Recycle Bin or Trash
        in a thread; False when nothing was started (no file, cancelled, a deletion runs)."""
        tracks = self.deletable(tracks)
        if not tracks or self.delete_busy():
            return False
        title, text = question(tracks, album)
        if confirm and not messagebox.askyesno(title, text, icon="warning", default="no", parent=self.root):
            return False
        paths = [t.path for t in tracks]
        lines = {t.path: song_line(t) for t in tracks}
        self.leave_queue(paths)
        roots = list(self.cfg.library_folders)
        out = self.q

        def work():
            try:
                res = trash.delete_songs(paths, roots)
            except Exception as exc:  # noqa: BLE001 - delete_songs never raises; the message must come anyway
                res = trash.DeleteOutcome(refused=[(p, str(exc)) for p in paths])
            out.put(("deleted", res, lines))

        self.delete_thread = threading.Thread(target=work, daemon=True, name="realhires-delete")
        self.delete_thread.start()
        return True

    def delete_album(self: "PlayerApp", album: dict, confirm: bool = True) -> bool:
        return self.delete_songs(album["tracks"], album=album, confirm=confirm)

    def leave_queue(self: "PlayerApp", paths: Sequence[str]) -> None:
        """Songs leave Up Next and the queue; when the song playing or paused is one of them,
        the player lets go of it and moves on to the next song (playing when it was playing,
        else ready at its start), or stops when none is left."""
        gone = set(paths)
        q = self.queue
        if self.current in gone:
            playing = self.engine.active and not self.engine.paused
            self._listen_end()
            nxt = None
            if q is not None:
                q.forget(list(gone))
                nxt = q.next()
                q.forget(list(gone))
            if nxt and nxt not in gone and nxt in self.by_path:
                if playing:
                    self._play_path(nxt)
                    return
                self.engine.stop()
                self.current, self.error, self.resume_pos = nxt, "", 0.0
            else:
                self.engine.stop()
                self.current, self.error, self.resume_pos = None, "", 0.0
            self._song_changed()
            return
        if q is not None and q.forget(list(gone)):
            self._update_next()
            if self.up_next_shown:
                self.up_next.refresh()

    def _forget_tracks(self: "PlayerApp", paths: Sequence[str], deleted: bool = False) -> None:
        """The pages and the queue go on without these songs (the index already has); a
        deleted song's mood kept in memory goes too (a hidden one's stays for its return)."""
        gone = set(paths)
        if self.queue is not None:
            self.queue.forget(list(gone))
        moods = getattr(self, "moods", None)
        if deleted and isinstance(moods, dict):
            for p in gone:
                moods.pop(p, None)
        self.set_tracks([t for t in self.tracks if t.path not in gone])
        if self.library_busy():
            self.lib_again = True  # an update that read the index before keeps nothing of them
        self._update_next()
        if self.up_next_shown:
            self.up_next.refresh()
        self.foryou_changed()
        page = self.pages.get("album")
        if self.page_name == "album" and page is not None and page.album is not None \
                and page.album["key"] not in self.album_by_key \
                and not any(t.path in self.by_path for t in page.album["tracks"]):
            self.go_back() if self.history else self.show_page("albums")

    def _deleted(self: "PlayerApp", res: trash.DeleteOutcome, lines: Dict[str, str]) -> None:
        """The thread has moved the songs: the library forgets them."""
        self.delete_last = res
        if res.moved:
            self.lib.forget(res.moved)
            self.hidden_set = set(self.lib.hidden_paths())
            changed = [self.state.forget_song(p) for p in res.moved]
            if any(changed):
                self._likes_changed()
                self.labels_changed()
            self._forget_tracks(res.moved, deleted=True)
        if res.refused:
            self.delete_message = refused_text(res.refused, lines)
            messagebox.showwarning(tr("Delete Songs"), self.delete_message, parent=self.root)

    def remove_from_library(self: "PlayerApp", tracks) -> int:
        """Remove from Library: the files stay, the songs are hidden from the player until
        Settings → Library brings them back.  Returns how many songs were hidden."""
        paths = [t.path for t in tracks if not getattr(t, "missing", False) and t.path in self.by_path]
        if not paths:
            return 0
        self.leave_queue(paths)
        self.lib.hide(paths)
        self.hidden_set = set(self.lib.hidden_paths())
        self._forget_tracks(paths)
        self._settings_page_again()
        return len(paths)

    def remove_album_from_library(self: "PlayerApp", album: dict) -> int:
        return self.remove_from_library(album["tracks"])

    def hidden_songs(self: "PlayerApp") -> List[Track]:
        return self.lib.hidden()

    def bring_back(self: "PlayerApp", paths: Sequence[str]) -> int:
        """Settings → Library's Bring Back: the songs are shown again (the library is read
        again; the index still has them)."""
        n = self.lib.unhide(list(paths))
        self.hidden_set = set(self.lib.hidden_paths())
        if n:
            self.refresh_library()
        self._settings_page_again()
        return n


def hidden_rows(page, parent) -> None:
    """Settings → Library: the hidden songs (Remove from Library), each with Bring Back."""
    t, app = page.theme, page.app
    songs = app.hidden_songs()
    box = frame(parent, t)
    box.pack(anchor="w", fill="x", pady=(18, 0))
    label(box, t, tr("Hidden songs"), "h2").pack(anchor="w")
    label(box, t, tr("Songs taken out with Remove from Library. Their files stay where they are; Bring Back shows a "
                     "song in the player again."), "small", fg="text2", wraplength=page.HELP_WIDTH,
          justify="left").pack(anchor="w", pady=(2, 6))
    page.hidden_box = box
    page.hidden_buttons = {}
    if not songs:
        label(box, t, tr("No songs are hidden."), "body", fg="text2").pack(anchor="w")
        return
    for s in songs[:HIDDEN_SHOWN]:
        row = frame(box, t)
        row.pack(anchor="w", fill="x", pady=1)
        b = PillButton(row, t, tr("Bring Back"), kind="plain", command=lambda p=s.path: app.bring_back([p]))
        b.pack(side="left")
        page.hidden_buttons[s.path] = b
        text = song_line(s) if (s.title or s.artist) else s.path
        label(row, t, text, "body", wraplength=max(200, page.HELP_WIDTH - 140), justify="left").pack(
            side="left", padx=(10, 0))
    if len(songs) > HIDDEN_SHOWN:
        label(box, t, tr("and {n} more", n=f"{len(songs) - HIDDEN_SHOWN:,}"), "small", fg="text2").pack(anchor="w")
    if len(songs) > 1:
        PillButton(box, t, tr("Bring All Back"), kind="plain",
                   command=lambda: app.bring_back([s.path for s in songs])).pack(anchor="w", pady=(8, 0))

