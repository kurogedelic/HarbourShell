#!/usr/bin/env python3
"""Build assets/data/irdb.tsv from a checkout of Flipper-IRDB (CC0-1.0).

    python3 -I tools/build_irdb.py <Flipper-IRDB dir> <commit> > assets/data/irdb.tsv
    python3 -I tools/build_irdb.py --raw <Flipper-IRDB dir> <commit> > assets/data/irdb-raw.tsv

Only decoded ("parsed") signals are kept. Codes that many remotes share are folded into one
row: the button name most files give it, and up to three of the remotes it comes from.

Columns: protocol, address, command (hex, as Flipper reads them), button, remotes, files.
"""

import collections
import os
import sys

PROTOCOLS = {"NEC", "NECext", "Samsung32", "SIRC", "SIRC15", "SIRC20", "RC5", "RC5X", "RC6", "Kaseikyo"}

# Folder names as a short kind of device.
KINDS = {
    "ACs": "AC",
    "TVs": "TV",
    "Projectors": "Projector",
    "Audio_and_Video_Receivers": "AV receiver",
    "SoundBars": "Soundbar",
    "Speakers": "Speaker",
    "Fans": "Fan",
    "LED_Lighting": "Light",
    "Cable_Boxes": "Cable box",
    "Blu-Ray": "Blu-ray",
    "DVD_Players": "DVD",
    "CD_Players": "CD",
    "Streaming_Devices": "Streaming",
    "Consoles": "Console",
    "Monitors": "Monitor",
    "Air_Purifiers": "Air purifier",
    "Humidifiers": "Humidifier",
    "Heaters": "Heater",
    "Cameras": "Camera",
}


def le_hex(s):
    """'04 00 00 00' -> 0x00000004."""
    b = bytes(int(t, 16) for t in s.split())
    return int.from_bytes(b, "little")


def button(name):
    n = name.strip().replace("_", " ")
    fixes = {"Vol up": "Vol +", "Vol dn": "Vol -", "Ch next": "Ch +", "Ch prev": "Ch -", "Power": "Power"}
    return fixes.get(n, n)


def kind(folder):
    return KINDS.get(folder, folder.replace("_", " ").rstrip("s"))


def signals(path):
    cur = {}
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            line = line.strip()
            if line.startswith("#") or ":" not in line:
                continue
            k, v = line.split(":", 1)
            k, v = k.strip(), v.strip()
            if k == "name":
                if cur:
                    yield cur
                cur = {"name": v}
            elif cur:
                cur[k] = v
    if cur:
        yield cur


def pd_key(d):
    """The key of a raw pulse-distance frame, the same rule as irproto::pd_key in Rust:
    after the two header edges, (mark, space) pairs up to the first long space or the end;
    marks all alike; a space longer than halfway between the shortest and the longest is a 1;
    bits least significant first. "<bits>:<hex bytes>" or None."""
    if len(d) < 2 + 16 * 2:
        return None
    pairs = []
    i = 2
    while i + 1 < len(d):
        m, sp = d[i], d[i + 1]
        if sp > 5000:
            break
        pairs.append((m, sp))
        i += 2
    if len(pairs) < 16:
        return None
    marks = [m for m, _ in pairs]
    spaces = [sp for _, sp in pairs]
    if max(marks) * 10 > min(marks) * 18:
        return None
    lo, hi = min(spaces), max(spaces)
    if hi * 10 < lo * 18:
        return None
    thr = (lo + hi) // 2
    bits = [1 if sp > thr else 0 for sp in spaces]
    out = []
    for n in range(0, len(bits), 8):
        out.append(sum(b << k for k, b in enumerate(bits[n:n + 8])))
    return f"{len(bits)}:" + "".join(f"{b:02X}" for b in out)


def main_raw():
    """--raw <dir> <commit>: the raw signals' keys, for frames no protocol decoder reads."""
    root, commit = sys.argv[2], sys.argv[3]
    names = collections.defaultdict(collections.Counter)
    remotes = collections.defaultdict(collections.Counter)
    files = collections.defaultdict(set)
    for dirpath, _, fnames in os.walk(root):
        rel = os.path.relpath(dirpath, root).split(os.sep)
        if rel[0].startswith(".") or rel[0] == ".":
            continue
        for fn in fnames:
            if not fn.endswith(".ir"):
                continue
            path = os.path.join(dirpath, fn)
            brand = rel[1].replace("_", " ") if len(rel) > 1 else ""
            if brand.lower() in ("unknown", "generic", "misc", "miscellaneous", "other", "others"):
                brand = ""
            remote = f"{brand} {kind(rel[0])}".strip()
            for s in signals(path):
                if s.get("type") != "raw":
                    continue
                try:
                    d = [abs(int(t)) for t in s.get("data", "").split()]
                except ValueError:
                    continue
                key = pd_key(d)
                if key is None:
                    continue
                names[key][button(s["name"])] += 1
                remotes[key][remote] += 1
                files[key].add(path)
    print(f"# Flipper-IRDB {commit} raw signals (CC0-1.0, https://github.com/Lucaslhm/Flipper-IRDB), built by tools/build_irdb.py --raw")
    print("# key (bits:bytes)\tbutton\tremotes\tfiles")
    for key in sorted(names):
        btn = names[key].most_common(1)[0][0].replace("\t", " ")
        rem = "; ".join(r for r, _ in remotes[key].most_common(3)).replace("\t", " ")
        print(f"{key}\t{btn}\t{rem}\t{len(files[key])}")


def main():
    if sys.argv[1] == "--raw":
        return main_raw()
    root, commit = sys.argv[1], sys.argv[2]
    names = collections.defaultdict(collections.Counter)
    remotes = collections.defaultdict(collections.Counter)
    files = collections.defaultdict(set)
    for dirpath, _, fnames in os.walk(root):
        rel = os.path.relpath(dirpath, root).split(os.sep)
        if rel[0].startswith(".") or rel[0] == ".":
            continue
        for fn in fnames:
            if not fn.endswith(".ir"):
                continue
            path = os.path.join(dirpath, fn)
            brand = rel[1].replace("_", " ") if len(rel) > 1 else ""
            if brand.lower() in ("unknown", "generic", "misc", "miscellaneous", "other", "others"):
                brand = ""
            remote = f"{brand} {kind(rel[0])}".strip()
            for s in signals(path):
                if s.get("type") != "parsed" or s.get("protocol") not in PROTOCOLS:
                    continue
                try:
                    key = (s["protocol"], le_hex(s["address"]), le_hex(s["command"]))
                except (KeyError, ValueError):
                    continue
                names[key][button(s["name"])] += 1
                remotes[key][remote] += 1
                files[key].add(path)
    print(f"# Flipper-IRDB {commit} (CC0-1.0, https://github.com/Lucaslhm/Flipper-IRDB), built by tools/build_irdb.py")
    print("# protocol\taddress\tcommand\tbutton\tremotes\tfiles")
    for key in sorted(names, key=lambda k: (k[0], k[1], k[2])):
        proto, addr, cmd = key
        btn = names[key].most_common(1)[0][0].replace("\t", " ")
        rem = "; ".join(r for r, _ in remotes[key].most_common(3)).replace("\t", " ")
        print(f"{proto}\t{addr:X}\t{cmd:X}\t{btn}\t{rem}\t{len(files[key])}")


if __name__ == "__main__":
    main()
