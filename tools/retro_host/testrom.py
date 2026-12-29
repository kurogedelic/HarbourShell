#!/usr/bin/env python3
"""Writes a tiny NES program of our own (no one else's code or art) to try the emulator with.

A square moves with the pad. A beeps and changes its colour. The background shows stripes.
Usage: testrom.py out.nes
"""
import sys

CODE, LABELS, FIXUPS = bytearray(), {}, []
ORIGIN = 0xC000


def b(*values):
    CODE.extend(values)


def label(name):
    LABELS[name] = ORIGIN + len(CODE)


def branch(opcode, target):
    b(opcode, 0)
    FIXUPS.append((len(CODE) - 1, target, True))


def jump(opcode, target):
    b(opcode, 0, 0)
    FIXUPS.append((len(CODE) - 2, target, False))


def lda(v): b(0xA9, v)
def ldx(v): b(0xA2, v)
def sta(a): b(0x8D, a & 255, a >> 8)
def stz(a): b(0x85, a)  # sta zero page


X, Y, PAD, COLOUR, WAS_A = 0, 1, 2, 3, 4


def wait_vblank(name):
    label(name)
    b(0x2C, 0x02, 0x20)  # bit $2002
    branch(0x10, name)   # bpl


label("reset")
b(0x78, 0xD8)            # sei, cld
ldx(0xFF); b(0x9A)       # txs
lda(0); sta(0x2000); sta(0x2001); sta(0x4010)
wait_vblank("vb1")
wait_vblank("vb2")

# Palettes: background and sprite.
lda(0x3F); sta(0x2006); lda(0x00); sta(0x2006)
for colour in (0x02, 0x12, 0x22, 0x30) * 4 + (0x02, 0x28, 0x16, 0x30) * 4:
    lda(colour); sta(0x2007)

# Name table: stripes of tiles 0 and 2.
lda(0x20); sta(0x2006); lda(0x00); sta(0x2006)
for quarter in range(4):
    ldx(0)
    label(f"fill{quarter}")
    b(0x8A, 0x29, 0x20)  # txa, and #$20
    branch(0xF0, f"blank{quarter}")
    lda(2); branch(0xD0, f"put{quarter}")
    label(f"blank{quarter}")
    lda(0)
    label(f"put{quarter}")
    sta(0x2007)
    b(0xE8)              # inx
    branch(0xD0, f"fill{quarter}")
# Attributes (the last 64 bytes were filled with tile numbers): one palette.
lda(0x23); sta(0x2006); lda(0xC0); sta(0x2006)
ldx(64)
lda(0)
label("attr")
sta(0x2007); b(0xCA)     # dex
branch(0xD0, "attr")

# Hide all sprites.
ldx(0); lda(0xF0)
label("hide")
b(0x9D, 0x00, 0x02, 0xE8)  # sta $0200,x / inx
branch(0xD0, "hide")

lda(120); stz(X); lda(112); stz(Y); lda(0); stz(COLOUR); stz(WAS_A)
lda(0x01); sta(0x4015)   # pulse 1 on
lda(0); sta(0x2005); sta(0x2005)
lda(0x1E); sta(0x2001)

label("loop")
wait_vblank("frame")
# Sprite to the PPU.
lda(0); sta(0x2003); lda(0x02); sta(0x4014)
lda(0); sta(0x2005); sta(0x2005)
# Read the pad: A B Select Start Up Down Left Right, A in bit 7.
lda(1); sta(0x4016); lda(0); sta(0x4016)
ldx(8)
label("read")
b(0xAD, 0x16, 0x40, 0x4A, 0x26, PAD, 0xCA)  # lda $4016, lsr, rol PAD, dex
branch(0xD0, "read")


def held(mask, name, op, var):
    b(0xA5, PAD, 0x29, mask)
    branch(0xF0, name)
    b(op, var)
    label(name)


held(0x08, "no_up", 0xC6, Y)     # dec
held(0x04, "no_down", 0xE6, Y)   # inc
held(0x02, "no_left", 0xC6, X)
held(0x01, "no_right", 0xE6, X)

b(0xA5, PAD, 0x29, 0x80)         # A
branch(0xF0, "a_up")
b(0xA5, WAS_A)
branch(0xD0, "a_done")
lda(1); stz(WAS_A)
b(0xE6, COLOUR)
lda(0x9F); sta(0x4000); lda(0x00); sta(0x4001); lda(0xFD); sta(0x4002); lda(0x08); sta(0x4003)
jump(0x4C, "a_done")
label("a_up")
lda(0); stz(WAS_A)
label("a_done")

b(0xA5, Y); sta(0x0200)
lda(1); sta(0x0201)
b(0xA5, COLOUR, 0x29, 0x03); sta(0x0202)
b(0xA5, X); sta(0x0203)
jump(0x4C, "loop")
label("irq")
b(0x40)                           # rti

for at, target, relative in FIXUPS:
    if relative:
        offset = LABELS[target] - (ORIGIN + at + 1)
        assert -128 <= offset < 128, target
        CODE[at] = offset & 255
    else:
        CODE[at:at + 2] = LABELS[target].to_bytes(2, "little")

prg = bytearray(16384)
prg[: len(CODE)] = CODE
prg[0x3FFA:] = b"".join(LABELS[n].to_bytes(2, "little") for n in ("irq", "reset", "irq"))
chr_rom = bytearray(8192)
chr_rom[16:32] = bytes([0xFF, 0x81, 0xBD, 0xBD, 0xBD, 0xBD, 0x81, 0xFF]) + bytes([0, 0x7E, 0x42, 0x5A, 0x5A, 0x42, 0x7E, 0])
chr_rom[32:48] = bytes([0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80]) + bytes(8)
with open(sys.argv[1], "wb") as f:
    f.write(b"NES\x1a\x01\x01" + bytes(10) + prg + chr_rom)
