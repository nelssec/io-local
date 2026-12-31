"""The glasses' flash with our switcher and recovery on it, started again and again in the emulator.

`start(flash)` is one start of the switcher over 16 MiB of flash, and says what it did. Modelled: the flash
controller (programs only clear bits, erases take 8 KiB), the clock, a power cut inside or right after any one
change of the flash. Not modelled: timing, caches, what a real chip leaves after a cut (a random mixture is used
here), and BOOT2, whose part is one comparison (boot2_check.py shows that with its own code).
"""
import random
import struct
import sys
import zlib
from pathlib import Path

from unicorn import UC_HOOK_CODE, UC_HOOK_MEM_READ
from unicorn.arm_const import UC_ARM_REG_PC

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from soc import NOR_SIZE, Soc  # noqa: E402

MAGIC, FIRST, SWITCHER = 0xBE57_EC1C, 0x19_0000, 0xA9_8000
OLD_START, NEW_START = 0x10A9_A001, 0x10A9_8001
IO_LOCAL, A, B = 0xA9_C000, 0xD0_0000, 0x19_2000
TRIES, STARTS_A, STARTS_B, PACKAGE, TURN = 0xBF_A000, 0xD4_0000, 0xD4_2000, 0xD4_4000, 0xD4_6000
TURNS = {at: struct.pack("<II", word, 0xFFFF_FFFF ^ word) for at, word in ((0xD0_0000, 0x414E_5254), (0x19_2000, 0x424E_5254))}
NAMES = {IO_LOCAL: "io-local", A: "recovery A", B: "recovery B"}
MAGICS = {IO_LOCAL: 0x4F52_4E47, A: 0x5956_4352, B: 0x5956_4352}
SECTOR = 0x2000
GUARD, WRITING = 0x202E_00F0, 0xB007_DEAD
NOR, TICKS, RESET = 0x4019_0000, 0x4000_0288, 0x4008_00C8
HOLD = NOR + 0x34


def seal(base, body=b"", size=0x1000):
    """A program with a right header at `base`; its code is a loop."""
    image = bytearray(b"\xff" * max(size, 0x80 + len(body)))
    struct.pack_into("<3I", image, 0, MAGICS[base], 1, len(image))
    image[0x14:0x16] = b"\xfe\xe7"
    struct.pack_into("<I", image, 0x64, 0x1000_0000 + base + 0x15)
    image[0x80:0x80 + len(body)] = body
    struct.pack_into("<I", image, 0x20, zlib.crc32(image[0x24:], zlib.crc32(image[:0x20])))
    return bytes(image)


def whole(flash, base):
    image = bytes(flash[base:base + 0x4_0000])
    magic, _, length = struct.unpack_from("<3I", image)
    if magic != MAGICS[base] or not 0x400 <= length <= len(image) or length % 4:
        return False
    return struct.unpack_from("<I", image, 0x20)[0] == zlib.crc32(image[0x24:length], zlib.crc32(image[:0x20]))


def first_sector(start=NEW_START, magic=MAGIC):
    """Our own stand-in for the maker's first sector: the word, a jump through 0x64, that word."""
    out = bytearray(b"\xff" * SECTOR)
    struct.pack_into("<I", out, 0, magic)
    struct.pack_into("<HH", out, 0x10, 0x4814, 0x4700)               # ldr r0, [pc, #0x50]; bx r0
    struct.pack_into("<I", out, 0x64, start)
    return bytes(out)


class Chip(Soc):
    """Soc with the flash controller behind its registers. cut=(n, how): the n-th change is the last thing."""

    def __init__(self, flash, dual=True, cut=None, seed=0, sticks=True, hangs=False, step=600):
        super().__init__([(0, flash)], {NOR + 0x04: 1 << 25 | 0xA0, NOR + 0x204: 1 << 19 if dual else 0})
        self.cut, self.random, self.sticks, self.hangs, self.step = cut, random.Random(seed), sticks, hangs, step
        self.tx, self.rx, self.enabled, self.now, self.changes, self.busy = bytearray(), [], False, 0, [], 0

    def mmio_read(self, address):
        if address == TICKS:
            self.now += self.step
            return self.now & 0xFFFF_FFFF
        if address == NOR + 0x0C:
            return (0 if self.rx else 8) | (1 if self.hangs else 0)
        if address == NOR + 0x10:
            return self.rx.pop(0) if self.rx else 0
        return super().mmio_read(address)

    def mmio_write(self, address, value):
        super().mmio_write(address, value)
        if address == NOR + 0x08:
            self.tx.append(value & 0xFF)
        elif address == NOR + 0x18:
            if value & 2:
                self.tx.clear()
            if value & 1:
                self.rx.clear()
        elif address == NOR:
            self.command(value & 0xFF, value >> 8)
        elif address == RESET and value == 0x4000:
            self.stopped = "restart"
            self.uc.emu_stop()

    def command(self, code, rest):
        if code == 0x06:
            self.enabled = True
        elif code in (0x02, 0x20):
            assert self.registers[HOLD] & 0x100, "the flash changed while code may run from it"
            assert self.enabled, "a change without a write enable"
            assert not self.registers[NOR + 4] & 1 << 25, "a change during continuous read"
            self.enabled = False
            if code == 0x02:
                old = self.nor(rest, len(self.tx))
                self.change("program", rest, old, bytes(o & n for o, n in zip(old, self.tx)))
                self.tx.clear()
            else:
                size = SECTOR if self.registers[NOR + 0x204] & 1 << 19 else SECTOR // 2
                self.change("erase", rest & -size, self.nor(rest & -size, size), b"\xff" * size)
        elif code == 0x05:
            self.busy = max(0, self.busy - 1)
            self.rx.extend([0x11 if self.busy else 0] * (rest >> 5 & 0x1FFF))

    def change(self, kind, at, old, new):
        self.changes.append((kind, at, len(new)))
        self.busy = 3
        if not self.sticks:
            return
        here = self.cut and len(self.changes) == self.cut[0]
        self.set_nor(at, torn(self.random, old, new, self.cut[1]) if here else new)
        if here:
            self.stopped = "power cut"
            self.uc.emu_stop()


def torn(rng, old, new, how):
    """What is on the flash after a cut: 'after' all of it, 'begun' nearly nothing, 'torn' any mixture of bits."""
    if how == "after":
        return new
    chance = {"begun": 0.02, "torn": rng.random()}[how]
    out = bytearray(old)
    for i, (o, n) in enumerate(zip(old, new)):
        for bit in range(8):
            if (o ^ n) >> bit & 1 and rng.random() < chance:
                out[i] ^= 1 << bit
    return bytes(out)


class Start:
    """What one start did."""

    def __init__(self, chip, went):
        self.chip, self.went, self.changes, self.flash = chip, went, chip.changes, chip.nor(0, NOR_SIZE)

    def __repr__(self):
        return f"{self.went} {self.chip.fault or ''}"


def start(flash, entries=(IO_LOCAL, A, B), guard=0x1234_5678, limit=60_000_000, watch=False, **options):
    """One start from the first sector. went: a name in NAMES, 'updater' (BOOT2's choice), 'power cut', 'restart'."""
    if struct.unpack_from("<I", flash, FIRST)[0] != MAGIC:
        return Start(Chip(flash), "updater")
    chip = Chip(flash, **options)
    if chip.nor32(FIRST + 0x64) == OLD_START:
        return Start(chip, "today's switcher")
    chip.uc.mem_write(GUARD, struct.pack("<I", guard))
    for base in entries:
        chip.stop_at(0x1000_0000 + base + 0x14, NAMES[base])
    if watch:
        strict(chip)
    went = chip.run(0x1000_0000 + FIRST + 0x10, limit=limit)
    return Start(chip, went or "lost")


def strict(chip):
    """Stop on any instruction outside the first sector, the switcher and its copy in fast memory, and on any use
    of the flash while it is held for a change."""
    def code(uc, address, size, _):
        fast = 0x10_0000 <= address < 0x10_1000
        own = 0x1000_0000 + SWITCHER <= address < 0x1000_0000 + SWITCHER + SECTOR or \
            0x1000_0000 + FIRST <= address < 0x1000_0000 + FIRST + 0x20
        if not fast and (not own or chip.registers.get(HOLD, 0) & 0x100):
            chip.fault = chip.fault or f"runs at {address:#x}"

    def data(uc, access, address, size, value, _):
        if address >> 24 in (0x10, 0x30) and chip.registers.get(HOLD, 0) & 0x100:
            chip.fault = chip.fault or f"reads {address:#x} while the flash is busy, at {uc.reg_read(UC_ARM_REG_PC):#x}"
    chip.uc.hook_add(UC_HOOK_CODE, code)
    chip.uc.hook_add(UC_HOOK_MEM_READ, data)
