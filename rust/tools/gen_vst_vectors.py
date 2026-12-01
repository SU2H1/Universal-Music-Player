"""Writes rust/crates/core/tests/python_vsthost.json: Python's answers of realhires/vsthost.py
and dspchain.clean_vst() (2.5 item 11c), which rust/crates/core/tests/vsthost_vectors.rs
checks the Rust host against: the file and processor checks, the state cleaning, the texts,
and, for the test plugins of tests/vst/gain.c (built here with the C compiler on the PATH),
the checks' answers and the samples the gain plugin gives for a block of noise.

    python3 rust/tools/gen_vst_vectors.py [OUT]
"""

import json
import os
import struct
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tests"))

import numpy as np  # noqa: E402

import vst_plugins  # noqa: E402
from realhires import dspchain as d  # noqa: E402
from realhires import vsthost as v  # noqa: E402

OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "rust" / "crates" / "core" / "tests" / "python_vsthost.json"


def pe(machine):
    head = bytearray(256)
    head[:2] = b"MZ"
    struct.pack_into("<I", head, 0x3C, 0x80)
    head[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<H", head, 0x84, machine)
    return bytes(head)


def elf(machine, cls=2, order=1):
    fmt = "<H" if order == 1 else ">H"
    return b"\x7fELF" + bytes([cls, order, 1]) + bytes(11) + struct.pack(fmt, machine) + bytes(40)


def macho(cpu, magic=0xFEEDFACF):
    return struct.pack("<Ii", magic, cpu) + bytes(40)


def fat(*cpus, wide=False):
    size = 32 if wide else 20
    entry = b"".join(struct.pack(">i", c) + bytes(size - 4) for c in cpus)
    return (b"\xca\xfe\xba\xbf" if wide else b"\xca\xfe\xba\xbe") + struct.pack(">I", len(cpus)) + entry


heads = [pe(0x8664), pe(0x14C), pe(0xAA64), pe(0x1234), b"MZ" + bytes(100), elf(62), elf(183), elf(3, cls=1),
         elf(40, cls=1), elf(62, order=2), macho(0x01000007), macho(0x0100000C), macho(7, 0xFEEDFACE),
         fat(0x01000007, 0x0100000C), fat(0x0100000C, wide=True), b"\xca\xfe\xba\xbe" + struct.pack(">I", 45),
         b"hello world", b"", b"\x7fEL", b"MZ"]
check_binary = []
for head in heads:
    for system in ("windows", "linux", "macos"):
        for machine in ("x86_64", "arm64"):
            check_binary.append({"head": head.hex(), "system": system, "machine": machine,
                                 "kind": list(v.binary_kind(head)), "why": v.check_binary(head, system, machine)})

names = ["C:/VST/Reverb.dll", "C:/VST/Reverb.DLL", "/x/Reverb.vst", "/x/Reverb.vst/", "/x/Reverb.dylib",
         "/x/Reverb.so", "/x/Reverb.vst3", "/x/Reverb.VST3/", "/x/notes.txt", "/x/Reverb"]
check_name = [{"path": n, "system": s, "why": v.check_name(n, s)} for n in names for s in ("windows", "linux", "macos")]

clean_inputs = [
    None, {}, [], {"path": "/a.so"}, "x", [None, 5, "x", {}],
    [{"path": "/a.so", "on": False, "params": [0.5, 2, -1, "x", True, float("nan"), 1e99, 0.25], "chunk": "R05DMQ==",
      "name": "  Gain  Plus ", "vendor": 5, "stamp": [10, 20], "junk": 1}],
    [{"path": ""}, {"path": "   "}, {"on": True}, {"path": "/b.so", "chunk": "not base64!", "stamp": [1, -2]},
     {"path": "/c.so", "chunk": "abc", "stamp": [1, 2, 3], "on": 0}, {"path": "/d.so", "chunk": "", "stamp": [True, 1]},
     {"path": "/e.so", "params": "x", "name": "N" * 100, "vendor": "Ann ", "stamp": [3, 4.0]},
     {"path": "/f.so", "params": [1.0] * 1100, "chunk": "QUJD"}],
    [{"path": f"/{i}.so"} for i in range(20)],
]
clean = [{"in": x, "out": d.clean_vst(x)} for x in clean_inputs]
clean.append({"state": {"on": True, "vst": clean_inputs[6]}, "out": d.clean_state({"on": True, "vst": clean_inputs[6]})})

texts = {
    "vendor_version": v.vendor_version(),
    "not_found": v.NOT_FOUND.format(file="Gain.so"),
    "channels": v.CHANNELS.format(inputs=1, outputs=1),
    "hung": v.HUNG.format(seconds=30),
    "on_text": v.on_text(["Test Gain", "Reverb"]),
    "on_none": v.on_text([]),
    "broken": v.BROKEN_PARAMS.format(count=200000),
    "shown": [v.shown_name({"path": "/x/My Reverb.so", "name": ""}), v.shown_name({"path": "/x/a.so", "name": "A"})],
    "fixed": list(v.FIXED_MESSAGES),
}

probes, params, process = {}, [], []
with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:  # loaded libraries stay on Windows
    built = vst_plugins.build_all(tmp)
    if built is None:
        sys.exit(vst_plugins.NO_COMPILER)
    for kind, path in sorted(built.items()):
        if kind in ("crash", "hang"):
            continue   # (only a check in a process of its own survives them)
        try:
            probes[kind] = v.probe_here(path)
        except v.VstError as exc:
            probes[kind] = {"ok": False, "reason": str(exc)}
    p = v.Plugin(built["gain"], 48000)
    rng = np.random.default_rng(11)
    x = rng.uniform(-0.8, 0.8, (600, 2)).astype(np.float32)   # (more than one of its blocks)
    for value, polarity in ((0.5, 0.0), (0.9, 1.0), (0.0, 0.0), (1.0, 0.0)):
        p.set_param(0, value)
        p.set_param(1, polarity)
        params.append({"value": value, "polarity": polarity, "params": [p.param(0), p.param(1)]})
        y = p.process(x)
        process.append({"value": value, "polarity": polarity, "output": [float(f) for f in y.reshape(-1)]})
    chunk = p.get_chunk()
    p.close()

data = {"check_binary": check_binary, "check_name": check_name, "clean": clean, "texts": texts, "probes": probes,
        "params": params, "input": [float(f) for f in x.reshape(-1)], "process": process,
        "chunk": v.encode_chunk(chunk), "block_frames": v.BLOCK_FRAMES}
OUT.write_text(json.dumps(data, ensure_ascii=False, separators=(",", ":")) + "\n", encoding="utf-8")
print(f"wrote {OUT}")
