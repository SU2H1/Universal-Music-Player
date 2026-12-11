#!/usr/bin/env python3
"""Checks that rust/crates/android/Cargo.toml has the desktop app's dependencies (issue #13 item 9).

The Android crate builds the same source as crates/gui (its [lib] path is ../gui/src/main.rs), so it
needs the same crates: those of crates/gui's [dependencies] plus its
[target.'cfg(target_os = "android")'.dependencies], with the same versions and features, except
eframe's desktop Linux window systems (wayland, x11). Run by the "android" job of build.yml.
"""
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GUI = ROOT / "rust" / "crates" / "gui" / "Cargo.toml"
ANDROID = ROOT / "rust" / "crates" / "android" / "Cargo.toml"
DESKTOP_ONLY_FEATURES = {"eframe": {"wayland", "x11"}}


def spec(value):
    """A dependency as a dict (a bare string is a version)."""
    return {"version": value} if isinstance(value, str) else dict(value)


def merged(common, extra):
    """One crate named in both tables: Cargo uses the union of the features."""
    out = spec(common)
    more = spec(extra)
    feats = list(out.get("features", []))
    feats += [f for f in more.get("features", []) if f not in feats]
    out.update({k: v for k, v in more.items() if k != "features"})
    if feats:
        out["features"] = feats
    return out


def expected_dependencies(gui):
    deps = {name: spec(v) for name, v in gui.get("dependencies", {}).items()}
    target = gui.get("target", {}).get('cfg(target_os = "android")', {}).get("dependencies", {})
    for name, v in target.items():
        deps[name] = merged(deps[name], v) if name in deps else spec(v)
    for name, drop in DESKTOP_ONLY_FEATURES.items():
        if name in deps and "features" in deps[name]:
            deps[name]["features"] = [f for f in deps[name]["features"] if f not in drop]
    return deps


def normal(d):
    d = dict(d)
    if "features" in d:
        d["features"] = sorted(d["features"])
    return d


def differences(gui, android):
    want = expected_dependencies(gui)
    have = {name: spec(v) for name, v in android.get("dependencies", {}).items()}
    out = []
    for name in sorted(want.keys() - have.keys()):
        out.append(f"{name} is missing from the Android crate: {want[name]}")
    for name in sorted(have.keys() - want.keys()):
        out.append(f"{name} is in the Android crate but not among the desktop app's dependencies")
    for name in sorted(want.keys() & have.keys()):
        if normal(want[name]) != normal(have[name]):
            out.append(f"{name} differs: the desktop app has {want[name]}, the Android crate {have[name]}")
    return out


def main():
    gui = tomllib.loads(GUI.read_text(encoding="utf-8"))
    android = tomllib.loads(ANDROID.read_text(encoding="utf-8"))
    diffs = differences(gui, android)
    for d in diffs:
        print(d)
    if diffs:
        print(f"{ANDROID.relative_to(ROOT)} must have the dependencies of {GUI.relative_to(ROOT)}.")
        return 1
    print("The Android crate has the desktop app's dependencies.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
