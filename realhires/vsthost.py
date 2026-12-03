"""VST 2.4 effect plugins in the player (2.5, docs/player-spec.md "11c. VST adapter").

A host for VST 2.4 effect plugins (64-bit ``.dll`` files on Windows, ``.so`` files on
Linux, ``.vst`` bundles and ``.dylib`` files on macOS, for the processor the app runs on).
It is written for this project against the plugin ABI as plugins and hosts use it: the
layout of the plugin's structure (`AEffect` below, with our own field names), its entry
point (``VSTPluginMain``, or ``main``/``main_macho`` of older plugins), the dispatcher's
opcodes, ``setParameter``/``getParameter`` and ``processReplacing``, and a host callback
that answers the questions a plugin asks (`_host()`).  No part of Steinberg's SDK is used
or copied.  VST is a trademark of Steinberg Media Technologies GmbH (`TRADEMARK`).

* **The check runs in another process.**  A plugin is native code, so before one is
  added `probe()` starts this module (or the frozen app, `PROBE_ARG`) as a process of its
  own (`probe_command()`), which loads the plugin, checks it (`probe_here()`: the file
  and its processor (`check_binary()`), the entry point, the ``'VstP'`` mark, an effect
  and not an instrument or a shell, stereo input and output, ``processReplacing``, and
  finite samples from a block of noise), reads its name, vendor, parameters (names,
  value texts and labels) and whether it keeps a chunk, and writes the answer as JSON.
  A check that crashes, hangs (`PROBE_TIMEOUT_S`) or fails gives a full sentence, and
  the plugin is never added; only a plugin that passed is loaded into the app.  A plugin
  whose file has changed since it was checked (`stamp()`) is checked again before it is
  loaded (`Rack.load()`), and a start that never finished loading the plugins
  (`LoadGuard`) switches them off.
* **Processing** (`Rack`): the plugins that are on, in their order, process 32-bit float
  stereo blocks of the decoded stream in the engine's decode thread, after FFmpeg's
  chain, in blocks of at most `BLOCK_FRAMES` frames; a new rate suspends a plugin, sets
  the rate and block size and resumes it (`Plugin.set_rate()`); a new song or a seek
  keeps them.  Every call into a plugin goes through the rack's lock, so a plugin is
  never called from two threads at once (the decode thread processes, the window reads
  and sets parameters).
* **State** (``player.json`` ``dsp.vst``, cleaned by `dspchain.clean_vst()`): a list of
  ``{path, on, params, chunk, name, vendor, stamp}``: the parameter values (0..1), the
  plugin's own chunk in base64 when it keeps one, and the size and time of the file when
  it was checked.

The Rust version (``rust/crates/core/src/vsthost.rs``) gives the same answers (vectors
``python_vsthost.json`` from ``rust/tools/gen_vst_vectors.py``).
"""

from __future__ import annotations

import base64
import ctypes
import json
import os
import platform
import struct
import subprocess
import sys
import tempfile
import threading
from typing import Callable, Dict, List, Optional, Tuple

import numpy as np

from . import APP_NAME, __version__
from . import dspchain

PROBE_ARG = "--vst-probe"            # the frozen app (and this module) run the check with it
PROBE_TIMEOUT_S = 30.0               # a check that takes longer is refused
BLOCK_FRAMES = 512                   # the most frames a plugin is given at once (effSetBlockSize)
PROBE_RATE = 44100
TEST_FRAMES = 2048                   # the check processes this much noise
MAX_PARAMS = dspchain.MAX_VST_PARAMS  # parameters read and kept per plugin
MAX_DECLARED_PARAMS = 100000         # a plugin claiming more is broken
MAX_CHUNK_BYTES = dspchain.MAX_VST_CHUNK * 3 // 4
TEXT_BYTES = 256                     # the buffer a plugin writes a text into
NAME_CHARS = 64

MAGIC = 0x56737450                   # 'VstP'
HOST_VERSION = 2400                  # the VST version the host speaks
HOST_VENDOR = "SU2H1"

# the dispatcher's opcodes (what the host asks a plugin)
OP_OPEN = 0
OP_CLOSE = 1
OP_GET_PARAM_LABEL = 6
OP_GET_PARAM_DISPLAY = 7
OP_GET_PARAM_NAME = 8
OP_SET_SAMPLE_RATE = 10
OP_SET_BLOCK_SIZE = 11
OP_MAINS_CHANGED = 12
OP_GET_CHUNK = 23
OP_SET_CHUNK = 24
OP_GET_PLUG_CATEGORY = 35
OP_GET_EFFECT_NAME = 45
OP_GET_VENDOR_STRING = 47
OP_GET_PRODUCT_STRING = 48
OP_GET_VENDOR_VERSION = 49
OP_GET_VST_VERSION = 58
OP_START_PROCESS = 71
OP_STOP_PROCESS = 72

# the host callback's opcodes (what a plugin asks the host)
HOST_GET_VERSION = 1
HOST_GET_SAMPLE_RATE = 16
HOST_GET_BLOCK_SIZE = 17
HOST_GET_PROCESS_LEVEL = 23
HOST_GET_AUTOMATION_STATE = 24
HOST_GET_VENDOR_STRING = 32
HOST_GET_PRODUCT_STRING = 33
HOST_GET_VENDOR_VERSION = 34
HOST_GET_LANGUAGE = 38

FLAG_HAS_EDITOR = 1 << 0
FLAG_CAN_REPLACING = 1 << 4
FLAG_PROGRAM_CHUNKS = 1 << 5
FLAG_IS_SYNTH = 1 << 8
CATEGORY_SYNTH = 2
CATEGORY_SHELL = 10
CATEGORY_GENERATOR = 11
LEVEL_USER = 1                       # asked from the window's thread
LEVEL_REALTIME = 2                   # asked while processing (the decode thread)
AUTOMATION_OFF = 1
LANGUAGE_ENGLISH = 1

# ----------------------------------------------------------------- texts ---
QUESTION = "A VST plugin is a program. Only add plugins you trust."
TRADEMARK = "VST is a trademark of Steinberg Media Technologies GmbH."
NOTE = ("VST 2.4 effect plugins can be added (64-bit, for this computer's processor); they run after the DSP "
        "chain, in their order. VST3 plugins and instruments are not supported, and a plugin's own window is not "
        "opened: its settings are shown here.")
NOT_FOUND = "The plugin file {file} could not be found."
VST3 = "VST3 plugins are not supported: the player can use VST 2 effect plugins only."
WRONG_FILE = {
    "windows": "This is not a VST plugin file: on Windows a VST 2 plugin is a .dll file.",
    "macos": "This is not a VST plugin file: on macOS a VST 2 plugin is a .vst bundle or a .dylib file.",
    "linux": "This is not a VST plugin file: on Linux a VST 2 plugin is a .so file.",
}
NOT_A_LIBRARY = "This file is not a program library for {system}, so it cannot be a VST plugin."
WRONG_ARCH = "This plugin is made for {arch}, but the player runs on {app}: it needs a plugin made for {app}."
NO_BUNDLE_BINARY = "This .vst bundle holds no plugin program."
LOAD_FAILED = "The plugin could not be loaded: {error}"
NO_ENTRY = "This file is not a VST 2 plugin: it has no VSTPluginMain entry point."
NO_EFFECT = "The plugin did not start: its entry point gave nothing back."
BAD_MAGIC = "This file is not a VST 2 plugin: its entry point did not give back a VST plugin."
INSTRUMENT = "This plugin is an instrument, not an effect; the player can only use effect plugins."
SHELL = "This plugin is a shell holding several plugins, which the player cannot use."
CHANNELS = ("The player needs an effect with stereo input and output, but this plugin has {inputs} in and "
            "{outputs} out.")
NO_REPLACING = "This plugin cannot process audio the way VST 2.4 hosts ask it to (processReplacing)."
BROKEN_PARAMS = "This plugin says it has {count} parameters, which no plugin has."
BAD_SAMPLES = "The plugin gave invalid samples (not numbers) when it was tried."
CRASHED = "The plugin crashed while it was being checked, so it was not added."
HUNG = "The plugin did not finish its check within {seconds} seconds, so it was not added."
PROBE_FAILED = "The plugin could not be checked: {error}"
NO_ANSWER = "The check of the plugin ended without an answer, so it was not added."
TOO_MANY = "You can add at most 16 VST plugins."
SHOWN_NOT_FOUND = "{name} (not found)"
SHOWN_FAILED = "{name} (not loaded)"
VST_ON = "VST plugins are on ({names}), so the samples are changed."
GUARD_OFF = ("The player closed while it was loading VST plugins last time, so they were switched off. Switch on "
             "only the plugins you trust.")
FIXED_MESSAGES = (QUESTION, TRADEMARK, NOTE, VST3, NO_BUNDLE_BINARY, NO_ENTRY, NO_EFFECT, BAD_MAGIC, INSTRUMENT,
                  SHELL, NO_REPLACING, BAD_SAMPLES, CRASHED, NO_ANSWER, TOO_MANY, GUARD_OFF) + tuple(WRONG_FILE.values())

SYSTEM_NAMES = {"windows": "Windows", "macos": "macOS", "linux": "Linux"}
ARCH_NAMES = {"x86": "32-bit x86", "x86_64": "64-bit x86 (x64)", "arm64": "64-bit ARM", "arm": "32-bit ARM",
              "other": "another processor"}
SUFFIXES = {"windows": (".dll",), "macos": (".vst", ".dylib"), "linux": (".so",)}


class VstError(Exception):
    """A plugin cannot be used; the message is a full sentence (English, as the core's texts)."""


# ------------------------------------------------------- the file and its processor ---
def app_system() -> str:
    if sys.platform.startswith("win"):
        return "windows"
    return "macos" if sys.platform == "darwin" else "linux"


def app_machine() -> str:
    """The processor this Python runs on, as `check_binary()` names it."""
    m = platform.machine().lower()
    bits = struct.calcsize("P") * 8
    if m in ("x86_64", "amd64", "x64", "i386", "i686", "x86"):
        return "x86_64" if bits == 64 else "x86"
    if m in ("arm64", "aarch64", "armv8l", "arm64e"):
        return "arm64" if bits == 64 else "arm"
    if m.startswith("arm"):
        return "arm"
    return m or "other"


_PE_MACHINES = {0x14C: "x86", 0x8664: "x86_64", 0xAA64: "arm64", 0x1C0: "arm", 0x1C4: "arm"}
_ELF_MACHINES = {3: "x86", 62: "x86_64", 183: "arm64", 40: "arm"}
_MACHO_CPUS = {7: "x86", 0x01000007: "x86_64", 12: "arm", 0x0100000C: "arm64"}


def binary_kind(data: bytes) -> Tuple[Optional[str], List[str]]:
    """What program library the first bytes of a file are: ("windows" | "linux" | "macos",
    its processors), or (None, []) when it is none of them."""
    try:
        if data[:2] == b"MZ" and len(data) >= 0x40:
            pe = struct.unpack_from("<I", data, 0x3C)[0]
            if data[pe:pe + 4] == b"PE\0\0":
                machine = struct.unpack_from("<H", data, pe + 4)[0]
                return "windows", [_PE_MACHINES.get(machine, "other")]
            return None, []
        if data[:4] == b"\x7fELF" and len(data) >= 20:
            order = "<" if data[5] == 1 else ">"
            machine = struct.unpack_from(order + "H", data, 18)[0]
            return "linux", [_ELF_MACHINES.get(machine, "other")]
        magic = struct.unpack_from("<I", data, 0)[0] if len(data) >= 8 else 0
        if magic in (0xFEEDFACF, 0xFEEDFACE):
            return "macos", [_MACHO_CPUS.get(struct.unpack_from("<i", data, 4)[0], "other")]
        if data[:4] in (b"\xca\xfe\xba\xbe", b"\xca\xfe\xba\xbf"):
            wide = data[3] == 0xBF
            count = struct.unpack_from(">I", data, 4)[0]
            if count > 30:  # (a Java class file starts with the same four bytes)
                return None, []
            size = 32 if wide else 20
            cpus = []
            for i in range(count):
                cpu = struct.unpack_from(">i", data, 8 + i * size)[0]
                cpus.append(_MACHO_CPUS.get(cpu, "other"))
            return "macos", cpus
    except (struct.error, IndexError):
        pass
    return None, []


def check_binary(data: bytes, system: Optional[str] = None, machine: Optional[str] = None) -> str:
    """Why the file whose first bytes are `data` cannot be a plugin of this app ('' when it
    can): a library of another system, or for another processor."""
    system = system or app_system()
    machine = machine or app_machine()
    kind, cpus = binary_kind(data)
    if kind != system:
        return NOT_A_LIBRARY.format(system=SYSTEM_NAMES.get(system, system))
    if machine in cpus:
        return ""
    arch = cpus[0] if cpus else "other"
    return WRONG_ARCH.format(arch=ARCH_NAMES.get(arch, ARCH_NAMES["other"]),
                             app=ARCH_NAMES.get(machine, ARCH_NAMES["other"]))


def file_name(path: str) -> str:
    return os.path.basename(os.path.normpath(path)) or path


def check_name(path: str, system: Optional[str] = None) -> str:
    """Why `path` is not the name of a plugin file of this system ('' when it is)."""
    system = system or app_system()
    low = os.path.normpath(path).lower()
    if low.endswith(".vst3"):
        return VST3
    if not low.endswith(SUFFIXES.get(system, ())):
        return WRONG_FILE.get(system, WRONG_FILE["linux"])
    return ""


def bundle_binary(path: str) -> str:
    """The program of a macOS .vst bundle (Contents/MacOS/<CFBundleExecutable>, else the
    first file there), or `path` itself when it is a file."""
    if not os.path.isdir(path):
        return path
    macos = os.path.join(path, "Contents", "MacOS")
    name = ""
    try:
        import plistlib

        with open(os.path.join(path, "Contents", "Info.plist"), "rb") as f:
            name = str(plistlib.load(f).get("CFBundleExecutable") or "")
    except Exception:  # noqa: BLE001 - no Info.plist, or one that cannot be read
        name = ""
    if name and os.path.isfile(os.path.join(macos, name)):
        return os.path.join(macos, name)
    try:
        files = sorted(f for f in os.listdir(macos) if os.path.isfile(os.path.join(macos, f)))
    except OSError:
        files = []
    if not files:
        raise VstError(NO_BUNDLE_BINARY)
    return os.path.join(macos, files[0])


def stamp(path: str) -> List[int]:
    """The size and modification time (ns) of a plugin's program ([] when it cannot be read):
    a plugin whose stamp differs from the one it was checked with is checked again."""
    try:
        st = os.stat(bundle_binary(path))
        return [int(st.st_size), int(st.st_mtime_ns)]
    except (OSError, VstError):
        return []


def check_file(path: str) -> str:
    """Why `path` cannot be a plugin of this app, from its name and first bytes ('' when it
    may be one; loading it tells the rest)."""
    if not os.path.exists(path):
        return NOT_FOUND.format(file=file_name(path))
    why = check_name(path)
    if why:
        return why
    try:
        binary = bundle_binary(path)
        with open(binary, "rb") as f:
            head = f.read(65536)
    except VstError as exc:
        return str(exc)
    except OSError as exc:
        return LOAD_FAILED.format(error=exc)
    return check_binary(head)


# ------------------------------------------------------------------- the ABI ---
_INTPTR = ctypes.c_ssize_t
HOSTFN = ctypes.CFUNCTYPE(_INTPTR, ctypes.c_void_p, ctypes.c_int32, ctypes.c_int32, _INTPTR, ctypes.c_void_p,
                          ctypes.c_float)
DISPATCHFN = ctypes.CFUNCTYPE(_INTPTR, ctypes.c_void_p, ctypes.c_int32, ctypes.c_int32, _INTPTR, ctypes.c_void_p,
                              ctypes.c_float)
PROCESSFN = ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.POINTER(ctypes.POINTER(ctypes.c_float)),
                             ctypes.POINTER(ctypes.POINTER(ctypes.c_float)), ctypes.c_int32)
SETPARAMFN = ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_int32, ctypes.c_float)
GETPARAMFN = ctypes.CFUNCTYPE(ctypes.c_float, ctypes.c_void_p, ctypes.c_int32)
ENTRYFN = ctypes.CFUNCTYPE(ctypes.c_void_p, HOSTFN)


class AEffect(ctypes.Structure):
    """The plugin's structure, as the 64-bit ABI lays it out (natural alignment; the field
    names are ours)."""
    _fields_ = [
        ("magic", ctypes.c_int32),
        ("dispatcher", DISPATCHFN),
        ("process", ctypes.c_void_p),           # the old accumulating process (never called)
        ("set_parameter", SETPARAMFN),
        ("get_parameter", GETPARAMFN),
        ("num_programs", ctypes.c_int32),
        ("num_params", ctypes.c_int32),
        ("num_inputs", ctypes.c_int32),
        ("num_outputs", ctypes.c_int32),
        ("flags", ctypes.c_int32),
        ("host_1", _INTPTR),                    # reserved for the host: our key of the plugin
        ("host_2", _INTPTR),
        ("initial_delay", ctypes.c_int32),
        ("old_1", ctypes.c_int32),
        ("old_2", ctypes.c_int32),
        ("old_ratio", ctypes.c_float),
        ("object", ctypes.c_void_p),
        ("user", ctypes.c_void_p),
        ("unique_id", ctypes.c_int32),
        ("version", ctypes.c_int32),
        ("process_replacing", PROCESSFN),
        ("process_double_replacing", ctypes.c_void_p),
        ("future", ctypes.c_char * 56),
    ]


_LOCAL = threading.local()               # .processing: the thread is in processReplacing
_PLUGINS: Dict[int, "Plugin"] = {}       # our key (AEffect.host_1) → the plugin
_LIBS: List[ctypes.CDLL] = []            # loaded libraries stay loaded (unloading crashes some plugins)
_KEYS = [0]
_REG = threading.Lock()


def vendor_version() -> int:
    """The app's version as a number ("2.5.0" → 2500)."""
    parts = (__version__.split(".") + ["0", "0", "0"])[:3]
    try:
        return int(parts[0]) * 1000 + int(parts[1]) * 100 + int(parts[2])
    except ValueError:
        return 0


def _copy_text(ptr, text: str, room: int) -> None:
    if ptr:
        data = text.encode("utf-8")[:room - 1] + b"\0"
        ctypes.memmove(ptr, data, len(data))


def _host_answer(effect, opcode: int, index: int, value: int, ptr, opt: float) -> int:
    plugin = None
    if effect:
        key = AEffect.from_address(effect).host_1
        plugin = _PLUGINS.get(key)
    if opcode == HOST_GET_VERSION:
        return HOST_VERSION
    if opcode == HOST_GET_SAMPLE_RATE:
        return int(plugin.rate if plugin is not None else PROBE_RATE)
    if opcode == HOST_GET_BLOCK_SIZE:
        return BLOCK_FRAMES
    if opcode == HOST_GET_PROCESS_LEVEL:
        return LEVEL_REALTIME if getattr(_LOCAL, "processing", False) else LEVEL_USER
    if opcode == HOST_GET_AUTOMATION_STATE:
        return AUTOMATION_OFF
    if opcode == HOST_GET_VENDOR_STRING:
        _copy_text(ptr, HOST_VENDOR, 64)
        return 1
    if opcode == HOST_GET_PRODUCT_STRING:
        _copy_text(ptr, APP_NAME, 64)
        return 1
    if opcode == HOST_GET_VENDOR_VERSION:
        return vendor_version()
    if opcode == HOST_GET_LANGUAGE:
        return LANGUAGE_ENGLISH
    return 0


def _host(effect, opcode, index, value, ptr, opt):
    try:
        return _host_answer(effect, opcode, index, value, ptr, opt)
    except Exception:  # noqa: BLE001 - never raise into a plugin
        return 0


_HOST = HOSTFN(_host)  # (kept alive for as long as the program runs)


def _text(raw: bytes, limit: int = NAME_CHARS) -> str:
    raw = raw.split(b"\0", 1)[0]
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        text = raw.decode("latin-1")
    return " ".join(text.split())[:limit].rstrip()


def _load_library(binary: str) -> ctypes.CDLL:
    try:
        if os.name == "nt":
            # the plugin's folder is searched for the libraries it needs
            lib = ctypes.CDLL(binary, winmode=0x00000100 | 0x00001000)  # LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | DEFAULT_DIRS
        else:
            lib = ctypes.CDLL(binary)
    except OSError as exc:
        raise VstError(LOAD_FAILED.format(error=" ".join(str(exc).split()) or type(exc).__name__)) from None
    _LIBS.append(lib)
    return lib


def _entry(lib: ctypes.CDLL):
    for name in ("VSTPluginMain", "main", "main_macho"):
        try:
            fn = getattr(lib, name)
        except AttributeError:
            continue
        return ENTRYFN(ctypes.cast(fn, ctypes.c_void_p).value)
    raise VstError(NO_ENTRY)


class Plugin:
    """One loaded plugin (in this process).  Not thread-safe by itself: `Rack` calls it
    under its lock."""

    def __init__(self, path: str, rate: float = PROBE_RATE):
        self.path = path
        self.binary = os.path.abspath(bundle_binary(path))   # (a bare name would be looked for elsewhere)
        self.rate = float(rate)
        self.running = False
        self.closed = False
        lib = _load_library(self.binary)
        entry = _entry(lib)
        address = entry(_HOST)
        if not address:
            raise VstError(NO_EFFECT)
        self.effect = AEffect.from_address(address)
        if self.effect.magic != MAGIC:
            raise VstError(BAD_MAGIC)
        with _REG:
            _KEYS[0] += 1
            self.key = _KEYS[0]
            _PLUGINS[self.key] = self
        self.effect.host_1 = self.key
        self.address = address
        self.dispatch(OP_OPEN)
        self.dispatch(OP_SET_SAMPLE_RATE, opt=self.rate)
        self.dispatch(OP_SET_BLOCK_SIZE, value=BLOCK_FRAMES)
        n_in, n_out = max(self.effect.num_inputs, 0), max(self.effect.num_outputs, 0)
        self.inputs, self.outputs = n_in, n_out
        self._ins = np.zeros((max(n_in, 2), BLOCK_FRAMES), np.float32)
        self._outs = np.zeros((max(n_out, 2), BLOCK_FRAMES), np.float32)
        ptr = ctypes.POINTER(ctypes.c_float)
        self._in_ptrs = (ptr * max(n_in, 1))(*[self._ins[i].ctypes.data_as(ptr) for i in range(max(n_in, 1))])
        self._out_ptrs = (ptr * max(n_out, 1))(*[self._outs[i].ctypes.data_as(ptr) for i in range(max(n_out, 1))])

    # ---- calls -------------------------------------------------------------
    def dispatch(self, op: int, index: int = 0, value: int = 0, ptr=None, opt: float = 0.0) -> int:
        return int(self.effect.dispatcher(self.address, op, index, value, ptr, opt))

    def text(self, op: int, index: int = 0, limit: int = NAME_CHARS) -> str:
        buf = ctypes.create_string_buffer(TEXT_BYTES)
        self.dispatch(op, index, 0, buf, 0.0)
        return _text(buf.raw, limit)

    @property
    def num_params(self) -> int:
        return int(self.effect.num_params)

    def param_count(self) -> int:
        return max(0, min(self.num_params, MAX_PARAMS))

    def get_param(self, i: int) -> float:
        return float(self.effect.get_parameter(self.address, i))

    def set_param(self, i: int, value: float) -> None:
        self.effect.set_parameter(self.address, i, min(max(float(value), 0.0), 1.0))

    def param(self, i: int) -> dict:
        return {"name": self.text(OP_GET_PARAM_NAME, i, 32) or f"Parameter {i + 1}",
                "label": self.text(OP_GET_PARAM_LABEL, i, 16),
                "display": self.text(OP_GET_PARAM_DISPLAY, i, 32),
                "value": self.get_param(i)}

    def params(self) -> List[float]:
        return [self.get_param(i) for i in range(self.param_count())]

    @property
    def has_chunk(self) -> bool:
        return bool(self.effect.flags & FLAG_PROGRAM_CHUNKS)

    def get_chunk(self) -> Optional[bytes]:
        if not self.has_chunk:
            return None
        where = ctypes.c_void_p()
        size = self.dispatch(OP_GET_CHUNK, 0, 0, ctypes.byref(where), 0.0)
        if size <= 0 or not where.value or size > MAX_CHUNK_BYTES:
            return None
        return ctypes.string_at(where.value, size)

    def set_chunk(self, data: bytes) -> None:
        if not self.has_chunk or not data:
            return
        buf = ctypes.create_string_buffer(data, len(data))
        self.dispatch(OP_SET_CHUNK, 0, len(data), buf, 0.0)

    def info(self) -> dict:
        """What the check reports and the DSP Manager shows."""
        e = self.effect
        name = self.text(OP_GET_EFFECT_NAME) or self.text(OP_GET_PRODUCT_STRING) or \
            os.path.splitext(file_name(self.path))[0]
        return {"ok": True, "name": name, "vendor": self.text(OP_GET_VENDOR_STRING),
                "product": self.text(OP_GET_PRODUCT_STRING), "version": int(self.dispatch(OP_GET_VENDOR_VERSION)),
                "vst_version": int(self.dispatch(OP_GET_VST_VERSION)), "unique_id": int(e.unique_id),
                "inputs": int(e.num_inputs), "outputs": int(e.num_outputs),
                "category": int(self.dispatch(OP_GET_PLUG_CATEGORY)), "chunk": self.has_chunk,
                "editor": bool(e.flags & FLAG_HAS_EDITOR), "params": [self.param(i) for i in range(self.param_count())]}

    def refusal(self) -> str:
        """Why this plugin cannot be used ('' when it can)."""
        e = self.effect
        category = self.dispatch(OP_GET_PLUG_CATEGORY)
        if e.flags & FLAG_IS_SYNTH or category in (CATEGORY_SYNTH, CATEGORY_GENERATOR):
            return INSTRUMENT
        if category == CATEGORY_SHELL:
            return SHELL
        if e.num_inputs < 2 or e.num_outputs < 2:
            return CHANNELS.format(inputs=int(e.num_inputs), outputs=int(e.num_outputs))
        if not e.flags & FLAG_CAN_REPLACING or not e.process_replacing:
            return NO_REPLACING
        if not 0 <= e.num_params <= MAX_DECLARED_PARAMS:
            return BROKEN_PARAMS.format(count=int(e.num_params))
        return ""

    # ---- running -----------------------------------------------------------
    def resume(self) -> None:
        if not self.running:
            self.dispatch(OP_MAINS_CHANGED, value=1)
            self.dispatch(OP_START_PROCESS)
            self.running = True

    def suspend(self) -> None:
        if self.running:
            self.dispatch(OP_STOP_PROCESS)
            self.dispatch(OP_MAINS_CHANGED, value=0)
            self.running = False

    def set_rate(self, rate: float) -> None:
        """A new sample rate: suspended, told the rate and the block size, resumed."""
        rate = float(rate)
        if rate == self.rate or rate <= 0:
            return
        was = self.running
        self.suspend()
        self.rate = rate
        self.dispatch(OP_SET_SAMPLE_RATE, opt=rate)
        self.dispatch(OP_SET_BLOCK_SIZE, value=BLOCK_FRAMES)
        if was:
            self.resume()

    def process(self, x: np.ndarray) -> np.ndarray:
        """Float32 stereo frames (n, 2) through the plugin, in blocks of at most BLOCK_FRAMES."""
        self.resume()
        y = np.empty((len(x), 2), np.float32)
        fn = self.effect.process_replacing
        n_in = self.inputs
        _LOCAL.processing = True
        try:
            for a in range(0, len(x), BLOCK_FRAMES):
                b = min(a + BLOCK_FRAMES, len(x))
                m = b - a
                self._ins[:, :m] = 0.0
                self._ins[0, :m] = x[a:b, 0]
                if n_in > 1:
                    self._ins[1, :m] = x[a:b, 1]
                self._outs[:, :m] = 0.0
                fn(self.address, self._in_ptrs, self._out_ptrs, m)
                y[a:b, 0] = self._outs[0, :m]
                y[a:b, 1] = self._outs[1, :m]
        finally:
            _LOCAL.processing = False
        return y

    def close(self) -> None:
        if self.closed:
            return
        self.closed = True
        try:
            self.suspend()
            self.dispatch(OP_CLOSE)  # the plugin frees itself
        finally:
            with _REG:
                _PLUGINS.pop(self.key, None)


# --------------------------------------------------------------- the check ---
def probe_here(path: str) -> dict:
    """Load `path` in this process and check it (raises VstError with the reason).  Run in a
    process of its own (`probe()`), never in the app."""
    why = check_file(path)
    if why:
        raise VstError(why)
    plugin = Plugin(path)
    try:
        why = plugin.refusal()
        if why:
            raise VstError(why)
        info = plugin.info()
        rng = np.random.default_rng(1)
        noise = (rng.random((TEST_FRAMES, 2), dtype=np.float32) - 0.5)
        out = plugin.process(noise)
        if not np.all(np.isfinite(out)):
            raise VstError(BAD_SAMPLES)
        return info
    finally:
        plugin.close()


def probe_json(path: str) -> dict:
    try:
        return probe_here(path)
    except VstError as exc:
        return {"ok": False, "reason": str(exc)}


def _quiet_crashes() -> None:
    """A crashing plugin ends the check without a Windows error box."""
    if os.name == "nt":
        try:
            ctypes.windll.kernel32.SetErrorMode(0x0001 | 0x0002 | 0x8000)
        except Exception:  # noqa: BLE001
            pass


def probe_main(argv: List[str]) -> int:
    """The check's process: ``<plugin> <answer file>``; writes the answer (JSON)."""
    if len(argv) != 2:
        print(f"usage: {PROBE_ARG} PLUGIN ANSWER.json", file=sys.stderr)
        return 2
    _quiet_crashes()
    answer = probe_json(argv[0])
    with open(argv[1], "w", encoding="utf-8") as f:
        json.dump(answer, f, ensure_ascii=False)
    return 0 if answer.get("ok") else 3


def probe_command(plugin: str, answer: str) -> List[str]:
    """How the check is started: the frozen app with `PROBE_ARG`, else this Python running
    this module."""
    if getattr(sys, "frozen", False):
        return [sys.executable, PROBE_ARG, plugin, answer]
    return [sys.executable, "-m", "realhires.vsthost", plugin, answer]


def probe_env() -> dict:
    from .probe import external_env

    env = external_env()
    if getattr(sys, "frozen", False):
        env["PYINSTALLER_RESET_ENVIRONMENT"] = "1"   # a program of its own, not a child of the app
    else:
        root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        env["PYTHONPATH"] = os.pathsep.join([root] + [p for p in [env.get("PYTHONPATH", "")] if p])
    return env


def probe(path: str, timeout: float = PROBE_TIMEOUT_S, command: Optional[Callable[[str, str], List[str]]] = None) -> dict:
    """Check `path` in a process of its own: its information (`Plugin.info()`), or VstError
    with the reason when it fails, crashes or does not finish within `timeout` seconds.
    Every check is written to the log (2.6, item 12)."""
    from . import applog

    try:
        data = _probe(path, timeout, command)
    except VstError as exc:
        applog.warning("vst", f"The VST plugin {path} did not pass the check: {exc}")
        raise
    applog.info("vst", f"The VST plugin {path} passed the check: {data.get('name') or '?'} by "
                       f"{data.get('vendor') or '?'}")
    return data


def _probe(path: str, timeout: float, command: Optional[Callable[[str, str], List[str]]]) -> dict:
    why = check_file(path)
    if why:
        raise VstError(why)
    fd, answer = tempfile.mkstemp(prefix="realhires-vst-", suffix=".json")
    os.close(fd)
    os.remove(answer)
    kw: dict = {}
    if os.name == "nt":
        kw["creationflags"] = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)
    try:
        try:
            proc = subprocess.Popen((command or probe_command)(os.path.abspath(path), answer), stdin=subprocess.DEVNULL,
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=probe_env(), **kw)
        except OSError as exc:
            raise VstError(PROBE_FAILED.format(error=exc)) from None
        try:
            rc = proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
            raise VstError(HUNG.format(seconds=int(round(timeout)))) from None
        try:
            with open(answer, encoding="utf-8") as f:
                data = json.load(f)
        except (OSError, ValueError):
            data = None
        if not isinstance(data, dict):
            raise VstError(CRASHED if rc != 0 else NO_ANSWER)
        if not data.get("ok"):
            raise VstError(str(data.get("reason") or NO_ANSWER))
        return data
    finally:
        try:
            os.remove(answer)
        except OSError:
            pass


# ------------------------------------------------------------- the state ---
def encode_chunk(data: Optional[bytes]) -> Optional[str]:
    return base64.b64encode(data).decode("ascii") if data else None


def decode_chunk(text: Optional[str]) -> Optional[bytes]:
    if not text:
        return None
    try:
        return base64.b64decode(text, validate=True)
    except (ValueError, TypeError):
        return None


def new_entry(path: str, info: dict) -> dict:
    """The ``dsp.vst`` entry of a plugin that passed its check (`probe()`)."""
    path = os.fspath(path)
    return dspchain.clean_vst([{"path": path, "on": True, "params": [p["value"] for p in info.get("params", [])],
                                "chunk": None, "name": info.get("name", ""), "vendor": info.get("vendor", ""),
                                "stamp": stamp(path)}])[0]


def shown_name(entry: dict) -> str:
    return entry.get("name") or os.path.splitext(file_name(entry.get("path", "")))[0]


def on_text(names: List[str]) -> str:
    """The Bit-perfect line's sentence about the plugins that are on ('' when none is)."""
    return VST_ON.format(names=", ".join(names)) if names else ""


class Slot:
    """One plugin of the rack: its entry, the loaded plugin (None: not loaded, `error` says
    why) and its parameters' values right after loading (Reset)."""

    def __init__(self, entry: dict, plugin: Optional[Plugin] = None, error: str = "",
                 defaults: Optional[List[float]] = None, waiting: bool = False):
        self.entry = entry
        self.plugin = plugin
        self.error = error
        self.defaults = defaults or []
        self.waiting = waiting    # not loaded yet: it is loaded when it is switched on (`LoadGuard`)

    @property
    def on(self) -> bool:
        return bool(self.entry.get("on", True))

    @property
    def missing(self) -> bool:
        return not os.path.exists(self.entry.get("path", ""))


class LoadGuard:
    """A file that exists while plugins are being loaded into the app: if it is still there
    at the next start, that start crashed loading them (they are then switched off)."""

    def __init__(self, folder: str):
        self.path = os.path.join(folder, "vst-loading")

    def crashed_before(self) -> bool:
        return os.path.exists(self.path)

    def __enter__(self):
        try:
            os.makedirs(os.path.dirname(self.path), exist_ok=True)
            with open(self.path, "w", encoding="utf-8") as f:
                f.write("loading VST plugins\n")
        except OSError:
            pass
        return self

    def __exit__(self, *exc):
        try:
            os.remove(self.path)
        except OSError:
            pass
        return False


class Rack:
    """The VST plugins the engine runs, in order.  Every call into a plugin goes through
    `lock`, so no plugin is ever called from two threads at once."""

    def __init__(self, probe_fn: Callable[[str], dict] = probe):
        self.lock = threading.RLock()
        self.slots: List[Slot] = []
        self.version = 0          # bumped by every change of what is heard
        self.probe = probe_fn

    # ---- loading -----------------------------------------------------------
    def _load_slot(self, entry: dict, rate: float = PROBE_RATE) -> Slot:
        path = entry.get("path", "")
        if not os.path.exists(path):
            return Slot(entry, error=NOT_FOUND.format(file=file_name(path)))
        now = stamp(path)
        if now != entry.get("stamp"):
            try:              # the file changed since it was checked: checked again first
                self.probe(path)
            except VstError as exc:
                return Slot(entry, error=str(exc))
            entry["stamp"] = now
        try:
            plugin = Plugin(path, rate)
            why = plugin.refusal()
            if why:
                plugin.close()
                return Slot(entry, error=why)
            defaults = plugin.params()
            chunk = decode_chunk(entry.get("chunk"))
            if chunk:
                plugin.set_chunk(chunk)
            for i, v in enumerate(entry.get("params", [])[:plugin.param_count()]):
                plugin.set_param(i, v)
            plugin.resume()
            return Slot(entry, plugin, defaults=defaults)
        except VstError as exc:
            return Slot(entry, error=str(exc))

    def load(self, entries: List[dict], load: bool = True) -> None:
        """Load the plugins of ``dsp.vst`` (the cleaned entries; a plugin that is gone or
        fails is kept as an entry with its reason).  `load` False: none is loaded now, each
        one when it is switched on (after a start that crashed loading them)."""
        slots = [self._load_slot(dict(e)) if load else Slot(dict(e), waiting=True)
                 for e in entries[:dspchain.MAX_VST]]
        with self.lock:
            old, self.slots = self.slots, slots
            self.version += 1
        for s in old:
            if s.plugin is not None:
                with self.lock:
                    s.plugin.close()

    def add(self, path: str, info: dict) -> Slot:
        """A plugin that passed its check (`probe()`), at the end, switched on."""
        entry = new_entry(path, info)
        slot = self._load_slot(entry)
        with self.lock:
            if len(self.slots) >= dspchain.MAX_VST:
                if slot.plugin is not None:
                    slot.plugin.close()
                raise VstError(TOO_MANY)
            self.slots.append(slot)
            self.version += 1
        return slot

    def close(self) -> None:
        with self.lock:
            for s in self.slots:
                if s.plugin is not None:
                    s.plugin.close()
                    s.plugin = None
            self.slots = []

    # ---- the window --------------------------------------------------------
    def entries(self) -> List[dict]:
        """``dsp.vst`` as the plugins are now (their parameter values and chunks asked)."""
        with self.lock:
            out = []
            for s in self.slots:
                e = dict(s.entry)
                if s.plugin is not None:
                    e["params"] = s.plugin.params()
                    e["chunk"] = encode_chunk(s.plugin.get_chunk())
                out.append(e)
        return dspchain.clean_vst(out)

    def remove(self, i: int) -> None:
        with self.lock:
            if 0 <= i < len(self.slots):
                s = self.slots.pop(i)
                if s.plugin is not None:
                    s.plugin.close()
                self.version += 1

    def move(self, i: int, step: int) -> bool:
        with self.lock:
            j = i + step
            if not (0 <= i < len(self.slots) and 0 <= j < len(self.slots)):
                return False
            self.slots.insert(j, self.slots.pop(i))
            self.version += 1
            return True

    def set_on(self, i: int, on: bool) -> None:
        with self.lock:
            if 0 <= i < len(self.slots):
                if on and self.slots[i].waiting:
                    self.slots[i] = self._load_slot(self.slots[i].entry)
                self.slots[i].entry["on"] = bool(on)
                self.version += 1

    def params(self, i: int) -> List[dict]:
        """The parameters of plugin `i` as the plugin shows them now (name, value text, label, value)."""
        with self.lock:
            s = self.slots[i] if 0 <= i < len(self.slots) else None
            if s is None or s.plugin is None:
                return []
            return [s.plugin.param(k) for k in range(s.plugin.param_count())]

    def set_param(self, i: int, k: int, value: float) -> Optional[dict]:
        """Set parameter `k` of plugin `i` (0..1); its new value text."""
        with self.lock:
            s = self.slots[i] if 0 <= i < len(self.slots) else None
            if s is None or s.plugin is None or not 0 <= k < s.plugin.param_count():
                return None
            s.plugin.set_param(k, value)
            self.version += 1
            return s.plugin.param(k)

    def reset(self, i: int) -> None:
        with self.lock:
            s = self.slots[i] if 0 <= i < len(self.slots) else None
            if s is None or s.plugin is None:
                return
            for k, v in enumerate(s.defaults):
                s.plugin.set_param(k, v)
            self.version += 1

    # ---- the engine --------------------------------------------------------
    def active_names(self) -> List[str]:
        with self.lock:
            return [shown_name(s.entry) for s in self.slots if s.on and s.plugin is not None]

    def active(self) -> bool:
        with self.lock:
            return any(s.on and s.plugin is not None for s in self.slots)

    def process(self, block: np.ndarray, rate: float) -> np.ndarray:
        """Float32 stereo frames through every plugin that is on, in order (the decode thread)."""
        with self.lock:
            plugins = [s.plugin for s in self.slots if s.on and s.plugin is not None]
            if not plugins or not len(block):
                return block
            x = np.ascontiguousarray(block, np.float32)
            for p in plugins:
                p.set_rate(rate)
                x = p.process(x)
            return np.nan_to_num(x, copy=False, nan=0.0, posinf=1.0, neginf=-1.0)


if __name__ == "__main__":
    raise SystemExit(probe_main(sys.argv[1:]))
