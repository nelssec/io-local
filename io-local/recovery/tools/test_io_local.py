#!/usr/bin/env python3
"""io-local itself, built with the switch `new-switcher`, started by the new switcher in the emulator: how it counts
its starts, what a crash costs it, and that it leaves the maker's package on the storage chip alone.

Builds it first (build.py). It runs up to `io_local_main`; from there single functions of it are called. Nothing here
has been on hardware. The switch is off in every build for the glasses (`build-candidate.sh`).
"""
import itertools
import random
import struct
import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
import build  # noqa: E402
import glasses as g  # noqa: E402
import nand_package as nand  # noqa: E402
from machine import EXCHANGE, Machine  # noqa: E402
from test_nand_package import TABLE, block0  # noqa: E402

SWITCHER = build.skeleton()["switcher"]
IMAGE, ELF = build.io_local("new-switcher")
READY = struct.pack("<II", 0x4B4F_5453, 0xFFFF_FFFF ^ 0x4B4F_5453)
BLANK, USED = b"\xff" * 16, bytes(4) + b"\xff" * 12
BUFFER = EXCHANGE + 0x1000


def flash(tries=0, package=False):
    out = bytearray(b"\xff" * g.NOR_SIZE)
    parts = [(g.FIRST, g.first_sector()), (g.SWITCHER, SWITCHER), (g.IO_LOCAL, IMAGE), (g.A, g.seal(g.A)), (g.B, g.seal(g.B))]
    parts += [(g.TRIES + 0x200 * n, bytes(4)) for n in range(tries)] + [(g.PACKAGE, READY)] * package
    for at, data in parts:
        out[at:at + len(data)] = data
    return out


class IoLocal(Machine):
    def __init__(self, image, **options):
        chip = {n: page for n in range(64) if (page := block0()[n * nand.PAGE:(n + 1) * nand.PAGE]).strip(b"\xff")}
        super().__init__(image, ELF, nand=chip, **options)
        self.stop_at(self.names["io_local_main"] & ~1, "main")

    def begin(self, guard=0x1234_5678):
        self.uc.mem_write(g.GUARD, struct.pack("<I", guard))
        return self.run(0x1000_0000 + g.FIRST + 0x10, limit=0) or "lost"

    def named(self, *parts):
        """The one name with all of these in it: these functions have none that lasts."""
        found = {name for name in self.names if all(part in name for part in parts) and "Thunk" not in name and "WORDS" not in name and not name.startswith("_RNC")}
        assert len(found) == 1, found
        return found.pop()

    def tries(self):
        return [bytes(self.nor(g.TRIES + 0x200 * n, 16)) for n in range(2)]

    def image(self):
        return bytearray(self.nor(0, g.NOR_SIZE))


def started(image, **options):
    machine = IoLocal(image, **options)
    went = machine.begin()
    assert went == "main", (went, machine.fault)
    return machine


class Starts(unittest.TestCase):
    def test_the_image_fits(self):
        self.assertLessEqual(len(IMAGE), 0xB_E000)

    def test_a_start_costs_a_try_and_a_minute_gives_both_back(self):
        for tries in (0, 1):
            machine = started(flash(tries))
            self.assertEqual([t != BLANK for t in machine.tries()], [True, tries == 1])
            self.assertTrue(machine.call("rearm_boot_latch"))
            self.assertEqual(machine.nor(g.TRIES, g.SECTOR), b"\xff" * g.SECTOR)
            before = len(machine.changes)
            machine.call("rearm_boot_latch")
            self.assertEqual(len(machine.changes), before, "nothing to give back: nothing is erased")

    def crash(self, machine):
        self.assertEqual(machine.go(machine.names["_io_local_fault_bus"]), "restart", machine.fault)
        return machine.image()

    def test_two_crashes_in_the_first_minute_end_in_the_recovery(self):
        image = self.crash(started(flash()))
        self.assertEqual([image[g.TRIES:g.TRIES + 4], image[g.TRIES + 0x200:g.TRIES + 0x210]], [bytes(4), BLANK], "its start has cost the try already")
        self.assertNotEqual(image[g.TRIES + 0x100:g.TRIES + 0x110], BLANK, "and what happened is written down")
        image = self.crash(started(image))
        self.assertEqual(IoLocal(image).begin(), "recovery A")

    def test_a_crash_after_the_first_minute_costs_one_try_of_two(self):
        machine = started(flash())
        machine.call("rearm_boot_latch")
        image = self.crash(machine)
        self.assertEqual([bytes(image[g.TRIES + 0x200 * n:g.TRIES + 0x200 * n + 16]) for n in range(2)], [USED, BLANK])
        self.assertNotEqual(image[g.TRIES + 0x100:g.TRIES + 0x110], BLANK)
        machine = started(image)
        good = machine.image()
        self.assertEqual(IoLocal(self.crash(machine)).begin(), "recovery A", "the next one soon after it")
        machine = started(image)
        self.assertEqual(machine.image(), good)
        machine.call("rearm_boot_latch")
        self.assertEqual(machine.tries(), [BLANK] * 2, "or all is forgiven")

    def test_a_deliberate_end_starts_the_recovery(self):
        for rearmed in (False, True):
            machine = started(flash())
            if rearmed:
                machine.call("rearm_boot_latch")
            machine.call("spend_boot_latch")
            self.assertNotIn(BLANK, machine.tries())
            changes = len(machine.changes)
            machine.call("spend_boot_latch")
            self.assertEqual(len(machine.changes), changes, "used up once")
            self.assertEqual(IoLocal(machine.image()).begin(), "recovery A")

    def test_a_torn_record_is_given_back_too(self):
        image = flash()
        image[g.TRIES + 0x203] = 0x7F
        machine = started(image)
        machine.call("rearm_boot_latch")
        self.assertEqual(machine.nor(g.TRIES, g.SECTOR), b"\xff" * g.SECTOR)

    def test_power_cuts_while_it_changes_its_records(self):
        """Whatever the cut leaves, the next start is io-local's or a recovery's, and io-local starts at most twice more."""
        count = 0
        for name, tries, rearmed in (("rearm_boot_latch", 0, False), ("rearm_boot_latch", 1, False), ("spend_boot_latch", 0, True), ("spend_boot_latch", 0, False),
                                     ("spend_boot_latch_for_crash", 0, True)):
            for how, seed in itertools.product(("begun", "torn", "after"), range(4)):
                machine = started(flash(tries))
                if rearmed:
                    machine.call("rearm_boot_latch")
                machine.cut, machine.random = (len(machine.changes) + 1, how), random.Random(seed)
                machine.call(name)
                self.assertEqual(machine.stopped, "power cut")
                image, seen = machine.image(), []
                for _ in range(4):
                    result = g.start(image)
                    seen.append(result.went)
                    image = bytearray(result.flash)
                with self.subTest(name=name, tries=tries, rearmed=rearmed, how=how, seen=seen):
                    self.assertIn(seen, [["io-local"] * n + ["recovery A"] * (4 - n) for n in range(3)])
                count += 1
        self.assertEqual(count, 60)


class ThePackage(unittest.TestCase):
    """The maker's package, once checked, is the way back to stock: io-local keeps its sound above it."""

    def look(self, package):
        machine = started(flash(package=package))
        state = machine.names[machine.named("audio_store5STATE")]
        machine.uc.mem_write(machine.names[machine.named("store_backup10NAND_READY")], b"\1")      # the chip said its name: main does this
        machine.call(machine.named("audio_store4look"), state)
        self.assertEqual(machine.nand.lock, 0, "the chip's own lock is off, so only io-local's own rule holds")
        return machine, state

    def ring(self, machine):
        machine.uc.mem_write(BUFFER, bytes(1200))
        machine.call(machine.named("audio_store4ring"), BUFFER)
        words = struct.unpack("<600H", machine.uc.mem_read(BUFFER, 1200))
        return sorted({word for word in words if 465 <= word < 1004} & set(TABLE) - {539})

    def test_where_sound_may_go(self):
        self.assertEqual(self.ring(self.look(False)[0])[:2], [467, 468])
        blocks = self.ring(self.look(True)[0])
        self.assertEqual((blocks[0], blocks[-1]), (nand.END, 1003))

    def test_not_a_block_of_it_is_erased_or_written(self):
        for package in (False, True):
            for block, free in ((465, not package), (nand.END - 1, not package), (nand.END, True), (1003, True)):
                machine, _ = self.look(package)
                before = len(machine.nand.changes)
                machine.call(machine.named("audio_store", "Chip", "AudioChip5erase"), 0, block)
                self.assertEqual(machine.nand.changes[before:], [("erase", block)] * free, (package, block))
                machine.call(machine.named("audio_store", "Chip", "AudioChip7program"), 0, 64 * block + 5, BUFFER)
                self.assertEqual(machine.nand.changes[before:], [("erase", block), ("program", 64 * block + 5)] * free, (package, block))

    def test_its_root_blocks_stay(self):
        for package in (False, True):
            machine, state = self.look(package)
            for block in (465, 466):
                machine.nand.pages[64 * block] = b"littlefs".ljust(nand.PAGE, b"\0")
            before = len(machine.nand.changes)
            machine.call(machine.named("audio_store4take"), state, 0)
            self.assertEqual(machine.nand.changes[before:], [] if package else [("erase", 465), ("erase", 466)])


if __name__ == "__main__":
    unittest.main()
