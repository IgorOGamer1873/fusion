#!/usr/bin/env python3
"""Gives Fusion's name to what the player sees on disk: settings files, the mods folder and the window id.

Horizon's code keeps its own names inside (crates, modules, protocol channels, world data), so that its
updates can still be merged. After merging one, run this again: it only changes exact quoted names,
and running it twice changes nothing.

    python3 tools/fusion-names.py          # change
    python3 tools/fusion-names.py --check  # only list what is still to change (exit 1 if any)
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# exact string literal -> Fusion's. World data (data/horizon/..., horizon_*.dat), mod packages
# (horizon-mod.toml), prepared resources and protocol channels stay: they must stay compatible with Horizon.
FILES = {
    "horizon-graphics.txt": "fusion-graphics.txt",
    "horizon-extras.txt": "fusion-extras.txt",
    "horizon-pad.txt": "fusion-pad.txt",
    "horizon.txt": "fusion.txt",
    "horizon-mods.txt": "fusion-mods.txt",
    "horizon-mods": "fusion-mods",
    "horizon-player.txt": "fusion-player.txt",
    "horizon-touch.json": "fusion-touch.json",
    "horizon-export.txt": "fusion-export.txt",
}
LITERAL = re.compile(r'"(' + "|".join(re.escape(k) for k in sorted(FILES, key=len, reverse=True)) + r')"')
# Wayland app id and class of the window (the .desktop entry matches it)
APP_ID = re.compile(r'(with_name\(\s*attributes,\s*)"horizon",\s*"horizon"')


def fix(text):
    text = LITERAL.sub(lambda m: '"' + FILES[m.group(1)] + '"', text)
    return APP_ID.sub(r'\1"fusion", "fusion"', text)


def main():
    check = "--check" in sys.argv
    changed = []
    for f in sorted((ROOT / "crates").rglob("*.rs")):
        if "target" in f.parts:
            continue
        old = f.read_text(encoding="utf-8")
        new = fix(old)
        if new != old:
            changed.append(f.relative_to(ROOT))
            if not check:
                f.write_text(new, encoding="utf-8")
    for f in changed:
        print(("to change: " if check else "changed: ") + str(f))
    print(f"{len(changed)} file(s)")
    return 1 if check and changed else 0


if __name__ == "__main__":
    sys.exit(main())
