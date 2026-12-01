"""Previous, Play/Pause and Next on the Windows taskbar (2.5, docs/player-spec.md "2.5" item 6).

On Windows the player adds a thumbnail toolbar to its taskbar button (the preview that appears
when the pointer rests on the button): Previous, Play or Pause (the icon and tooltip follow the
state) and Next.  Previous and Next are disabled when nothing plays, as in the playback bar, and
the icons are drawn here, white, or black when Windows' light taskbar is in use.

The module has two parts:

* the pure part, the same in the Rust port (`rust/crates/core/src/taskbar.rs`, checked against
  `rust/crates/core/tests/python_taskbar.json` from `rust/tools/gen_taskbar_vectors.py`):
  `buttons()` (the three buttons for the player's state), `decode_command()` (a ``WM_COMMAND``'s
  wParam to the button clicked), `icon_size()`, `icon_rgba()` (the icons as RGBA pixels, made
  from a few convex polygons with 4 x 4 samples per pixel), `icon_bgra()`/`and_mask()` (the two
  bitmaps ``CreateIcon`` takes), `tip_units()` (a tooltip as ``THUMBBUTTON.szTip``) and
  `light_taskbar()`;
* `Taskbar`, which the player asks every tick (`poll()`), and which on Windows (only there)
  wraps the window procedure of the Tk toplevel's frame window (``SetWindowLongPtrW``), adds the
  buttons with ``ITaskbarList3::ThumbBarAddButtons`` when the message "TaskbarButtonCreated"
  arrives (again when it repeats, after Explorer restarted), changes them with
  ``ThumbBarUpdateButtons`` and reports the clicks (``WM_COMMAND`` with ``THBN_CLICKED``).  The
  window procedure only records what arrived; `poll()` acts on it from the Tk loop.  Any failure
  leaves the app without the toolbar and is never shown to the user.  Only ctypes and the
  standard library are used.
"""

from __future__ import annotations

import atexit
import ctypes
import sys
import uuid
from collections import deque
from dataclasses import dataclass
from typing import Deque, List, Optional, Sequence, Tuple

from .i18n import N_, tr

PREVIOUS, PLAY_PAUSE, NEXT = "previous", "play_pause", "next"
ACTIONS = (PREVIOUS, PLAY_PAUSE, NEXT)
#: the buttons' command ids (LOWORD of the WM_COMMAND's wParam)
BUTTON_IDS = {PREVIOUS: 0x7A01, PLAY_PAUSE: 0x7A02, NEXT: 0x7A03}
#: the playback bar's tooltips, so their Japanese too
TOOLTIPS = {"previous": N_("Previous"), "play": N_("Play"), "pause": N_("Pause"), "next": N_("Next")}
ICONS = ("previous", "play", "pause", "next")

WM_COMMAND = 0x0111
WM_SETTINGCHANGE = 0x001A
WM_DPICHANGED = 0x02E0
WM_NCDESTROY = 0x0082
THBN_CLICKED = 0x1800
TASKBAR_CREATED = "TaskbarButtonCreated"
PERSONALIZE_KEY = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
LIGHT_VALUE = "SystemUsesLightTheme"

BASE_DPI = 96
DESIGN = 16      # the shapes are drawn on a 16 x 16 grid
SAMPLES = 4      # 4 x 4 samples per pixel
TIP_UNITS = 260  # THUMBBUTTON.szTip

# the shapes, convex polygons on the 16 x 16 grid (as the playback bar's icons: two
# triangles for Previous and Next); straight edges on whole pixels keep them sharp at 100 %
_NEXT = [[(2.0, 4.0), (8.0, 8.0), (2.0, 12.0)], [(8.0, 4.0), (14.0, 8.0), (8.0, 12.0)]]
SHAPES = {
    "play": [[(5.0, 3.0), (13.0, 8.0), (5.0, 13.0)]],
    "pause": [[(4.0, 3.0), (7.0, 3.0), (7.0, 13.0), (4.0, 13.0)],
              [(9.0, 3.0), (12.0, 3.0), (12.0, 13.0), (9.0, 13.0)]],
    "next": _NEXT,
    "previous": [[(DESIGN - x, y) for x, y in poly] for poly in _NEXT],
}


@dataclass(frozen=True)
class Button:
    action: str    # PREVIOUS, PLAY_PAUSE or NEXT
    id: int        # its command id
    icon: str      # "previous", "play", "pause" or "next"
    tooltip: str   # English; shown with tr()
    enabled: bool


def buttons(has_song: bool, playing: bool) -> Tuple[Button, Button, Button]:
    """The toolbar for the player's state, as the playback bar shows it: Previous and Next
    only while a song is loaded, Play or Pause always."""
    play = "pause" if playing else "play"
    return (Button(PREVIOUS, BUTTON_IDS[PREVIOUS], "previous", TOOLTIPS["previous"], bool(has_song)),
            Button(PLAY_PAUSE, BUTTON_IDS[PLAY_PAUSE], play, TOOLTIPS[play], True),
            Button(NEXT, BUTTON_IDS[NEXT], "next", TOOLTIPS["next"], bool(has_song)))


def command_wparam(button_id: int, code: int = THBN_CLICKED) -> int:
    """MAKEWPARAM(button_id, code), as Windows sends a click on a toolbar button."""
    return ((code & 0xFFFF) << 16) | (button_id & 0xFFFF)


def decode_command(wparam: int) -> Optional[str]:
    """The button a WM_COMMAND's wParam clicked, or None when it is something else (a
    menu's or a control's command is left to the window)."""
    w = int(wparam) & 0xFFFFFFFF
    if (w >> 16) & 0xFFFF != THBN_CLICKED:
        return None
    lo = w & 0xFFFF
    for action, button_id in BUTTON_IDS.items():
        if button_id == lo:
            return action
    return None


def icon_size(dpi: int) -> int:
    """The icons' size in pixels: 16 at 96 DPI (100 %), scaled for the DPI."""
    if dpi <= 0:
        return DESIGN
    return max(DESIGN, min(96, (DESIGN * int(dpi) + BASE_DPI // 2) // BASE_DPI))


def light_taskbar(value) -> bool:
    """`SystemUsesLightTheme` (a DWORD, or None when it is missing): True means the light
    taskbar, so black icons; a missing value means dark."""
    return isinstance(value, int) and not isinstance(value, bool) and value != 0


def _inside(poly: Sequence[Tuple[float, float]], u: float, v: float) -> bool:
    neg = pos = False
    n = len(poly)
    for i in range(n):
        ax, ay = poly[i]
        bx, by = poly[(i + 1) % n]
        c = (bx - ax) * (v - ay) - (by - ay) * (u - ax)
        if c < 0:
            neg = True
        elif c > 0:
            pos = True
        if neg and pos:
            return False
    return True


def icon_rgba(icon: str, size: int, light: bool) -> bytes:
    """The icon as size x size RGBA pixels, rows from the top: white, or black on the light
    taskbar, with the coverage of 4 x 4 samples per pixel as its alpha; transparent pixels
    are 0, 0, 0, 0."""
    shapes = SHAPES[icon]
    rgb = 0 if light else 255
    total = SAMPLES * SAMPLES
    out = bytearray(size * size * 4)
    for py in range(size):
        for px in range(size):
            count = 0
            for j in range(SAMPLES):
                v = (py + (j + 0.5) / SAMPLES) * DESIGN / size
                for i in range(SAMPLES):
                    u = (px + (i + 0.5) / SAMPLES) * DESIGN / size
                    if any(_inside(poly, u, v) for poly in shapes):
                        count += 1
            a = (count * 255 + total // 2) // total
            if a:
                k = (py * size + px) * 4
                out[k:k + 4] = bytes((rgb, rgb, rgb, a))
    return bytes(out)


def icon_bgra(rgba: bytes) -> bytes:
    """RGBA pixels as the BGRA a 32-bit icon bitmap holds."""
    b = bytearray(rgba)
    b[0::4], b[2::4] = rgba[2::4], rgba[0::4]
    return bytes(b)


def and_mask(rgba: bytes, size: int) -> bytes:
    """The icon's monochrome AND mask: one bit per pixel (set where it is fully transparent),
    rows padded to 16 bits as a monochrome bitmap's are."""
    row = (size + 15) // 16 * 2
    out = bytearray(row * size)
    for y in range(size):
        for x in range(size):
            if rgba[(y * size + x) * 4 + 3] == 0:
                out[y * row + x // 8] |= 0x80 >> (x % 8)
    return bytes(out)


def tip_units(text: str) -> List[int]:
    """A tooltip as THUMBBUTTON.szTip holds it: UTF-16 code units, at most 259 and never half
    a surrogate pair, then zeros up to 260."""
    data = text.encode("utf-16-le")
    units = [data[i] | (data[i + 1] << 8) for i in range(0, len(data), 2)]
    if len(units) > TIP_UNITS - 1:
        units = units[:TIP_UNITS - 1]
        if 0xD800 <= units[-1] <= 0xDBFF:
            units = units[:-1]
    return units + [0] * (TIP_UNITS - len(units))


def system_uses_light_taskbar() -> bool:
    """Whether Windows shows its light taskbar (False elsewhere and when it cannot be read)."""
    if sys.platform != "win32":
        return False
    try:
        import winreg

        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, PERSONALIZE_KEY) as key:
            value, _kind = winreg.QueryValueEx(key, LIGHT_VALUE)
    except (OSError, ImportError):
        return False
    return light_taskbar(value)


# ------------------------------------------------------------------ the player's side ---
class Taskbar:
    """The thumbnail toolbar of the player's window.  The player calls `poll()` from its tick
    with its state and acts on the buttons clicked; `close()` before the window goes.  Outside
    Windows nothing is shown, and `poll()` returns only what `click()` put in (tests)."""

    MAX_ATTACHES = 3  # a window Tk made again is attached again, but not for ever

    def __init__(self, root=None):
        self.root = root
        self.events: Deque[tuple] = deque()  # ("click", action), ("created", None), ("look", None)
        self.state: Optional[Tuple[bool, bool]] = None
        self.win: Optional["_ThumbBar"] = None
        self.attaches = 0
        self.closed = False
        self.error = ""  # why the toolbar is not there (for tests and debugging; never shown)

    def click(self, action: str) -> None:
        """As a click on the toolbar's `action` button does."""
        self.events.append(("click", action))

    def buttons(self) -> Tuple[Button, Button, Button]:
        """The buttons as they are (or would be) shown now."""
        has, playing = self.state or (False, False)
        return buttons(has, playing)

    def poll(self, has_song: bool, playing: bool) -> List[str]:
        """Tell the toolbar the player's state; returns the actions clicked since the last poll."""
        self.state = (bool(has_song), bool(playing))
        if sys.platform == "win32" and not self.closed:
            self._attach()
        clicks = []
        while self.events:
            kind, action = self.events.popleft()
            if kind == "click":
                if action in ACTIONS:
                    clicks.append(action)
            elif self.win is not None:
                self._safely(self.win.handle, kind)
        if self.win is not None:
            self._safely(self.win.show, self.state)
        return clicks

    def show(self, has_song: bool, playing: bool) -> None:
        """Show a new state at once (after acting on a click), without taking clicks."""
        self.state = (bool(has_song), bool(playing))
        if self.win is not None:
            self._safely(self.win.show, self.state)

    def _safely(self, fn, *args) -> None:
        """The Windows side never lets an error out: the toolbar goes instead."""
        try:
            fn(*args)
        except Exception as exc:  # noqa: BLE001
            self.error = str(exc) or type(exc).__name__
            win, self.win = self.win, None
            self.attaches = self.MAX_ATTACHES
            try:
                win.close()
            except Exception:  # noqa: BLE001
                pass

    def _attach(self) -> None:
        if self.win is not None and self.win.dead:
            self.win.close()
            self.win = None
        if self.win is not None or self.root is None or self.attaches >= self.MAX_ATTACHES:
            return
        try:
            if not self.root.winfo_ismapped():
                return
            hwnd = _frame_hwnd(self.root)
        except Exception as exc:  # noqa: BLE001 - a destroyed window, or no Win32 at all
            self.error = f"no window: {exc}"
            self.attaches = self.MAX_ATTACHES
            return
        self.attaches += 1
        try:
            self.win = _ThumbBar(hwnd, self.events)
        except Exception as exc:  # noqa: BLE001 - the app simply has no toolbar then
            self.error = str(exc) or type(exc).__name__
            self.win = None

    def close(self) -> None:
        """Take the window procedure back and free the icons (before the window is destroyed)."""
        self.closed = True
        if self.win is not None:
            try:
                self.win.close()
            except Exception:  # noqa: BLE001
                pass
            self.win = None


def tick(app) -> None:
    """The Tk player's hook (`PlayerApp._tick`, every 100 ms): tell the toolbar the state
    and do what a click asked, as the playback bar's buttons do (Previous and Next only while
    a song is loaded, where they are enabled)."""
    bar = app.taskbar
    clicks = bar.poll(app.current is not None, app.engine.playing)
    for action in clicks:
        if action == PLAY_PAUSE:
            app.play_pause()
        elif app.current is None:
            continue  # disabled, as the playback bar's buttons are
        elif action == PREVIOUS:
            app.previous()
        else:
            app.next()
    if clicks:
        bar.show(app.current is not None, app.engine.playing)


# ------------------------------------------------------------------- Windows only ---
_KEEP: list = []  # every window procedure made here lives as long as the process
_LIVE: list = []  # the toolbars whose window procedure is wrapped now


@atexit.register
def _unhook_all() -> None:
    """A window still wrapped when Python ends gets its own procedure back first, so that
    Tk destroying it later never calls into a finished interpreter."""
    for bar in list(_LIVE):
        bar._unhook()

_WPARAM = ctypes.c_size_t
_LPARAM = ctypes.c_ssize_t
_LRESULT = ctypes.c_ssize_t
_HWND = ctypes.c_void_p
_UINT = ctypes.c_uint
_DWORD = ctypes.c_uint32

GWLP_WNDPROC = -4
MSGFLT_ALLOW = 1
COINIT_APARTMENTTHREADED = 0x2
CLSCTX_ALL = 0x17
RPC_E_CHANGED_MODE = -2147417850  # 0x80010106
THB_ICON, THB_TOOLTIP, THB_FLAGS = 0x2, 0x4, 0x8
THBF_ENABLED, THBF_DISABLED = 0x0, 0x1
CLSID_TASKBARLIST = "{56FDF344-FD6D-11d0-958A-006097C9A090}"
IID_ITASKBARLIST3 = "{EA1AFB91-9E28-4B86-90E9-9E9F8A5EEFAF}"
# ITaskbarList3's methods, counted from IUnknown's QueryInterface
_RELEASE, _HRINIT, _ADD_BUTTONS, _UPDATE_BUTTONS = 2, 3, 15, 16


class GUID(ctypes.Structure):
    _fields_ = [("Data1", ctypes.c_uint32), ("Data2", ctypes.c_uint16), ("Data3", ctypes.c_uint16),
                ("Data4", ctypes.c_ubyte * 8)]

    @classmethod
    def parse(cls, text: str) -> "GUID":
        return cls.from_buffer_copy(uuid.UUID(text).bytes_le)


class THUMBBUTTON(ctypes.Structure):
    """shobjidl_core.h's THUMBBUTTON (default packing: 552 bytes on 64-bit Windows)."""
    _fields_ = [("dwMask", _DWORD), ("iId", _UINT), ("iBitmap", _UINT), ("hIcon", ctypes.c_void_p),
                ("szTip", ctypes.c_uint16 * TIP_UNITS), ("dwFlags", _DWORD)]


def _frame_hwnd(root) -> int:
    """The HWND of the Tk toplevel's frame window (the one with the taskbar button)."""
    user32 = ctypes.WinDLL("user32", use_last_error=True)
    user32.GetParent.argtypes = [_HWND]
    user32.GetParent.restype = _HWND
    hwnd = user32.GetParent(int(root.winfo_id()))
    if not hwnd:
        hwnd = int(root.wm_frame(), 16)
    if not hwnd:
        raise OSError("the window has no frame yet")
    return int(hwnd)


def _hr_ok(hr: int) -> bool:
    return hr >= 0


class _ThumbBar:
    """The Windows side: the wrapped window procedure, ITaskbarList3 and the icons."""

    def __init__(self, hwnd: int, events: Deque[tuple]):
        self.hwnd = hwnd
        self.events = events
        self.dead = False      # the window was destroyed
        self.hooked = False
        self.added = False     # the buttons are on the taskbar button
        self.applied: Optional[tuple] = None
        self.state: Tuple[bool, bool] = (False, False)
        self.look: Optional[Tuple[int, bool]] = None
        self.icons: dict = {}
        self.taskbar: Optional[int] = None  # the ITaskbarList3 pointer
        self.com_init = False
        self.apartment: Optional[Tuple[int, int]] = None  # where the taskbar object was made
        self.old: Optional[int] = None
        self.last_error = ""
        self._load()
        self.created_msg = int(self.user32.RegisterWindowMessageW(TASKBAR_CREATED))
        try:
            self._com()
            self._make_icons()
            self._hook()
        except Exception:
            self.close()
            raise
        if self.user32.IsWindowVisible(hwnd):
            self._add()  # the taskbar button may be there already

    # ---- the API ----------------------------------------------------------------
    def _load(self) -> None:
        u = self.user32 = ctypes.WinDLL("user32", use_last_error=True)
        o = self.ole32 = ctypes.WinDLL("ole32", use_last_error=True)
        long_ptr = ctypes.c_ssize_t
        if hasattr(u, "SetWindowLongPtrW"):
            self._set_long, self._get_long = u.SetWindowLongPtrW, u.GetWindowLongPtrW
        else:  # 32-bit Windows has only the LONG versions
            self._set_long, self._get_long = u.SetWindowLongW, u.GetWindowLongW
            long_ptr = ctypes.c_long
        self._set_long.argtypes = [_HWND, ctypes.c_int, long_ptr]
        self._set_long.restype = long_ptr
        self._get_long.argtypes = [_HWND, ctypes.c_int]
        self._get_long.restype = long_ptr
        u.CallWindowProcW.argtypes = [ctypes.c_void_p, _HWND, _UINT, _WPARAM, _LPARAM]
        u.CallWindowProcW.restype = _LRESULT
        u.DefWindowProcW.argtypes = [_HWND, _UINT, _WPARAM, _LPARAM]
        u.DefWindowProcW.restype = _LRESULT
        u.RegisterWindowMessageW.argtypes = [ctypes.c_wchar_p]
        u.RegisterWindowMessageW.restype = _UINT
        u.IsWindowVisible.argtypes = [_HWND]
        u.IsWindowVisible.restype = ctypes.c_int
        u.CreateIcon.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_ubyte, ctypes.c_ubyte,
                                 ctypes.c_char_p, ctypes.c_char_p]
        u.CreateIcon.restype = ctypes.c_void_p
        u.DestroyIcon.argtypes = [ctypes.c_void_p]
        u.DestroyIcon.restype = ctypes.c_int
        self._filter = getattr(u, "ChangeWindowMessageFilterEx", None)  # Windows 7 and newer
        if self._filter is not None:
            self._filter.argtypes = [_HWND, _UINT, _DWORD, ctypes.c_void_p]
            self._filter.restype = ctypes.c_int
        self._dpi = getattr(u, "GetDpiForWindow", None)  # Windows 10 1607 and newer
        if self._dpi is not None:
            self._dpi.argtypes = [_HWND]
            self._dpi.restype = _UINT
        o.CoInitializeEx.argtypes = [ctypes.c_void_p, _DWORD]
        o.CoInitializeEx.restype = ctypes.c_long
        o.CoUninitialize.argtypes = []
        o.CoUninitialize.restype = None
        o.CoCreateInstance.argtypes = [ctypes.POINTER(GUID), ctypes.c_void_p, _DWORD, ctypes.POINTER(GUID),
                                       ctypes.POINTER(ctypes.c_void_p)]
        o.CoCreateInstance.restype = ctypes.c_long
        self._apartment = getattr(o, "CoGetApartmentType", None)  # Windows 7 and newer
        if self._apartment is not None:
            self._apartment.argtypes = [ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int)]
            self._apartment.restype = ctypes.c_long

    def _method(self, index: int, *argtypes):
        """ITaskbarList3's method `index` (its vtable's entry), as a function of its arguments."""
        vtable = ctypes.cast(self.taskbar, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p))).contents
        fn = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, *argtypes)(vtable[index])
        return lambda *args: fn(self.taskbar, *args)

    def _com(self) -> None:
        hr = self.ole32.CoInitializeEx(None, COINIT_APARTMENTTHREADED)
        self.com_init = hr in (0, 1)  # S_OK, S_FALSE: to be undone; RPC_E_CHANGED_MODE: COM is there
        if not _hr_ok(hr) and hr != RPC_E_CHANGED_MODE:
            raise OSError(f"CoInitializeEx failed: 0x{hr & 0xFFFFFFFF:08X}")
        ptr = ctypes.c_void_p()
        hr = self.ole32.CoCreateInstance(ctypes.byref(GUID.parse(CLSID_TASKBARLIST)), None, CLSCTX_ALL,
                                         ctypes.byref(GUID.parse(IID_ITASKBARLIST3)), ctypes.byref(ptr))
        if not _hr_ok(hr) or not ptr.value:
            raise OSError(f"CoCreateInstance(TaskbarList) failed: 0x{hr & 0xFFFFFFFF:08X}")
        self.taskbar = ptr.value
        self.apartment = self._current_apartment()
        hr = self._method(_HRINIT)()
        if not _hr_ok(hr):
            raise OSError(f"ITaskbarList3::HrInit failed: 0x{hr & 0xFFFFFFFF:08X}")

    def _current_apartment(self) -> Optional[Tuple[int, int]]:
        """This thread's COM apartment (type, qualifier), or None when COM is not set up here."""
        if self._apartment is None:
            return None
        kind, qualifier = ctypes.c_int(), ctypes.c_int()
        if self._apartment(ctypes.byref(kind), ctypes.byref(qualifier)) != 0:
            return None
        return kind.value, qualifier.value

    def _com_alive(self) -> bool:
        """False once COM was ended on this thread behind our back (another library's unbalanced
        CoUninitialize, as miniaudio's): the taskbar object went with it, and calling it would
        crash the app.  The pointer is then dropped without a call, and the toolbar made again."""
        if self.taskbar is None or self._apartment is None:
            return self.taskbar is not None
        if self._current_apartment() == self.apartment:
            return True
        self.taskbar = None
        self.com_init = False  # our share of COM was the one taken away
        self.dead = True       # Taskbar._attach() makes the toolbar again
        self.last_error = "COM was ended on the window's thread"
        return False

    def _hook(self) -> None:
        if self._filter is not None:  # an elevated app still hears Explorer and the clicks
            for msg in (self.created_msg, WM_COMMAND):
                self._filter(self.hwnd, msg, MSGFLT_ALLOW, None)
        wndproc = ctypes.WINFUNCTYPE(_LRESULT, _HWND, _UINT, _WPARAM, _LPARAM)
        self.proc = wndproc(self._wndproc)
        _KEEP.append(self.proc)
        self.proc_addr = ctypes.cast(self.proc, ctypes.c_void_p).value
        ctypes.set_last_error(0)
        old = self._set_long(self.hwnd, GWLP_WNDPROC, self.proc_addr)
        if not old:
            raise OSError(f"SetWindowLongPtrW failed: error {ctypes.get_last_error()}")
        self.old = old
        self.hooked = True
        _LIVE.append(self)

    def _unhook(self) -> None:
        if not self.hooked:
            return
        self.hooked = False
        if self in _LIVE:
            _LIVE.remove(self)
        try:
            if self._get_long(self.hwnd, GWLP_WNDPROC) == self.proc_addr:
                self._set_long(self.hwnd, GWLP_WNDPROC, self.old)
            # else another program wrapped ours since: ours stays in its chain and passes
            # everything on (self.hooked is False), and lives in _KEEP
        except Exception:  # noqa: BLE001
            pass

    def _wndproc(self, hwnd, msg, wparam, lparam):
        old = self.old
        try:
            if self.hooked:
                if msg == WM_COMMAND:
                    action = decode_command(wparam)
                    if action is not None:
                        self.events.append(("click", action))
                        return 0
                elif msg == self.created_msg and msg:
                    self.events.append(("created", None))
                elif msg in (WM_SETTINGCHANGE, WM_DPICHANGED):
                    self.events.append(("look", None))
                elif msg == WM_NCDESTROY:
                    self._unhook()
                    self.dead = True
        except Exception:  # noqa: BLE001 - never let an error out of a window procedure
            pass
        if old:
            return self.user32.CallWindowProcW(old, hwnd, msg, wparam, lparam)
        return self.user32.DefWindowProcW(hwnd, msg, wparam, lparam)

    # ---- the toolbar ---------------------------------------------------------------
    def _current_look(self) -> Tuple[int, bool]:
        dpi = 0
        if self._dpi is not None:
            try:
                dpi = int(self._dpi(self.hwnd))
            except Exception:  # noqa: BLE001
                dpi = 0
        return icon_size(dpi or BASE_DPI), system_uses_light_taskbar()

    def _make_icons(self) -> bool:
        """(Re)make the icons for the DPI and the taskbar's colour; True when they changed."""
        look = self._current_look()
        if look == self.look and self.icons:
            return False
        size, light = look
        icons = {}
        for name in ICONS:
            rgba = icon_rgba(name, size, light)
            h = self.user32.CreateIcon(None, size, size, 1, 32, and_mask(rgba, size), icon_bgra(rgba))
            if not h:
                for made in icons.values():
                    self.user32.DestroyIcon(made)
                raise OSError(f"CreateIcon failed: error {ctypes.get_last_error()}")
            icons[name] = h
        self._free_icons()
        self.icons, self.look = icons, look
        return True

    def _free_icons(self) -> None:
        for h in self.icons.values():
            self.user32.DestroyIcon(h)
        self.icons = {}

    def _array(self, state: Tuple[bool, bool]):
        arr = (THUMBBUTTON * 3)()
        for slot, b in zip(arr, buttons(*state)):
            slot.dwMask = THB_ICON | THB_TOOLTIP | THB_FLAGS
            slot.iId = b.id
            slot.hIcon = self.icons[b.icon]
            slot.szTip[:] = tip_units(tr(b.tooltip))
            slot.dwFlags = THBF_ENABLED if b.enabled else THBF_DISABLED
        return arr

    def _wanted(self, state: Tuple[bool, bool]) -> tuple:
        return tuple((b.id, b.icon, tr(b.tooltip), b.enabled) for b in buttons(*state)) + (self.look,)

    def _send(self, index: int, state: Tuple[bool, bool]) -> bool:
        """ThumbBarAddButtons or ThumbBarUpdateButtons (`index`); True when it worked."""
        if not self._com_alive():
            return False
        try:
            arr = self._array(state)
            hr = self._method(index, _HWND, _UINT, ctypes.POINTER(THUMBBUTTON))(self.hwnd, 3, arr)
        except Exception as exc:  # noqa: BLE001
            self.last_error = str(exc)
            return False
        if not _hr_ok(hr):
            self.last_error = f"0x{hr & 0xFFFFFFFF:08X}"
        return _hr_ok(hr)

    def _add(self) -> None:
        """Put the buttons on the taskbar button (after it was made, or made again)."""
        if self.taskbar is None or self.dead:
            return
        if self._send(_ADD_BUTTONS, self.state) or self._send(_UPDATE_BUTTONS, self.state):
            self.added = True
            self.applied = self._wanted(self.state)

    def handle(self, kind: str) -> None:
        if kind == "created":
            self._add()
        elif kind == "look":
            try:
                if self._make_icons():
                    self.applied = None  # shown again with the new icons
            except Exception:  # noqa: BLE001
                pass

    def show(self, state: Tuple[bool, bool]) -> None:
        self.state = state
        if not self.added or self.dead or self.taskbar is None:
            return
        want = self._wanted(state)
        if want != self.applied and self._send(_UPDATE_BUTTONS, state):
            self.applied = want

    def close(self) -> None:
        self._unhook()
        self._free_icons()
        if self._com_alive():
            try:
                self._method(_RELEASE)()
            except Exception:  # noqa: BLE001
                pass
            self.taskbar = None
        if self.com_init:
            self.com_init = False
            self.ole32.CoUninitialize()
