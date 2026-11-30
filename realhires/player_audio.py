"""Playback info's controls, and ReplayGain, resampling, the output format and dither in
the Tk player (2.5, docs/player-spec.md "7. Playback info: choose the equalizer, gapless
and the output device" and "8. ReplayGain, dithering and resampling").

* `AudioMixin` (which `PlayerApp` inherits): hands the settings `replaygain`,
  `replaygain_preamp_db`, `replaygain_prevent_clipping`, `resampler_quality`,
  `resample_to`, `output_format` and `dither` to the engine (`apply_audio_settings()`),
  keeps the measured loudness of the library (`self.loudness`, read from the table
  `loudness` of library.sqlite at start) and answers the engine's question about a song
  (`loudness_of()`, called from its decoder thread), and runs the loudness job.
* The loudness job (`measure_loudness()`): only while `replaygain` is not "Off", after
  every library update and when the setting is turned on; a thread calls
  `replaygain.run_measurement()`, which lets FFmpeg measure one song at a time below
  normal priority (songs whose tags hold a gain are only noted).  Its progress is the
  least important text of the sidebar's status, as the moods job's is.
* The Output section of the Playback info window (`audio_output_rows()` gives its rows,
  `info_control()` the control of a row): `ControlRow` is a row whose value is a menu, a
  switch or a slider with a note under it; it acts at once and saves as the Settings
  page's and the Equalizer window's own controls do.  A control that cannot apply is
  disabled and its note says why.  The row "DSP" of item 11 is one more entry of
  `CONTROLS` and one more branch of `ControlRow._build()` (a button fits beside the note).
"""

from __future__ import annotations

import copy
import queue
import threading
import tkinter as tk
from tkinter import ttk
from typing import TYPE_CHECKING, Dict, List, Optional, Tuple

from . import audioout, bitperfect, dspchain, eq
from . import player as player_mod
from . import replaygain as rg
from . import settings as settings_mod
from .i18n import N_, tr, tr_text
from .player_pages import frame, label, text_width
from .player_theme import PillButton, Slider

if TYPE_CHECKING:  # pragma: no cover
    from .player_gui import PlayerApp

POLL_MS = 200          # how often the window looks at the loudness job's queue
NOTE_WRAP = 300        # the widest a control's note is, in pixels
OPEN_EQ = N_("Open Equalizer…")

# the rows of Playback info's Output section that are controls: the row's label → what it controls
CONTROLS = {N_("Device"): "device", N_("Output format"): "output_format", N_("Dither"): "dither",
            N_("Resampling quality"): "resampler_quality", N_("ReplayGain"): "replaygain", N_("Volume"): "volume",
            N_("Equalizer"): "eq", N_("DSP"): "dsp", N_("Gapless"): "gapless"}
# the controls that are a menu of a setting's choices
SETTING_MENUS = ("output_format", "dither", "resampler_quality", "replaygain")


class AudioMixin:
    """ReplayGain's measurements and job, the 2.5 audio settings, and Playback info's controls."""

    def _init_audio(self: "PlayerApp", cfg) -> None:
        self.loudness: Dict[str, rg.Measured] = {}
        self._loud_lock = threading.Lock()
        self._album_loudness: Dict[str, Tuple[int, Optional[rg.Measured]]] = {}
        self._loud_ver = 0
        self.loud_q: queue.Queue = queue.Queue()
        self.loud_thread: Optional[threading.Thread] = None
        self.loud_stop = threading.Event()
        self.loud_progress: Optional[Tuple[int, int]] = None
        self.loud_last: Optional[tuple] = None        # (measured, tagged, failed) of the last run
        self._loud_again = False
        self._loud_status = ""
        try:
            store = rg.LoudnessStore()
            self.loudness = store.all()
            store.close()
        except Exception:  # noqa: BLE001 - a broken index must not stop the app
            pass
        self.engine.loudness = self.loudness_of
        self.apply_audio_settings(cfg)
        self.root.after(POLL_MS, self._poll_loudness)

    # ---- the settings ---------------------------------------------------------
    def apply_audio_settings(self: "PlayerApp", cfg) -> None:
        e = self.engine
        e.set_replaygain(cfg.replaygain, cfg.replaygain_preamp_db, cfg.replaygain_prevent_clipping)
        e.set_resampling(cfg.resampler_quality, cfg.resample_to)
        e.set_output_format(cfg.output_format)
        e.set_dither(cfg.dither)

    def audio_settings_changed(self: "PlayerApp", old, new) -> None:
        names = ("replaygain", "replaygain_preamp_db", "replaygain_prevent_clipping", "resampler_quality",
                 "resample_to", "output_format", "dither")
        changed = [n for n in names if getattr(old, n) != getattr(new, n)]
        if changed:
            self.apply_audio_settings(new)
        if old.replaygain != new.replaygain:
            if new.replaygain == rg.OFF:
                self.stop_loudness()
            elif old.replaygain == rg.OFF:
                self.measure_loudness()
        if changed or (old.gapless, old.output_device) != (new.gapless, new.output_device):
            if self.info_window is not None and self.info_window.win.winfo_exists():
                self.info_window.refresh()

    def set_setting(self: "PlayerApp", name: str, value) -> bool:
        """Change one setting as the Settings page does (saved and applied at once)."""
        data = self.cfg.to_dict()
        if data.get(name) == value:
            return False
        data[name] = value
        new = settings_mod.Settings.from_dict(data)
        if getattr(new, name) != value:
            return False
        self.apply_settings(new)
        self._settings_page_again()
        return True

    def audio_library_changed(self: "PlayerApp") -> None:
        """The library changed (`set_tracks()`): albums' loudness is worked out again, since
        their songs may be others now (Rust: `poll_loudness()` on every library generation)."""
        with self._loud_lock:
            self._album_loudness.clear()
            self._loud_ver += 1

    # ---- what the engine asks -------------------------------------------------
    def loudness_of(self: "PlayerApp", path: str) -> Tuple[Optional[rg.Measured], Optional[rg.Measured]]:
        """(the song's measured loudness, its album's), for a song without ReplayGain tags.
        The engine's decoder thread calls this."""
        with self._loud_lock:
            song = self.loudness.get(path)
            ver = self._loud_ver
        t = self.by_path.get(path)
        album = self.album_of(t) if t is not None else None
        if album is None:
            return song, song
        key = self._album_key.get(path, "")
        with self._loud_lock:
            hit = self._album_loudness.get(key)
            if hit is not None and hit[0] == ver:
                return song, hit[1]
            got = rg.album_measured(m for m in (self.loudness.get(x.path) for x in album["tracks"]) if m is not None)
            self._album_loudness[key] = (ver, got)
        return song, got

    # ---- the loudness job -----------------------------------------------------
    def loudness_busy(self: "PlayerApp") -> bool:
        return self.loud_thread is not None and self.loud_thread.is_alive()

    def measure_loudness(self: "PlayerApp", force: bool = False) -> bool:
        """Measure the songs that need it in a thread (only while ReplayGain is on, or by
        hand with force).  False when it did not start."""
        if not force and self.cfg.replaygain == rg.OFF:
            return False
        if self.loudness_busy():
            self._loud_again = True
            return False
        if not self.tracks or self.library_busy():
            return False
        tracks = list(self.tracks)
        stop = threading.Event()
        self.loud_stop = stop
        out = self.loud_q

        def work():
            store = None
            try:
                store = rg.LoudnessStore()
                res = rg.run_measurement(tracks, store, stop,
                                         progress=lambda i, n, p, m: out.put(("progress", i, n, p, m)))
                out.put(("done", res))
            except Exception:  # noqa: BLE001 - the job must never stop the app
                out.put(("done", None))
            finally:
                if store is not None:
                    store.close()

        self._loud_again = False
        self.loud_progress = (0, 0)
        self.loud_thread = threading.Thread(target=work, daemon=True, name="realhires-loudness")
        self.loud_thread.start()
        return True

    def stop_loudness(self: "PlayerApp") -> None:
        self.loud_stop.set()

    def _poll_loudness(self: "PlayerApp") -> None:
        done = False
        res = None
        try:
            while True:
                kind, *rest = self.loud_q.get_nowait()
                if kind == "progress":
                    i, n, path, m = rest
                    self.loud_progress = (i, n)
                    if m is not None:
                        with self._loud_lock:
                            self.loudness[path] = m
                            self._loud_ver += 1
                    if i < n and not self.library_busy():
                        self._set_loudness_status(tr("Measuring loudness: {done} of {total} songs", done=f"{i:,}",
                                                     total=f"{n:,}"))
                else:
                    done, res = True, rest[0]
        except queue.Empty:
            pass
        except tk.TclError:
            return
        if done or (self.loud_progress is not None and not self.loudness_busy() and self.loud_q.empty()):
            self.loud_progress = None
            self.loud_last = res
            self._set_loudness_status("")
            if self._loud_again and not self._quitting:
                self.measure_loudness()
        try:
            self.root.after(POLL_MS, self._poll_loudness)
        except tk.TclError:
            pass

    def _set_loudness_status(self: "PlayerApp", text: str) -> None:
        """The job's progress in the sidebar's status, the least important of its texts: it
        never replaces another one, not even the moods job's, which replaces it (as Rust's
        `status_line()` does); `_loud_status` keeps it, and it comes back when the moods
        job's text goes (`player_moods._set_mood_status()`)."""
        old, self._loud_status = self._loud_status, text
        shown = self.sidebar.status.cget("text")
        if not shown or shown == old:
            self.sidebar.set_status(text)

    # ---- Playback info: the Output section ----------------------------------------
    def audio_output_rows(self: "PlayerApp", info: dict, playing: bool, rate: int) -> List[tuple]:
        """The rows of Playback info's Output section (label, text).  Most of them are also
        controls (`CONTROLS`); the text is what Copy copies and what the control's note says."""
        cfg, dash = self.cfg, "—"
        bit_perfect = cfg.bit_perfect
        gain = 0.0 if self.state.muted else 1.0 if bit_perfect else self.state.volume ** 2

        def with_note(value: str, note: str) -> str:
            return tr("{value}. {note}", value=value, note=tr_text(note)) if note else value

        fmt_ok, fmt_why = audioout.format_control(bit_perfect)
        dither_ok, dither_why = audioout.dither_control(cfg.output_format, bit_perfect, player_mod.format_in_use(info))
        vol_ok, vol_why = audioout.volume_control(bit_perfect)
        # the note says what the device was opened with: shown whenever it is open (as the Rust app does)
        fmt_note = fmt_why if not fmt_ok else info.get("format_note", "")
        return [
            (tr("Device"), info["device"] or tr("System default")),
            (tr("Output"), tr_text(player_mod.output_label(rate, info["channels"], info["format"]))),
            (tr("Output format"), with_note(tr(cfg.output_format), fmt_note)),
            (tr("Dither"), with_note(tr(cfg.dither), "" if dither_ok else dither_why)),
            (tr("Bit-perfect"), tr_text(info["bit_perfect"] if playing else
                                        bitperfect.status(None, None, enabled=bit_perfect))),
            (tr("Resampling"), tr_text(info.get("resampling", dash)) if rate else dash),
            (tr("Resampling quality"), tr(cfg.resampler_quality)),
            (tr("ReplayGain"), tr_text(info["replaygain"] if playing else
                                       rg.row_text(cfg.replaygain, None, False))),
            (tr("Volume"), with_note(tr_text(player_mod.fmt_gain(gain, self.state.muted)), "" if vol_ok else vol_why)),
            (tr("Equalizer"), tr_text(player_mod.eq_summary(self.state.eq))),
            (tr("DSP"), self.dsp_row()),  # 2.5: the DSP chain ("3 active" and DSP Manager…, player_dsp.py)
            (tr("Gapless"), tr("On") if cfg.gapless else tr("Off")),
        ]

    def info_control(self: "PlayerApp", window, parent, section: str, key: str, value: str):
        """The control of a row of the Playback info window, or None when the row is text."""
        if section != tr("Output"):
            return None
        kind = {tr(k): v for k, v in CONTROLS.items()}.get(key)
        if kind is None:
            return None
        row = ControlRow(self, parent, kind, value)
        window.controls[kind] = row
        return row

    # ---- what the controls do -------------------------------------------------
    def eq_choices(self: "PlayerApp") -> List[Tuple[str, str]]:
        """The Equalizer menu: (what it does, the text shown): Off, the built-in presets,
        the user's own, Custom while the equalizer is one, and Open Equalizer…."""
        out = [("off", tr("Off"))] + [("builtin:" + n, tr(n)) for n in eq.PRESET_NAMES]
        out += [("mine:" + p["name"], p["name"]) for p in self.state.eq_presets]
        if self.eq_choice() == "custom":
            out.append(("custom", tr(eq.CUSTOM)))
        return out + [("open", tr(OPEN_EQ))]

    def eq_choice(self: "PlayerApp") -> str:
        """Which entry of `eq_choices()` the equalizer is now."""
        st = eq.normalize(self.state.eq)
        if not st["enabled"]:
            return "off"
        mine = self.state.matching_eq_preset()
        if mine:
            return "mine:" + mine
        name = eq.preset_name(st["graphic"]["gains"])
        own_bands = st["parametric"]["enabled"] and any(b["on"] for b in st["parametric"]["bands"])
        if name in eq.PRESET_NAMES and st["graphic"]["enabled"] and not own_bands:
            return "builtin:" + name
        return "custom"

    def choose_eq(self: "PlayerApp", what: str) -> None:
        """An entry of the Equalizer menu was chosen: heard and saved at once."""
        if what == "open":
            self.open_eq()
            return
        st = eq.normalize(copy.deepcopy(self.state.eq))
        if what == "off":
            st["enabled"] = False
        elif what.startswith("builtin:"):
            st = eq.apply_preset(st, what[8:])
            st["enabled"] = st["graphic"]["enabled"] = True
            st["parametric"]["enabled"] = False     # the preset is what is heard, not the user's own bands too
        elif what.startswith("mine:"):
            p = self.state.eq_preset(what[5:])
            if p is None:
                return
            st = eq.normalize(copy.deepcopy(p["eq"]))
            st["enabled"] = True
        else:
            return
        w = self.eq_window
        if w is not None and w.win.winfo_exists():
            w.load_state(st)       # the open Equalizer window shows it too (and applies it)
            self.save_state()
        else:
            self.save_eq(st)

    def set_info_volume(self: "PlayerApp", value: float, final: bool) -> None:
        if self.cfg.bit_perfect:
            return
        self.volume_changed(value, final)
        self.bar.volume.set(self.state.volume)


class ControlRow:
    """A row of the Playback info window whose value is a control: a menu (ttk.Combobox),
    a switch (ttk.Checkbutton) or a slider, with a note under it.  `configure(text=…)`,
    which the window calls on every refresh, shows the app's state in it."""

    def __init__(self, app: "PlayerApp", parent, kind: str, text: str = ""):
        self.app, self.kind, self.text = app, kind, text
        self.frame = frame(parent, app.theme)
        self.box: Optional[ttk.Combobox] = None
        self.var: Optional[tk.Variable] = None
        self.check: Optional[ttk.Checkbutton] = None
        self.slider: Optional[Slider] = None
        self.shown: Optional[tk.Label] = None       # the DSP row's "3 active" (2.5)
        self.choices: List[Tuple[object, str]] = []     # (value, text shown)
        self.enabled = True
        self._build()
        self.note = label(self.frame, app.theme, "", "small", fg="text2", wraplength=NOTE_WRAP, justify="left")
        self.sync()

    # the window treats the row as it treats a label
    def grid(self, **kw) -> None:
        self.frame.grid(**kw)

    def configure(self, text: str = "", **_kw) -> None:
        self.text = text
        self.sync()

    def cget(self, _name: str) -> str:
        return self.text

    # ---- building ---------------------------------------------------------
    def _build(self) -> None:
        t, kind = self.app.theme, self.kind
        if kind == "gapless":
            self.var = tk.BooleanVar(value=bool(self.app.cfg.gapless))
            self.check = ttk.Checkbutton(self.frame, variable=self.var, style="P.TCheckbutton",
                                         command=lambda: self.app.set_setting("gapless", bool(self.var.get())))
            self.check.pack(anchor="w")
        elif kind == "volume":
            self.slider = Slider(self.frame, t, 0.0, 1.0, self.app.state.volume, self.app.set_info_volume, length=170)
            self.slider.pack(anchor="w")
        elif kind == "dsp":  # 2.5: the DSP chain's summary and the button that opens the DSP Manager
            row = frame(self.frame, t)
            row.pack(anchor="w")
            self.shown = label(row, t, "", "body")
            self.shown.pack(side="left")
            PillButton(row, t, tr("DSP Manager…"), kind="plain", command=self.app.open_dsp).pack(side="left",
                                                                                                padx=(10, 0))
        else:
            self.var = tk.StringVar()
            self.box = ttk.Combobox(self.frame, textvariable=self.var, state="readonly", style="P.TCombobox",
                                    font=t.f("body"), postcommand=self._fill)
            self.box.pack(anchor="w")
            self.box.bind("<<ComboboxSelected>>", lambda e: self._chosen())
            self._fill()

    def _choices(self) -> List[Tuple[object, str]]:
        app, kind = self.app, self.kind
        if kind == "device":
            names = [""] + [d.name for d in app.output_devices()]   # "" = the system's default device
            cur = app.cfg.output_device
            if cur and cur not in names:
                names.append(cur)
            return [(n, n or tr("System default")) for n in names]
        if kind == "eq":
            return list(app.eq_choices())
        info = next(i for i in settings_mod.Settings.field_info() if i["name"] == kind)
        return [(c, tr(c)) for c in info["choices"]]

    def _fill(self) -> None:
        """The menu's entries as they are now (devices come and go, presets are saved)."""
        self.choices = self._choices()
        shown = [s for _, s in self.choices]
        self.box.configure(values=shown, width=min(34, max(12, max(text_width(s) for s in shown) + 2)))

    def current(self):
        """The value the control stands for now, from the app's state."""
        app, kind = self.app, self.kind
        if kind == "device":
            return app.cfg.output_device
        if kind == "eq":
            return app.eq_choice()
        if kind == "gapless":
            return bool(app.cfg.gapless)
        if kind == "volume":
            return 1.0 if app.cfg.bit_perfect else app.state.volume
        if kind == "dsp":
            return app.dsp_summary()
        return getattr(app.cfg, kind)

    # ---- acting -----------------------------------------------------------
    def choose(self, value) -> None:
        """Choose `value` (what a click on the menu's entry does)."""
        app, kind = self.app, self.kind
        if not self.enabled:
            return
        if kind == "eq":
            app.choose_eq(str(value))
        elif kind == "device":
            app.set_setting("output_device", value)
        elif kind == "gapless":
            app.set_setting("gapless", bool(value))
        elif kind == "volume":
            app.set_info_volume(float(value), True)
        else:
            app.set_setting(kind, value)
        if app.info_window is not None and app.info_window.win.winfo_exists():
            app.info_window.refresh()   # the other rows follow at once (it may rebuild this row)

    def _chosen(self) -> None:
        i = self.box.current()
        if 0 <= i < len(self.choices):
            self.box.selection_clear()
            self.choose(self.choices[i][0])

    # ---- showing ----------------------------------------------------------
    def state_of(self) -> Tuple[bool, str]:
        """(whether the control can apply, the note under it)."""
        app, kind = self.app, self.kind
        bp = app.cfg.bit_perfect
        if kind == "volume":
            ok, why = audioout.volume_control(bp)
            return ok, tr_text(why) if not ok else self.text
        if kind == "output_format":
            ok, why = audioout.format_control(bp)
            return ok, tr_text(why) if not ok else self._after_value()
        if kind == "dither":
            in_use = player_mod.format_in_use(app.engine.output_info())   # the device's format, not the setting's
            ok, why = audioout.dither_control(app.cfg.output_format, bp, in_use)
            return ok, tr_text(why) if not ok else ""
        if kind == "dsp":  # the note: why FFmpeg refused the chain
            return True, tr_text(dspchain.REFUSED) if app.engine.dsp_error else ""
        if kind in ("replaygain", "eq", "device"):
            cur = self.current()
            shown = dict(self.choices).get(cur, "")
            return True, "" if self.text == shown else self.text
        return True, ""

    def _after_value(self) -> str:
        """The part of the row's text after the value itself ("24-bit. The device has no…")."""
        head = tr(str(self.current()))
        return self.text[len(head):].lstrip(".。 ") if self.text.startswith(head) else ""

    def sync(self) -> None:
        try:
            if not self.frame.winfo_exists():
                return
            cur = self.current()
            ok, note = self.state_of()
            self.enabled = ok
            if self.box is not None:
                if cur not in [v for v, _ in self.choices]:
                    self._fill()
                shown = dict(self.choices).get(cur, str(cur))
                if self.var.get() != shown:
                    self.var.set(shown)
                self.box.configure(state="readonly" if ok else "disabled")
            elif self.check is not None:
                if bool(self.var.get()) != bool(cur):
                    self.var.set(bool(cur))
                self.check.configure(text=tr("On") if cur else tr("Off"), state="normal" if ok else "disabled")
            elif self.shown is not None:
                if self.shown.cget("text") != cur:
                    self.shown.configure(text=cur)
            elif self.slider is not None:
                if abs(self.slider.value - float(cur)) > 1e-9 or self.slider.enabled != ok:
                    self.slider.set(float(cur), enabled=ok)
            if note != self.note.cget("text"):
                self.note.configure(text=note)
            if note and not self.note.winfo_manager():
                self.note.pack(anchor="w", pady=(2, 0))
            elif not note and self.note.winfo_manager():
                self.note.pack_forget()
        except tk.TclError:
            pass


__all__ = ["AudioMixin", "ControlRow", "CONTROLS"]
