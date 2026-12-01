"""Builds the test VST plugins of tests/vst/gain.c (2.5 item 11c) with the C compiler on the
PATH (cc, gcc or clang; cl on Windows), for the tests of both hosts and for
rust/tools/gen_vst_vectors.py.  `build()` gives None when there is no compiler, and the
tests then skip with `NO_COMPILER`."""

from __future__ import annotations

import os
import plistlib
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Dict, List, Optional

SOURCE = Path(__file__).resolve().parent / "vst" / "gain.c"
KINDS = {"gain": 0, "synth": 1, "mono": 2, "crash": 3, "hang": 4, "noreplacing": 5, "noentry": 6, "badmagic": 7,
         "nan": 8}
NO_COMPILER = "no C compiler (cc, gcc, clang or cl) on the PATH to build the test VST plugins"


def suffix() -> str:
    if sys.platform.startswith("win"):
        return ".dll"
    return ".dylib" if sys.platform == "darwin" else ".so"


def compiler() -> Optional[List[str]]:
    for name in ("cc", "gcc", "clang"):
        found = shutil.which(name)
        if found:
            return [found]
    if os.name == "nt" and shutil.which("cl"):
        return ["cl"]
    return None


def build(kind: str, folder, name: Optional[str] = None) -> Optional[str]:
    """The plugin `kind` built into `folder` (its path), or None without a compiler."""
    cc = compiler()
    if cc is None:
        return None
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    out = folder / ((name or kind) + suffix())
    if out.exists():
        return str(out)
    define = f"-DKIND={KINDS[kind]}"
    if cc == ["cl"]:
        cmd = ["cl", "/nologo", "/LD", "/O2", f"/DKIND={KINDS[kind]}", str(SOURCE), f"/Fe{out}",
               f"/Fo{folder / (kind + '.obj')}"]
    elif sys.platform == "darwin":
        cmd = cc + ["-dynamiclib", "-O2", define, "-o", str(out), str(SOURCE)]
    elif sys.platform.startswith("win"):
        cmd = cc + ["-shared", "-O2", define, "-o", str(out), str(SOURCE)]
    else:
        cmd = cc + ["-shared", "-fPIC", "-O2", define, "-o", str(out), str(SOURCE), "-lm"]
    subprocess.run(cmd, check=True, capture_output=True, cwd=str(folder))
    return str(out)


def build_bundle(kind: str, folder) -> Optional[str]:
    """A macOS-style .vst bundle (Contents/Info.plist, Contents/MacOS/<program>) around the
    plugin `kind`; the bundle can be made on any system (only macOS loads it)."""
    lib = build(kind, Path(folder) / "lib")
    if lib is None:
        return None
    bundle = Path(folder) / f"{kind.title()}.vst"
    macos = bundle / "Contents" / "MacOS"
    macos.mkdir(parents=True, exist_ok=True)
    shutil.copy(lib, macos / kind.title())
    with open(bundle / "Contents" / "Info.plist", "wb") as f:
        plistlib.dump({"CFBundleExecutable": kind.title(), "CFBundlePackageType": "BNDL"}, f)
    return str(bundle)


def build_all(folder) -> Optional[Dict[str, str]]:
    if compiler() is None:
        return None
    return {kind: build(kind, folder) for kind in KINDS}  # type: ignore[misc]
