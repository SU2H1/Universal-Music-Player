"""VST plugins in the Tk player (2.5, docs/player-spec.md "11c. VST adapter").

`VstMixin` (a base of `player_dsp.DspMixin`, so `PlayerApp` has it): the plugins of
``player.json`` ``dsp.vst`` are loaded into a `vsthost.Rack` in a thread at start (a plugin
whose file changed since it was checked is checked again first, and a start that crashed
while loading them switches them off, `vsthost.LoadGuard`), `apply_vst()` gives the rack to
the engine while "DSP on" is on and a plugin is on, and `vst_changed()` saves a change
(heard at once).  `add_vst()` checks a plugin file in a process of its own
(`vsthost.probe()`, in a thread) and adds it only when it passed.  The DSP Manager
(`player_dsp.DspManager`) shows the plugins after the chain in Active.
"""

from __future__ import annotations

import os
import threading
from typing import TYPE_CHECKING, Callable, List, Optional

from . import vsthost

if TYPE_CHECKING:  # pragma: no cover
    from .player_gui import PlayerApp

POLL_MS = 100


def guard_folder() -> str:
    """Where the load guard's file lives: beside player.json."""
    from . import playerstate

    return os.path.dirname(os.path.abspath(playerstate.default_path()))


class VstMixin:
    """The VST plugins of the Tk player (see the module's docstring)."""

    def _init_vst(self: "PlayerApp") -> None:
        self.vst_rack = vsthost.Rack()
        self.vst_loaded = False          # the rack holds the plugins of player.json
        self.vst_checking = ""           # the file being checked ('' when none)
        self.vst_note = ""               # a sentence for the DSP Manager (the load guard's)
        self._vst_answer: Optional[tuple] = None
        entries: List[dict] = [dict(e) for e in self.state.dsp.get("vst", [])]
        guard = vsthost.LoadGuard(guard_folder())
        crashed = guard.crashed_before()
        if crashed:   # that start crashed loading them: none is loaded now, each one when it is switched on
            for e in entries:
                e["on"] = False
            self.state.dsp["vst"] = entries
            self.vst_note = vsthost.GUARD_OFF if entries else ""
            try:
                from . import playerstate

                playerstate.save(self.state)
            except OSError:
                pass
        self._vst_done = False

        def load() -> None:
            with guard:
                self.vst_rack.load(entries, load=not crashed)
            self._vst_done = True

        threading.Thread(target=load, name="vst-load", daemon=True).start()
        self.root.after(POLL_MS, self._wait_vst_loaded)

    def _wait_vst_loaded(self: "PlayerApp") -> None:
        if not self._vst_done:
            self.root.after(POLL_MS, self._wait_vst_loaded)
            return
        self.vst_loaded = True
        self.apply_vst()
        w = getattr(self, "dsp_window", None)
        if w is not None:
            w.refresh()

    def vst_active(self: "PlayerApp") -> bool:
        return bool(self.state.dsp.get("on")) and self.vst_loaded and self.vst_rack.active()

    def vst_names(self: "PlayerApp") -> List[str]:
        """The plugins that process the songs now (none while "DSP on" is off)."""
        return self.vst_rack.active_names() if self.vst_active() else []

    def apply_vst(self: "PlayerApp") -> None:
        self.engine.set_vst(self.vst_rack if self.vst_active() else None)

    def vst_changed(self: "PlayerApp", save: bool = True) -> None:
        """A plugin was added, removed, moved, switched or set: heard at once, kept in
        player.json (`save`)."""
        if self.vst_loaded:
            self.state.dsp["vst"] = self.vst_rack.entries()
        self.apply_vst()
        if save:
            self.save_state()
        info = getattr(self, "info_window", None)
        if info is not None and info.win.winfo_exists():
            info.refresh()

    def add_vst(self: "PlayerApp", path: str, done: Callable[[Optional[vsthost.Slot], str], None]) -> bool:
        """Check the plugin file `path` in a process of its own (in a thread) and, when it
        passed, add it at the end, switched on; `done(slot, why)` is called in the window's
        thread afterwards (slot None: refused, `why` says why).  False when a check runs."""
        if self.vst_checking or not self.vst_loaded:
            return False
        if len(self.vst_rack.slots) >= vsthost.dspchain.MAX_VST:
            done(None, vsthost.TOO_MANY)
            return True
        self.vst_checking = path
        self._vst_answer = None

        def check() -> None:
            try:
                self._vst_answer = (vsthost.probe(path), "")
            except vsthost.VstError as exc:
                self._vst_answer = (None, str(exc))
            except Exception as exc:  # noqa: BLE001 - the window must always get an answer
                self._vst_answer = (None, vsthost.PROBE_FAILED.format(error=exc))

        def wait() -> None:
            if self._vst_answer is None:
                self.root.after(POLL_MS, wait)
                return
            info, why = self._vst_answer
            self.vst_checking = ""
            slot = None
            if info is not None:
                try:
                    slot = self.vst_rack.add(path, info)
                except vsthost.VstError as exc:
                    why = str(exc)
                else:
                    if slot.plugin is None:  # (it passed its check, then failed here)
                        why = slot.error
                        self.vst_rack.remove(len(self.vst_rack.slots) - 1)
                        slot = None
                    else:
                        if not self.state.dsp.get("on"):
                            self.state.dsp["on"] = True    # adding a plugin means wanting to hear it
                        self.vst_changed()
            done(slot, why)

        threading.Thread(target=check, name="vst-check", daemon=True).start()
        self.root.after(POLL_MS, wait)
        return True


__all__ = ["VstMixin", "guard_folder"]
