#!/usr/bin/env python3
"""The new switcher and the recovery program's own flash changes, in the emulator, with a power cut at every step.

Builds both first (build.py). Nothing here has been on hardware; see glasses.py for what is modelled.
"""
import itertools
import random
import struct
import sys
import unittest
from pathlib import Path

from unicorn.arm_const import UC_ARM_REG_LR

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
import boot2_check as boot2  # noqa: E402
import build  # noqa: E402
import glasses as g  # noqa: E402
import stock  # noqa: E402
from machine import symbols as symbols_of  # noqa: E402
from soc import Soc  # noqa: E402

IMAGES = build.skeleton()
SWITCHER = IMAGES["switcher"].ljust(g.SECTOR, b"\xff")
READY = struct.pack("<II", 0x4B4F_5453, 0xFFFF_FFFF ^ 0x4B4F_5453)
UPDATER, WHY_OTA = stock.read("nuttx_ota.bin")
STOCK, WHY_AP = stock.read("nuttx_ap.bin")
# The rule the owner has not confirmed yet: choice/src/lib.rs has it, and everything here follows.
NEEDS_PACKAGE = "UPDATER_NEEDS_PACKAGE: bool = true;" in (HERE.parent / "choice/src/lib.rs").read_text()
# The same for the maker's flag: whether stage 5 puts the new switcher on trial.
ON_TRIAL = "NEW_SWITCHER_ON_TRIAL: bool = true;" in (HERE.parent / "choice/src/lib.rs").read_text()
PENDING = ("program", 0x18_8020, struct.pack("<4I", boot2.OTAV, boot2.PEND, 0xFFFF_FFFF, 0xFFFF_FFFF))
CUTS = [("after", 0), ("begun", 1), ("begun", 2), ("torn", 3), ("torn", 4), ("torn", 5), ("torn", 6)]


def flash(io_local=True, a=True, b=True, tries=0, starts=(0, 0), package=False, start_word=g.NEW_START, turn=None):
    out = bytearray(b"\xff" * 0x100_0000)
    out[g.FIRST:g.FIRST + g.SECTOR] = g.first_sector(start_word)
    out[g.SWITCHER:g.SWITCHER + g.SECTOR] = SWITCHER
    for base, there in ((g.IO_LOCAL, io_local), (g.A, a), (g.B, b)):
        if there:
            image = g.seal(base, b"program")
            out[base:base + len(image)] = image
            if there == "damaged":
                out[base + 0x333] ^= 4
    for n in range(tries):
        out[g.TRIES + 0x200 * n:g.TRIES + 0x200 * n + 4] = bytes(4)
    for at, used in zip((g.STARTS_A, g.STARTS_B), starts):
        for n in range(used):
            out[at + 16 * n:at + 16 * n + 4] = bytes(4)
    if package:
        out[g.PACKAGE:g.PACKAGE + 8] = READY
    if turn:
        out[g.TURN:g.TURN + 8] = g.TURNS[turn]
    return out


def expected(io_local, a, b, tries, starts, package):
    """The rules of recovery-choice, written a second time."""
    good = {"io-local": io_local is True, "recovery A": a is True, "recovery B": b is True}
    order = ["io-local"] * (tries < 2) + ["recovery A"] * (starts[0] < 8) + ["recovery B"] * (starts[1] < 8)
    if NEEDS_PACKAGE and not package:
        order += sorted(["recovery A", "recovery B"], key=lambda n: starts[n == "recovery B"]) + ["io-local"]
    return next((name for name in order if good[name]), "restart")


def settle(test, image, most=40):
    """Start until a program runs or BOOT2 has the updater. Restarts in between are fine, getting stuck is not."""
    for _ in range(most):
        result = g.start(image)
        image = bytearray(result.flash)
        if result.went != "restart":
            break
    test.assertIn(result.went, (*g.NAMES.values(), "updater"), result)
    for base, name in g.NAMES.items():
        if result.went == name:
            test.assertTrue(g.whole(image, base), name)
    return result


class Switcher(unittest.TestCase):
    def test_size_and_place(self):
        self.assertLessEqual(len(IMAGES["switcher"]), 0x2000)
        self.assertEqual(g.OLD_START & ~(1 << 13), g.NEW_START, "one bit, cleared, leads from today's switcher to this")

    def test_every_state_of_the_flash(self):
        states = itertools.product((True, "damaged", False), (True, "damaged"), (True, False), (0, 1, 2), ((0, 0), (8, 3), (8, 8), (9, 8), (512, 512)),
                                   (False, True))
        count = 0
        for state in states:
            with self.subTest(state=state):
                result = g.start(flash(*state))
                self.assertEqual(result.went, expected(*state), result)
                magic = struct.unpack_from("<I", result.flash, g.FIRST)[0]
                self.assertEqual(magic, 0 if result.went == "restart" else g.MAGIC)
                count += 1
        self.assertEqual(count, 360)

    def test_what_it_writes(self):
        for state, change in {(True, True, True, 0): ("program", g.TRIES, 16), (True, True, True, 1): ("program", g.TRIES + 0x200, 16),
                              (True, True, True, 2): ("program", g.STARTS_A, 16), (True, False, True, 2): ("program", g.STARTS_B, 16),
                              (False, False, False, 0): ("program", g.FIRST, 16)}.items():
            before = flash(*state)
            result = g.start(before)
            self.assertEqual(result.changes, [change])
            changed = [i for i in range(len(before)) if before[i] != result.flash[i]] if before != result.flash else []
            self.assertTrue(all(change[1] <= i < change[1] + 16 for i in changed))
            self.assertEqual(result.flash[change[1]:change[1] + 4], bytes(4))
            if change[1] == g.FIRST:
                self.assertLess(max(changed), g.FIRST + 4, "the rest of the maker's first sector stays")

    def test_a_start_given_away_is_used_up_first_and_is_for_one_start(self):
        for turn, state in itertools.product((g.A, g.B), itertools.product((True, False), (True, "damaged"), (True, "damaged"), (0, 2), ((0, 0), (8, 8)))):
            with self.subTest(turn=turn, state=state):
                before = flash(*state, turn=turn)
                first = g.start(before)
                if state[1 if turn == g.A else 2] is True:
                    self.assertEqual((first.went, first.changes), (g.NAMES[turn], [("program", g.TURN, 16)]))
                    self.assertEqual(first.flash[g.TURN:g.TURN + 16], bytes(16))
                    before = bytearray(first.flash)
                    first = g.start(before)
                self.assertEqual(first.went, expected(*state, False), "and then as ever")
        self.assertEqual(g.start(flash(turn=g.B), sticks=False).went, "recovery A", "never without using it up")
        self.assertEqual(g.start(flash(turn=g.B), guard=g.WRITING).went, "recovery A")

    def test_works_with_one_flash_chip_too(self):
        self.assertEqual(g.start(flash(), dual=False).went, "io-local")

    def test_runs_only_its_own_code_and_leaves_the_flash_alone_while_it_is_busy(self):
        for state in ((True, True, True, 0), (False, True, True, 0), (False, False, False, 0)):
            result = g.start(flash(*state), watch=True)
            self.assertIsNone(result.chip.fault)

    def test_a_flash_that_cannot_be_written_leads_to_the_recovery(self):
        self.assertEqual(g.start(flash(), sticks=False).went, "recovery A")

    def test_a_hang_while_writing_leads_to_the_recovery_at_the_next_start(self):
        result = g.start(flash(), guard=g.WRITING)
        self.assertEqual((result.went, result.changes), ("recovery A", []))
        self.assertEqual(struct.unpack("<I", result.chip.uc.mem_read(g.GUARD, 4))[0], 0x4F52_4E47, "and only then")
        self.assertEqual(g.start(flash(), hangs=True, limit=400_000_000).went, "recovery A")

    def test_the_watchdog_is_on_and_not_long_when_a_program_starts(self):
        chip = g.start(flash()).chip
        self.assertEqual((chip.registers[0x4008_2008], chip.registers[0x4008_2000]), (3, 65535))

    def test_programs_that_never_get_well(self):
        image, seen = flash(package=True), []
        for _ in range(22):
            result = g.start(image)
            image = bytearray(result.flash)
            seen.append(result.went)
        self.assertEqual(seen, ["io-local"] * 2 + ["recovery A"] * 8 + ["recovery B"] * 8 + ["restart"] + ["updater"] * 3)

    @unittest.skipIf(STOCK is None or UPDATER is None, WHY_AP or WHY_OTA)
    def test_from_boot2_through_the_makers_first_sector_to_each_program(self):
        """BOOT2's code, then the maker's first sector with only our start word in it, then the real binaries."""
        sector = bytearray(STOCK[:g.SECTOR])
        struct.pack_into("<I", sector, 0, g.MAGIC)
        struct.pack_into("<I", sector, 0x64, g.NEW_START)
        for tries, a, name in ((0, True, "io-local"), (2, True, "recovery A"), (2, False, "recovery B")):
            image = flash(tries=tries)
            image[g.FIRST:g.FIRST + g.SECTOR] = sector
            for base, there, copy in ((g.A, a, "a"), (g.B, True, "b")):
                image[base:base + 0x1000] = (IMAGES[f"recovery-{copy}"] if there else b"").ljust(0x1000, b"\xff")
            verdict = boot2.check(UPDATER, bytes(image[g.FIRST:0xD5_0000]))
            self.assertTrue(verdict.accepted, verdict)
            self.assertEqual(g.start(image).went, name)

    def test_time_for_the_largest_program(self):
        """Checksums over a full io-local slot, in instructions: today's switcher does the same sum before each start."""
        image = flash()
        image[g.IO_LOCAL:g.IO_LOCAL + 0xB_E000] = g.seal(g.IO_LOCAL, size=0xB_E000)
        self.assertEqual(g.start(image, limit=12_000_000).went, "io-local", "fewer than 12 million instructions")

    @unittest.skipIf(STOCK is None, WHY_AP)
    def test_memory_power_on_is_the_makers(self):
        def accesses(run, soc):
            seen, read, write = [], soc.mmio_read, soc.mmio_write
            interesting = lambda a: a >> 12 in (0x4_0080, 0x4_0085) or a >> 24 == 0x50
            soc.mmio_read = lambda a: (interesting(a) and seen.append(("read", a)), read(a))[1]
            soc.mmio_write = lambda a, v: (interesting(a) and seen.append(("write", a, v)), write(a, v))[1]
            run(soc)
            return seen
        rng = random.Random(1)
        for state in (*range(16), *range(0x100, 0x110), 0x2F0, 0x3FF):
            noise = {r: rng.getrandbits(32) for r in (0x4008_00DC, 0x4008_00E0, 0x4008_017C, 0x4008_0198, 0x5004_1000, 0x5005_3000)}

            def theirs(soc):
                soc.stop_at(0x2308_0000, "returned")
                soc.uc.reg_write(UC_ARM_REG_LR, 0x2308_0001)
                self.assertEqual(soc.run(0x1019_60F8), "returned", soc.fault)

            def ours(soc):
                soc.stop_at(0x1000_0000 + g.IO_LOCAL + 0x14, "io-local")
                self.assertEqual(soc.run(0x1000_0000 + g.SWITCHER), "io-local", soc.fault)
            registers = {0x4008_5044: state, **noise}
            one = accesses(theirs, Soc([(g.FIRST, STOCK)], dict(registers)))
            chip = g.Chip(flash())
            chip.registers.update(registers)
            self.assertEqual(accesses(ours, chip), one, hex(state))


class PowerCuts(unittest.TestCase):
    """Something that works is chosen after a cut at any change of the flash, whatever the cut left behind."""

    def test_in_every_write_of_the_switcher(self):
        cuts = 0
        for state in itertools.product((True, "damaged"), (True, False), (True, False), (0, 1, 2), ((0, 0), (7, 0), (8, 8)), (False, True)):
            for how, seed in CUTS:
                with self.subTest(state=state, how=how, seed=seed):
                    cut = g.start(flash(*state), cut=(1, how), seed=seed)
                    if not cut.changes:                          # io-local as the last thing left starts without a record
                        self.assertEqual((cut.went, expected(*state), state[3]), ("io-local", "io-local", 2))
                        continue
                    cuts += 1
                    self.assertEqual(cut.went, "power cut")
                    later = settle(self, bytearray(cut.flash)).went.replace("updater", "restart")
                    # As if the start had not been, or as if it had failed. Nothing else.
                    io, a, b, tries, (used_a, used_b), package = state
                    failed = {"io-local": (io, a, b, tries + 1, (used_a, used_b), package),
                              "recovery A": (io, a, b, tries, (used_a + 1, used_b), package),
                              "recovery B": (io, a, b, tries, (used_a, used_b + 1), package)}
                    self.assertIn(later, (expected(*state), expected(*failed.get(expected(*state), state))))
        self.assertGreater(cuts, 900)

    def test_while_a_start_given_away_is_used_up(self):
        for turn, io_local, tries in itertools.product((g.A, g.B), (True, False), (0, 2)):
            for how, seed in CUTS:
                with self.subTest(turn=turn, io_local=io_local, tries=tries, how=how, seed=seed):
                    cut = g.start(flash(io_local, tries=tries, turn=turn), cut=(1, how), seed=seed)
                    self.assertEqual((cut.went, cut.changes[0][1]), ("power cut", g.TURN))
                    later = settle(self, bytearray(cut.flash)).went
                    self.assertIn(later, (g.NAMES[turn], expected(io_local, True, True, tries, (0, 0), False)))

    def test_again_and_again(self):
        """Cuts at random, start after start: 400 starts, none of them stuck."""
        rng = random.Random(7)
        for package in (False, True):
            image = flash(package=package)
            for n in range(200):
                if rng.random() < 0.6:
                    image = bytearray(g.start(image, cut=(1, rng.choice(("begun", "torn", "after"))), seed=n).flash)
                last = settle(self, image)
                if last.went == "updater":
                    self.assertTrue(package or not NEEDS_PACKAGE)
                    break
                image = bytearray(last.flash)

    @unittest.skipIf(UPDATER is None, WHY_OTA)
    def test_a_half_cleared_word_makes_boot2_take_the_updater(self):
        gone = 0
        for how, seed in [("torn", n) for n in range(30)] + [("begun", n) for n in range(10)]:
            cut = g.start(flash(False, False, False), cut=(1, how), seed=seed)
            word = struct.unpack_from("<I", cut.flash, g.FIRST)[0]
            accepted = boot2.check(UPDATER, bytes(cut.flash[g.FIRST:g.FIRST + 0x2000])).accepted
            self.assertEqual(accepted, word == g.MAGIC)
            gone += not accepted
        self.assertGreater(gone, 20)


class Recovery(unittest.TestCase):
    """The recovery program itself, both copies, started by the switcher."""

    def run_it(self, copy, image, request=0, rounds=400, **options):
        base, name = {"a": (g.A, "recovery A"), "b": (g.B, "recovery B")}[copy]
        chip = g.Chip(image, step=60_000, **options)
        self.symbols = symbols(copy)
        writes = chip.mmio_write

        def feeding(address, value):
            writes(address, value)
            if address == 0x4008_2000:
                fed.append(chip.now)
                if request and len(fed) == 6:
                    chip.uc.mem_write(self.symbols["RECOVERY_REQUEST"], struct.pack("<I", request))
                if len(fed) >= rounds:
                    chip.stopped = "running"
                    chip.uc.emu_stop()
        fed = []
        chip.mmio_write = feeding
        chip.run(0x1000_0000 + g.FIRST + 0x10, limit=400_000_000)
        self.assertIsNone(chip.fault)
        self.fed = fed
        return g.Start(chip, chip.stopped or "lost")

    def image(self, copy, **state):
        out = flash(**{"io_local": False, "a": False, "b": False, **state})
        base = {"a": g.A, "b": g.B}[copy]
        out[base:base + len(IMAGES[f"recovery-{copy}"])] = IMAGES[f"recovery-{copy}"]
        return out

    def test_both_copies_run_and_feed_the_watchdog(self):
        for copy in "ab":
            result = self.run_it(copy, self.image(copy), rounds=60)
            self.assertEqual(result.went, "running")
            gaps = [b - a for a, b in zip(self.fed[5:], self.fed[6:])]
            self.assertLess(max(gaps), 6_000_000, "fed at least once a second; the limit is 16 s")

    def test_after_a_quiet_minute_its_starts_are_forgotten(self):
        for copy, at, used in (("a", g.STARTS_A, (5, 0)), ("b", g.STARTS_B, (0, 5))):
            image = self.image(copy, starts=used)
            self.assertEqual(self.run_it(copy, image, rounds=60).flash[at:at + 0x60], (bytes(4) + b"\xff" * 12) * 5 + bytes(4)
                             + struct.pack("<3I", 1 << 25 | 0xA0, 1 << 19, 0x4F4D_5558))
            self.assertEqual(self.run_it(copy, image).flash[at:at + g.SECTOR], b"\xff" * g.SECTOR)

    def test_io_local_can_be_tried_again(self):
        image = self.image("a", io_local=True, tries=2)
        result = self.run_it("a", image, request=1)
        self.assertEqual(result.went, "restart")
        self.assertEqual(g.start(bytearray(result.flash)).went, "io-local")

    def test_a_damaged_io_local_is_not_tried_again(self):
        result = self.run_it("a", self.image("a", io_local="damaged", tries=2), request=1, rounds=30)
        self.assertEqual((result.went, len(result.changes)), ("running", 1))

    def test_back_to_stock_only_with_a_checked_package(self):
        self.assertEqual(self.run_it("b", self.image("b"), request=2, rounds=30).went, "running")
        result = self.run_it("b", self.image("b", package=True), request=2)
        self.assertEqual(result.went, "restart")
        self.assertEqual(g.start(bytearray(result.flash)).went, "updater")

    def test_power_cuts_in_its_own_changes(self):
        for copy, request, state in (("a", 1, dict(io_local=True, tries=2, b=True)), ("b", 1, dict(io_local=True, tries=2, a="damaged")),
                                     ("a", 0, dict(starts=(5, 0))), ("b", 0, dict(starts=(0, 7))), ("a", 2, dict(package=True))):
            for how, seed in CUTS:
                with self.subTest(copy=copy, request=request, how=how, seed=seed):
                    result = self.run_it(copy, self.image(copy, **state), request=request, cut=(2, how), seed=seed)
                    self.assertEqual(result.went, "power cut")
                    later = settle(self, bytearray(result.flash))
                    if later.went == "updater" and not NEEDS_PACKAGE and request == 0:
                        continue        # the price of that rule: a cut while the marks are erased reads as 8 bad starts
                    self.assertEqual(later.went == "updater", request == 2 and
                                     struct.unpack_from("<I", result.flash, g.FIRST)[0] != g.MAGIC)


def symbols(copy):
    """Name -> address, from the program's ELF."""
    import os
    folder = Path(os.environ.get("CARGO_TARGET_DIR", HERE.parent / "target")) / build.TARGET / "release"
    return symbols_of((folder / f"skeleton-{copy}").read_bytes())


class Sequences(unittest.TestCase):
    """Longer jobs, as lists of single changes that a program on the glasses would make, cut after or inside each.
    The programs that would do this do not exist yet: this tests the order, for whoever writes them."""

    @staticmethod
    def write(base, data):
        """Erase and program an area sector by sector, from its first byte on."""
        for at in range(0, len(data), g.SECTOR):
            yield "erase", base + at, b"\xff" * g.SECTOR
            for page in range(at, min(at + g.SECTOR, len(data)), 512):
                yield "program", base + page, data[page:page + 512]

    def cut_everywhere(self, image, steps, check):
        steps, rng, count = list(steps), random.Random(11), 0
        for at, (kind, where, data) in enumerate(steps):
            old = bytes(image[where:where + len(data)])
            new = data if kind == "erase" else bytes(o & n for o, n in zip(old, data))
            for how in ("begun", "torn", "after"):
                image[where:where + len(data)] = g.torn(rng, old, new, how)
                with self.subTest(step=at, of=len(steps), kind=kind, where=hex(where), how=how):
                    check(bytearray(image), at, how)
                count += 1
        return count

    def test_replacing_the_other_recovery_copy(self):
        new = g.seal(g.B, b"newer" * 500)

        def check(image, at, how):
            image[g.TRIES:g.TRIES + 4] = image[g.TRIES + 0x200:g.TRIES + 0x204] = bytes(4)       # io-local is out
            self.assertEqual(g.start(image).went, "recovery A")
            image[g.A + 0x100] ^= 1                                                             # A gone as well: B only when whole
            went = g.start(image).went
            self.assertEqual(went, "recovery B" if g.whole(image, g.B) else "io-local" if NEEDS_PACKAGE else "restart")
        self.assertEqual(self.cut_everywhere(flash(), self.write(g.B, new), check), 27)

    def test_updating_io_local(self):
        """The tries are used up before the first erase and given back after the last program."""
        new = g.seal(g.IO_LOCAL, b"newer" * 500)
        steps = [("program", g.TRIES, bytes(16)), ("program", g.TRIES + 0x200, bytes(16)), *self.write(g.IO_LOCAL, new),
                 ("erase", g.TRIES, b"\xff" * g.SECTOR)]

        def check(image, at, how):
            went = g.start(image).went
            if at == len(steps) - 1 and how == "after":
                self.assertEqual(went, "io-local")
            self.assertIn(went, ("io-local", "recovery A"))
            if went == "io-local":
                self.assertTrue(g.whole(image, g.IO_LOCAL))
        self.cut_everywhere(flash(), steps, check)

    def test_the_switch_from_todays_switcher(self):
        """Stage 5 of the study: both copies, the new switcher, then one bit. Until that bit today's switcher and
        io-local are untouched; from it on everything the new one needs is there."""
        image = flash(a=False, b=False, start_word=g.OLD_START)
        image[g.SWITCHER:g.SWITCHER + g.SECTOR] = b"stock's last bytes".ljust(g.SECTOR, b"\xff")
        image[0xA9_A000:0xA9_C000] = old = random.Random(3).randbytes(0x2000)
        steps = [*self.write(g.A, IMAGES["recovery-a"]), *self.write(g.B, IMAGES["recovery-b"]), *self.write(g.SWITCHER, SWITCHER),
                 ("program", g.FIRST + 0x60, struct.pack("<IIII", 0xFFFF_FFFF, g.NEW_START, 0xFFFF_FFFF, 0xFFFF_FFFF))]
        seen = set()

        def check(image, at, how):
            self.assertEqual(image[0xA9_A000:0xA9_C000], old)
            self.assertTrue(g.whole(image, g.IO_LOCAL))
            went = g.start(image).went
            seen.add(went)
            if went != "today's switcher":
                self.assertEqual(at, len(steps) - 1)
                self.assertEqual(went, "io-local")
                self.assertTrue(g.whole(image, g.A) and g.whole(image, g.B))
        self.cut_everywhere(image, steps, check)
        self.assertEqual(seen, {"today's switcher", "io-local"})

    @unittest.skipIf(UPDATER is None, WHY_OTA)
    def test_the_makers_flag_with_the_switch(self):
        """What BOOT2's code makes of stage 5, start after start, for the value NEW_SWITCHER_ON_TRIAL has.
        On trial, the flag is written after the start word: a cut before it leaves the switch as it is without a trial."""
        image = flash(start_word=g.OLD_START)
        steps = [("program", g.FIRST + 0x60, struct.pack("<IIII", 0xFFFF_FFFF, g.NEW_START, 0xFFFF_FFFF, 0xFFFF_FFFF)), *[PENDING] * ON_TRIAL]

        def boots(image, count):
            seen = []
            for _ in range(count):
                soc, _ = boot2.run_boot2(UPDATER, bytes(image[g.FIRST:0xD5_0000]), bytes(image[boot2.FLAG:boot2.FLAG + 0x1000]))
                image[boot2.FLAG:boot2.FLAG + 0x1000] = soc.nor(boot2.FLAG, 0x1000)
                seen.append(soc.stopped)
            return seen
        ends = set()

        def check(image, at, how):
            self.assertEqual(image[g.FIRST + 0x10:g.FIRST + 0x20], g.first_sector()[0x10:0x20])
            seen = boots(image, 4)
            ends.add(tuple(seen))
            if at == 1 and how == "after":
                self.assertEqual(seen, ["application"] + ["updater"] * 3, "one start, and stock if nobody confirms it")
        self.cut_everywhere(image, steps, check)
        always = ("application",) * 4
        self.assertEqual(ends, {always, ("application", "updater", "updater", "updater")} if ON_TRIAL else {always})
        if ON_TRIAL:                    # confirmed after the first start, as the recovery does it once a phone is there
            image = flash()
            image[PENDING[1]:PENDING[1] + 16] = PENDING[2]
            self.assertEqual(boots(image, 1), ["application"])
            image[PENDING[1] + 4:PENDING[1] + 8] = bytes(4)
            self.assertEqual(boots(image, 4), list(always))


if __name__ == "__main__":
    unittest.main()
