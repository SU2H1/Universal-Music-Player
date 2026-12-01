#!/usr/bin/env python3
"""Write rust/crates/core/tests/python_taskbar.json: the Python answers of the pure part
of realhires/taskbar.py (2.5, the Windows taskbar's Previous, Play/Pause and Next) for the
Rust port to match (taskbar_vectors.rs): the buttons for each state, decoded WM_COMMAND
parameters, the icon sizes for some DPIs, the icons' pixels (SHA-1 of the RGBA, BGRA and
AND-mask bytes for every icon, size and colour, the alpha of the 16-pixel ones in full),
tooltips as THUMBBUTTON.szTip and the light-taskbar value.  Nothing here needs Windows.

Run it after changing realhires/taskbar.py (tests/test_taskbar_25.py checks that the file
is current; it passes another output path).
"""

import hashlib
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, ROOT)

from realhires import taskbar  # noqa: E402

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "rust", "crates", "core", "tests", "python_taskbar.json")


def sha1(data: bytes) -> str:
    return hashlib.sha1(data).hexdigest()


buttons = []
for has in (False, True):
    for playing in (False, True):
        buttons.append({"has": has, "playing": playing,
                        "out": [{"action": b.action, "id": b.id, "icon": b.icon, "tooltip": b.tooltip,
                                 "enabled": b.enabled} for b in taskbar.buttons(has, playing)]})

wparams = [taskbar.command_wparam(i, taskbar.THBN_CLICKED) for i in (0x7A00, 0x7A01, 0x7A02, 0x7A03, 0x7A04)]
wparams += [0x7A01, 0x7A02, taskbar.command_wparam(0x7A02, 1), taskbar.command_wparam(0x7A03, 0x1801), 0,
            (1 << 40) | taskbar.command_wparam(0x7A03, taskbar.THBN_CLICKED), 0xFFFFFFFF, 0x18000000]
decode = [{"wparam": w, "action": taskbar.decode_command(w)} for w in wparams]

sizes = [{"dpi": d, "size": taskbar.icon_size(d)} for d in (0, 1, 72, 96, 108, 120, 144, 168, 192, 240, 288, 384, 999)]

icons = []
for name in taskbar.ICONS:
    for size in (16, 20, 24, 28, 32, 40, 48):
        for light in (False, True):
            rgba = taskbar.icon_rgba(name, size, light)
            entry = {"icon": name, "size": size, "light": light, "rgba": sha1(rgba),
                     "bgra": sha1(taskbar.icon_bgra(rgba)), "and_mask": sha1(taskbar.and_mask(rgba, size)),
                     "alpha_sum": sum(rgba[3::4])}
            if size == 16:
                entry["alpha"] = rgba[3::4].hex()
                entry["and_mask_hex"] = taskbar.and_mask(rgba, size).hex()
            icons.append(entry)

texts = ["Previous", "Pause", "前へ", "一時停止", "", "a\U0001F600b", "x" * 300, "y" * 258 + "\U0001F600",
         "z" * 259 + "\U0001F600"]
tips = []
for t in texts:
    units = taskbar.tip_units(t)
    n = units.index(0) if 0 in units else len(units)
    tips.append({"text": t, "units": units[:n], "len": len(units)})

light = [{"value": v, "light": taskbar.light_taskbar(v)} for v in (None, 0, 1, 2)]

data = {"ids": taskbar.BUTTON_IDS, "thbn_clicked": taskbar.THBN_CLICKED, "buttons": buttons, "decode": decode,
        "sizes": sizes, "icons": icons, "tips": tips, "light": light}
with open(OUT, "w", encoding="utf-8") as f:
    json.dump(data, f, ensure_ascii=False, indent=1)
    f.write("\n")
print(f"wrote {OUT}")
