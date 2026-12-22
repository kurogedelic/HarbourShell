#!/usr/bin/env python3
"""The icons as three atlases, so they can be edited in three images.

  apps     app icons
  files    folders, the Trash, drives, links and documents
  system   the pictures in dialogs (caution, stop, note, bomb)

Each set has, in assets/icons-src/ (32 x 32 px cells, 8 per row):

  <set>.txt         what is in the cells, one name per line in reading order. `-` is a cell not in use; the cells
                    after it keep their places. `paint` is an app (apps/paint/); a name with a slash is a file
                    under assets/images (`icons/Folder`, `icons/doc/Text`, `system/caution`).
  <set>-color.png   the master, drawn first
  <set>-mono.png    the one-colour version, made after it, in the same cells
  <set>-guide.png   cell borders, the 30 px safe area, names and the documents' extension band: a layer above the
                    drawing, hidden before saving
  sketch/<set>-color.png   what was put in the cells still to be drawn; a cell that is still like it is not cut out

  icons_atlas.py unpack <set>|all [--mono]   atlas -> the files the shell loads. Empty cells are skipped.
        colour   apps/<id>/icons/color.png    assets/images/<folder>/color/<Name>.png
        mono     apps/<id>/icon.png           assets/images/<folder>/<Name>.png
  icons_atlas.py check  <set>|all [--mono]   what is still to draw, drawings that leave the safe area or cover the
                                             band, half-transparent pixels (but the shadow) and colours almost like a common one
  icons_atlas.py names  <set>|all [--mono]   every cell and the file it is written to
  icons_atlas.py guide  <set>|all            writes <set>-guide.png
  icons_atlas.py grow   <set>|all            makes the atlases as high as the list needs, keeping the drawing

`--src DIR` reads the drawing sources from another folder. They are private and not in the public repository, so
this tool only works on a machine that has them. How to draw: docs/ICON-GUIDELINE.md.
"""
import os, sys
from collections import Counter
from PIL import Image, ImageDraw

SIZE, COLS = 32, 8
SETS = ("apps", "files", "system")
# Where the shell writes a document's extension (src/launcher/docicon.rs, BAND): x, y, width, height in the cell.
BAND = (8, 18, 16, 8)
# Black at this alpha is a drop shadow; nothing else may be half-transparent.
SHADOW = 128
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
src = os.path.join(root, "assets", "icons-src")

args = sys.argv[1:]
if "--src" in args:
    k = args.index("--src")
    src = os.path.abspath(args[k + 1])
    del args[k:k + 2]
MONO = "--mono" in args
if MONO:
    args.remove("--mono")
if len(args) != 2 or args[1] not in SETS + ("all",):
    sys.exit(__doc__)
cmd, which = args


def names(s):
    with open(os.path.join(src, f"{s}.txt")) as f:
        return [l.strip() for l in f if l.strip() and not l.startswith("#")]


def cells(s):
    """(index, name) of every cell in use."""
    return [(i, n) for i, n in enumerate(names(s)) if n != "-"]


def atlas_file(s, mono=MONO):
    return os.path.join(src, f"{s}-{'mono' if mono else 'color'}.png")


def is_doc(n):
    return n == "icons/File" or n.startswith("icons/doc/")


def dest(n):
    if "/" not in n:
        return os.path.join(root, "apps", n, "icon.png" if MONO else os.path.join("icons", "color.png"))
    folder, name = os.path.split(n)
    return os.path.join(root, "assets", "images", folder, *([] if MONO else ["color"]), f"{name}.png")


def corner(i):
    return (i % COLS) * SIZE, (i // COLS) * SIZE


def cut(im, i):
    """Cell `i` (empty when the atlas is not that high)."""
    x, y = corner(i)
    return im.crop((x, y, x + SIZE, y + SIZE))


def drawn(im):
    return im.getchannel("A").point(lambda v: 255 if v >= 128 else 0).getbbox()


def load(s):
    im = Image.open(atlas_file(s)).convert("RGBA")
    if im.width != COLS * SIZE or im.height % SIZE:
        sys.exit(f"{atlas_file(s)} is {im.width}x{im.height}: want {COLS * SIZE} wide and a multiple of {SIZE} high")
    return im


def sketches(s):
    p = os.path.join(src, "sketch", f"{s}-color.png")
    return Image.open(p).convert("RGBA") if not MONO and os.path.exists(p) else None


def to_draw(s, im):
    """The cells that are empty or still the sketch."""
    sk = sketches(s)
    out = set()
    for i, n in cells(s):
        c = cut(im, i)
        if not drawn(c) or (sk and drawn(cut(sk, i)) and c.tobytes() == cut(sk, i).tobytes()):
            out.add(n)
    return out


def unpack(s):
    im = load(s)
    todo = to_draw(s, im)
    changed = []
    for i, n in cells(s):
        c, to = cut(im, i), dest(n)
        # A file that already shows this picture is left alone, so git lists only what was redrawn.
        if n in todo or (os.path.exists(to) and Image.open(to).convert("RGBA").tobytes() == c.tobytes()):
            continue
        os.makedirs(os.path.dirname(to), exist_ok=True)
        c.save(to)
        changed.append(n)
    print(f"{s}: {len(cells(s)) - len(todo)} icons, changed: {', '.join(changed) or 'none'}; still to draw: {', '.join(n for _, n in cells(s) if n in todo) or 'none'}")


def check(s):
    im = load(s)
    todo = to_draw(s, im)
    print(f"{s}: {len(cells(s)) - len(todo)} of {len(cells(s))} drawn; still to draw: {', '.join(n for _, n in cells(s) if n in todo) or 'none'}")
    px = im.load()
    used = Counter(px[x, y][:3] for x in range(im.width) for y in range(im.height) if px[x, y][3] >= 128)
    common = [c for c, k in used.items() if k >= 20]
    for i, n in cells(s):
        c = cut(im, i)
        bb = drawn(c)
        if n in todo:
            continue
        if bb[0] < 1 or bb[1] < 1 or bb[2] > SIZE - 1 or bb[3] > SIZE - 1:
            print(f"  {n}: leaves the 30 x 30 safe area")
        if n.startswith("icons/doc/") and not MONO:
            x, y, w, h = BAND
            # The last column and row may carry the page's shade.
            if any(sum(p[:3]) < 600 or p[3] < 128 for p in (c.getpixel((x + dx, y + dy)) for dx in range(w - 1) for dy in range(h - 1))):
                print(f"  {n}: something is drawn where the extension goes")
        x0, y0 = corner(i)
        alpha, near = [], []
        for y in range(SIZE):
            for x in range(SIZE):
                *rgb, a = c.getpixel((x, y))
                if 0 < a < 255 and (a != SHADOW or any(rgb)):
                    alpha.append(f"({x0 + x},{y0 + y}) {a}")
                if a == 255 and used[tuple(rgb)] < 20 and common:
                    q = min(common, key=lambda q: sum((v - w) ** 2 for v, w in zip(q, rgb)))
                    if max(abs(v - w) for v, w in zip(q, rgb)) <= 24:
                        near.append("(%d,%d) #%02x%02x%02x/#%02x%02x%02x" % (x0 + x, y0 + y, *rgb, *q))
        for what, l in (("half-transparent, and not the black shadow", alpha), ("almost a common colour", near)):
            if l:
                print(f"  {n}: {len(l)} px {what}: {', '.join(l[:6])}{' ...' if len(l) > 6 else ''}")


def show_names(s):
    for i, n in enumerate(names(s)):
        print(f"{s} {i // COLS + 1}-{i % COLS + 1}  " + (n if n == "-" else f"{n}  {os.path.relpath(dest(n), root)}"))


# 3 x 5 pixel capitals (a cell is only 32 px wide: 7 letters per line, two lines).
LETTERS = {
    "A": "010101111101101", "B": "110101110101110", "C": "011100100100011", "D": "110101101101110",
    "E": "111100110100111", "F": "111100110100100", "G": "011100101101011", "H": "101101111101101",
    "I": "111010010010111", "J": "001001001101010", "K": "101101110101101", "L": "100100100100111",
    "M": "101111111101101", "N": "110101101101101", "O": "010101101101010", "P": "110101110100100",
    "Q": "010101101111011", "R": "110101110101101", "S": "011100010001110", "T": "111010010010010",
    "U": "101101101101111", "V": "101101101101010", "W": "101101111111101", "X": "101101010101101",
    "Y": "101101010010010", "Z": "111001010100111",
}


def rows(s):
    return (len(names(s)) + COLS - 1) // COLS


def guide(s):
    ov = Image.new("RGBA", (COLS * SIZE, rows(s) * SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov)
    for i in range(COLS * rows(s)):
        x, y = corner(i)
        d.rectangle([x, y, x + SIZE - 1, y + SIZE - 1], outline=(0, 200, 255, 255))
        d.rectangle([x + 1, y + 1, x + SIZE - 2, y + SIZE - 2], outline=(255, 0, 200, 255))
    for i, n in cells(s):
        x, y = corner(i)
        if is_doc(n):
            d.rectangle([x + BAND[0], y + BAND[1], x + BAND[0] + BAND[2] - 1, y + BAND[1] + BAND[3] - 1], fill=(128, 128, 128, 160))
        t = n.rsplit("/", 1)[-1].upper()
        half = (len(t) + 1) // 2
        for k, line in enumerate([t] if len(t) <= 7 else [t[:half], t[half:]]):
            for j, ch in enumerate(line):
                for b, bit in enumerate(LETTERS.get(ch, "0" * 15)):
                    if bit == "1":
                        ov.putpixel((x + 2 + j * 4 + b % 3, y + 2 + k * 6 + b // 3), (0, 90, 200, 255))
    ov.save(os.path.join(src, f"{s}-guide.png"))
    print(f"wrote {s}-guide.png")


def grow(s):
    for f in (atlas_file(s, False), atlas_file(s, True)):
        old = Image.open(f).convert("RGBA")
        if old.height < rows(s) * SIZE:
            new = Image.new("RGBA", (old.width, rows(s) * SIZE), (0, 0, 0, 0))
            new.paste(old, (0, 0))
            new.save(f)
            print(f"{os.path.basename(f)}: {old.height} -> {new.height} px high")


commands = {"unpack": unpack, "check": check, "names": show_names, "guide": guide, "grow": grow}
if cmd not in commands:
    sys.exit(__doc__)
for one in SETS if which == "all" else (which,):
    commands[cmd](one)
