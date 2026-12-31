#!/usr/bin/env python3
"""The real recovery program, both copies, started and used in the emulator, and stock written back with the power
cut at every write step.

Builds everything first (build.py). The copies tested here are built with an approval that says "emulator only" and
with the sums of made-up files in place of stock's; one build without an approval is tested too. Without the maker's
updater (IO_LOCAL_STOCK) the starts that would end in it are skipped, with a message.
Nothing here has been on hardware; machine.py and phone.py say what is modelled.
"""
import hashlib
import json
import multiprocessing
import os
import random
import re
import struct
import sys
import unittest
from collections import Counter
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
import boot2_check as boot2  # noqa: E402
import build  # noqa: E402
import glasses as g  # noqa: E402
import nand_package as nand  # noqa: E402
import stock  # noqa: E402
from installer import FOLDER, Installer  # noqa: E402
from machine import SECOND, Machine, Radio  # noqa: E402
from lens_vectors import IMAGES, STATUS_JSON  # noqa: E402
from phone import ORDERS, STATUS, TELEMETRY, Phone, begin, envelope, pieces  # noqa: E402
from test_nand_package import TABLE, block0, carry_out  # noqa: E402
from test_package_check import rows  # noqa: E402

UPDATER, WHY_OTA = stock.read("nuttx_ota.bin")
STOCK, WHY_AP = stock.read("nuttx_ap.bin")
CORE, WHY_CORE = stock.read("nuttx_apc1.bin")
RULES = (HERE.parent / "choice/src/lib.rs").read_text()
ON_TRIAL = "NEW_SWITCHER_ON_TRIAL: bool = true;" in RULES       # the owner has not decided; the tests follow it
END, SECOND_CORE, TRIAL = 0xA9_A000, 0xDE_0000, 0x18_8020
RESTORING = struct.pack("<II", 0x5453_4552, 0xFFFF_FFFF ^ 0x5453_4552)
READY = struct.pack("<II", 0x4B4F_5453, 0xFFFF_FFFF ^ 0x4B4F_5453)
NO, DONE, FULL, BATTERY, NO_CORE, NOT_APPROVED, PACKAGE = range(7)
IMAGE, BROKEN = 7, 8
OPEN, ERASE, BYTES, WRITE, CHECK, BY_UPDATER, BY_US, IO_LOCAL, REPLACE, START_OTHER = range(1, 11)
ADVERTISING = (0x200A, b"\x01")

SWITCHER = build.skeleton()["switcher"]
SUMS = ["7c9fc6a9b2778f34b20da3e0e1c17b53", "6b2e9ba3fbc89da82a4d760a999e7d4b", "5b838cb8984fcbb723c7c6c98d086ae6",
        "58fa7259eb0dd3a5840a0af375dcdd62"]


def made_up_files():
    """As stock's in shape and nothing else: mostly blank, so that every single write can be cut."""
    rng, main = random.Random(5), bytearray(b"\xff" * 9_472_576)
    for sector, size in ((0, 8192), (1, 700), (2, 8192), (33, 1200), (500, 5000), (0x483, 8192), (0x484, 0xA40)):
        main[sector * g.SECTOR:sector * g.SECTOR + size] = rng.randbytes(size)
    main[:4] = b"\xff" * 4
    struct.pack_into("<HH", main, 0x10, 0x4814, 0x4700)
    # The maker's installer looks at the end of the second core's file: a word of the maker's, and the address.
    second = b"\xff" * 4 + b"second core." * 700 + struct.pack("<II", 0xBE57_341D, 0x3000_0000 + SECOND_CORE)
    return {"nuttx_ap.bin": bytes(main), "nuttx_bth.bin": b"\xff" * 4 + b"radio" * 700, "nuttx_apc1.bin": second,
            "pil_algo_vad_demo.dll": bytes.fromhex("57be0600") + b"sensor" * 900}


def with_sums(program, files):
    """The program with the lengths and sums of `files` in place of stock's, sealed again. Nothing else changes."""
    image = bytearray(program)
    for md5, data in zip(SUMS, files.values()):
        at = image.find(bytes.fromhex(md5))
        assert at > 0 and image.find(bytes.fromhex(md5), at + 1) < 0
        image[at - 4:at + 16] = struct.pack("<I", len(data)) + hashlib.md5(data).digest()
    return build.seal(image)


def staged(files):
    return {**{f"ota/{n}": d for n, d in files.items()}, "ota/OtaFileInfo.json": json.dumps(rows(files)).encode(),
            "ota/OtaRuntimeInfo.json": b'{"OsVersion": "1.0.8.22"}'}


def table_pages():
    table = block0()
    return {n: p for n in range(64) if (p := table[n * nand.PAGE:(n + 1) * nand.PAGE]).strip(b"\xff")}


ELVES = {}                              # the checksum in a copy's header -> its ELF


class Set:
    """One pair of copies, and the package they take for stock's."""

    def __init__(self, files, approval="emulator only", copy_b="emulator only", **options):
        built = build.program(approval=approval, copy_b=copy_b, **options)
        self.files, self.main = files, files["nuttx_ap.bin"]
        self.elf = {name: elf for name, (_, elf) in built.items()}
        self.image = {name: with_sums(image, files) for name, (image, _) in built.items()}
        ELVES.update({self.image[name][0x20:0x24]: elf for name, elf in self.elf.items()})
        self.steps = nand.build(staged(files), TABLE).steps
        self.nand = carry_out(self.steps, table_pages())

    def flash(self, a=True, b=True, tries=2, core=True, package=False, io_local=True, starts=(0, 0)):
        out = bytearray(b"\xff" * g.NOR_SIZE)
        if UPDATER:
            out[boot2.BOOT2:boot2.BOOT2 + len(UPDATER)] = UPDATER
        out[g.FIRST:g.FIRST + g.SECTOR] = g.first_sector()
        parts = [(g.SWITCHER, SWITCHER), *[(at, self.image[n]) for at, n, there in ((g.A, "recovery-a", a), (g.B, "recovery-b", b)) if there]]
        if io_local:
            parts.append((g.IO_LOCAL, g.seal(g.IO_LOCAL, b"io-local")))
        if core:
            parts.append((SECOND_CORE, struct.pack("<I", g.MAGIC)))
        if package:
            parts.append((g.PACKAGE, READY))
        parts += [(g.TRIES + 0x200 * n, bytes(4)) for n in range(tries)]
        parts += [(at + 16 * n, bytes(4)) for at, used in zip((g.STARTS_A, g.STARTS_B), starts) for n in range(used)]
        for at, data in parts:
            out[at:at + len(data)] = data
        return out

    def machine(self, flash, copy="recovery-a", nand=None, **options):
        at = PLACE[copy] + 0x20
        return Machine(flash, ELVES.get(bytes(flash[at:at + 4]), self.elf[copy]), nand=dict(self.nand if nand is None else nand), **options)

    def whole(self, flash):
        return struct.unpack_from("<I", flash, g.FIRST)[0] == g.MAGIC and flash[g.FIRST + 4:g.FIRST + len(self.main)] == self.main[4:]

    def settle(self, flash, most=14, chip=None, **options):
        """Start again and again until something runs. Returns what each start did, and the flash at the end.
        The last is "stock", or a program that was started whole: a recovery copy counts once it advertises."""
        seen = []
        for _ in range(most):
            if struct.unpack_from("<I", flash, g.FIRST)[0] != g.MAGIC:
                if UPDATER is None:
                    return [*seen, "updater"], flash
                files = {f"{FOLDER}/{n[4:]}": d for n, d in staged(self.files).items()}
                result = Installer(UPDATER, flash, files).run()
                flash = bytearray(result.soc.flash)
                seen.append(f"updater: {result}")
            elif struct.unpack_from("<I", flash, g.FIRST + 0x64)[0] != g.NEW_START:
                return [*seen, "stock" if self.whole(flash) else "half a program"], flash
            else:
                machine = self.machine(flash, nand=chip, **options)
                went = machine.start()
                if went == "recovery B":
                    machine = self.machine(flash, "recovery-b", nand=chip, **options)
                    went = machine.start()
                    name = "recovery B"
                else:
                    name = "recovery A" if went == "ready" else went
                if went == "ready":
                    went = machine.run_until(lambda m: ADVERTISING in m.radio.commands, 2000)
                flash = bytearray(machine.nor(0, g.NOR_SIZE))
                seen.append(name if went == "ready" else went if went == name else f"{name}: {went}")
                if machine.fault:
                    return [*seen, machine.fault], flash
                base = {name: base for base, name in g.NAMES.items()}.get(seen[-1])
                if base:
                    return [*seen, "whole" if g.whole(flash, base) else "a damaged program"], flash
        return [*seen, "never"], flash


PLACE = {"recovery-a": g.A, "recovery-b": g.B}
MADE_UP = Set(made_up_files())


def holding(chip, piece):
    return next(n for n, data in chip.items() if piece in data)


def talking(flash, copy="recovery-a", files=MADE_UP, guard=0x1234_5678, **options):
    """A started copy with a phone that has registered."""
    phone = Phone()
    machine = files.machine(flash, copy, radio=phone, **options)
    went = machine.start(guard)
    assert went == "ready", (went, machine.fault)
    assert machine.run_until(lambda m: ADVERTISING in phone.commands) == "ready", machine.fault
    phone.register(machine)
    return machine, phone


def later(machine, seconds):
    end = machine.now + seconds * SECOND
    return machine.run_until(lambda m: m.now > end, seconds + 1)


class Start(unittest.TestCase):
    def test_both_copies_start_feed_the_watchdog_and_the_chargers_and_advertise(self):
        for copy, state in (("recovery-a", {}), ("recovery-b", {"a": False})):
            with self.subTest(copy=copy):
                machine = MADE_UP.machine(MADE_UP.flash(**state), copy)
                self.assertEqual(machine.start(), "ready", machine.fault)
                self.assertEqual(later(machine, 60), "ready", machine.fault)
                self.assertLess(machine.longest, 2 * SECOND, "the limit is 16 s")
                self.assertIn(ADVERTISING, machine.radio.commands)
                fed = Counter(side for side, _, _ in machine.buses[0x4000_6000].written)
                self.assertGreater(min(fed[0x36], fed[0x76]), 60, "about twice a second")

    def test_nobody_there_costs_a_start_and_a_phone_gives_all_of_them_back(self):
        for copy, at, state in (("recovery-a", g.STARTS_A, dict(starts=(3, 0))), ("recovery-b", g.STARTS_B, dict(a=False, starts=(0, 3)))):
            with self.subTest(copy=copy):
                machine = MADE_UP.machine(MADE_UP.flash(**state), copy)
                self.assertEqual((machine.start(), later(machine, 90)), ("ready", "ready"))
                self.assertEqual([machine.nor32(at + 16 * n) == 0xFFFF_FFFF for n in range(5)], [False] * 4 + [True])
                machine, phone = talking(MADE_UP.flash(**state), copy)
                later(machine, 2)
                self.assertEqual(machine.nor(at, g.SECTOR), b"\xff" * g.SECTOR)
                sums = [struct.unpack_from("<I", MADE_UP.image[f"recovery-{c}"], 0x20)[0] if there else 0 for c, there in (("a", state.get("a", True)), ("b", True))]
                me = int(copy[-1] == "b")
                self.assertEqual(phone.ask(machine, 3), {"os": "recovery", "copy": me, "package": 0, "restoring": 0, "bat": 80, "crc": sums[me],
                                                         "other": sums[1 - me], "done": 0, "of": 0})

    def test_what_lens_is_tested_with_is_what_it_says(self):
        """The made-up answers in ios/InstallHarness/RecoveryVectors.swift have the form of the real ones."""
        machine, phone = talking(MADE_UP.flash())
        later(machine, 2)
        phone.send(TELEMETRY, STATUS)
        said = phone.wait(machine, TELEMETRY).decode("latin-1")
        sums = {f'"{name}":{sum_of(MADE_UP.image[copy])}': f'"{name}":{sum_of(IMAGES[copy])}' for name, copy in (("crc", "recovery-a"), ("other", "recovery-b"))}
        for real, made_up in sums.items():
            self.assertEqual(said.count(real), 1)
            said = said.replace(real, made_up)
        self.assertEqual(said[said.index("{"):said.index("}") + 1], STATUS_JSON)

    def test_a_dead_radio_gives_the_other_copy_its_turn(self):
        flash, seen = MADE_UP.flash(), []
        for _ in range(9):
            machine = MADE_UP.machine(flash, radio=Radio(alive=False))
            seen.append(machine.start())
            if seen[-1] != "ready":
                break
            self.assertEqual(machine.run_until(lambda m: False, 3600), "restart", machine.fault)
            flash = bytearray(machine.nor(0, g.NOR_SIZE))
        self.assertEqual(seen, ["ready"] * 8 + ["recovery B"])

    def test_starting_io_local_again(self):
        machine, phone = talking(MADE_UP.flash())
        self.assertIsNone(phone.order(machine, IO_LOCAL))
        self.assertEqual(phone.went, "restart")
        self.assertEqual(MADE_UP.settle(bytearray(machine.nor(0, g.NOR_SIZE)))[0], ["io-local", "whole"])
        flash = MADE_UP.flash()
        flash[g.IO_LOCAL + 0x300] ^= 1
        machine, phone = talking(flash)
        self.assertEqual(phone.order(machine, IO_LOCAL), NO, "not a damaged one")

    def test_a_crash_here_costs_io_local_nothing(self):
        """io-local-boot is in this program too, and an io-local lies in its place: it has to know who is running."""
        for copy, tries in (("recovery-a", 0), ("recovery-b", 1), ("recovery-a", 2)):
            machine = MADE_UP.machine(MADE_UP.flash(tries=tries, a=copy == "recovery-a"), copy)
            self.assertEqual(machine.start(guard=g.WRITING), "ready")
            before = machine.nor(g.TRIES, g.SECTOR)
            for name in ("record_flight_slot", "spend_boot_latch", "spend_boot_latch_for_crash", "rearm_boot_latch"):
                if name in machine.names:
                    machine.call(name, 0x100)
            self.assertEqual(machine.go(machine.names["_io_local_fault_bus"]), "restart", machine.fault)
            self.assertEqual(machine.nor(g.TRIES, g.SECTOR), before)

    def test_a_new_io_local_by_radio(self):
        new = g.seal(g.IO_LOCAL, random.Random(1).randbytes(30_000))
        for copy, there in (("recovery-a", True), ("recovery-b", False), ("recovery-a", False)):
            with self.subTest(copy=copy, io_local=there):
                machine, phone = talking(MADE_UP.flash(a=copy == "recovery-a", io_local=there), copy)
                begin = dict(size=len(new), crc32=struct.unpack_from("<I", new, 0x20)[0], sha256=hashlib.sha256(new).hexdigest())

                def send(data):
                    self.assertEqual(phone.ask(machine, 10, begin)["ok"], 1)
                    for at in range(0, len(data), 200):
                        phone.send(TELEMETRY, envelope(11, dict(o=at, a=1), data[at:at + 200]))
                        reply = phone.answer(machine)
                    self.assertEqual(reply, {"ok": 1, "next": len(new)})
                    return phone.ask(machine, 12, dict(commit=1))
                before = len(machine.changes)
                self.assertEqual(send(new[:500] + b"?" + new[501:]), {"ok": 0, "flashing": 0})
                self.assertEqual(len(machine.changes), before)
                self.assertEqual(send(new), {"ok": 1, "flashing": 1})
                self.assertEqual(machine.run_until(lambda m: False, 60), "restart", machine.fault)
                flash = bytearray(machine.nor(0, g.NOR_SIZE))
                self.assertEqual(flash[g.IO_LOCAL:g.IO_LOCAL + len(new)], new)
                self.assertEqual(MADE_UP.settle(flash)[0], ["io-local", "whole"])

    def test_the_end_of_a_trial_of_the_new_switcher(self):
        """Follows NEW_SWITCHER_ON_TRIAL: with `false` the maker's flag is never written."""
        flash = MADE_UP.flash()
        flash[TRIAL:TRIAL + 8] = struct.pack("<II", boot2.OTAV, boot2.PEND)
        machine = MADE_UP.machine(flash)
        self.assertEqual((machine.start(), later(machine, 30)), ("ready", "ready"))
        self.assertEqual(machine.nor32(TRIAL + 4), boot2.PEND, "not without a phone")
        machine, _ = talking(flash)
        later(machine, 2)
        self.assertEqual(machine.nor32(TRIAL + 4), 0 if ON_TRIAL else boot2.PEND)
        self.assertEqual(any(at & -g.SECTOR == 0x18_8000 for _, at, _ in machine.changes), ON_TRIAL)
        if UPDATER:
            flag = bytes(machine.nor(boot2.FLAG, 0x1000))
            if ON_TRIAL:
                self.assertTrue(boot2.check(UPDATER, g.first_sector(), flag).accepted)
                flag = boot2.run_boot2(UPDATER, g.first_sector(), flag)[0].nor(boot2.FLAG, 0x1000)
            self.assertTrue(boot2.check(UPDATER, g.first_sector(), flag).accepted)


class Nand(unittest.TestCase):
    def test_only_where_the_plan_allows(self):
        machine, phone = talking(MADE_UP.flash())
        self.assertEqual(phone.order(machine, ERASE, 600), NO, "locked until it is opened")
        self.assertEqual(phone.order(machine, OPEN), DONE)
        self.assertEqual([phone.order(machine, ERASE, block) for block in (0, 464, 465, 656, 657, 996, 1003, 1023)], [NO, NO, DONE, DONE, NO, NO, NO, NO])
        self.assertEqual([phone.order(machine, WRITE, 64 * block) for block in (0, 464, 657, 1003)], [NO] * 4)
        self.assertEqual({block for kind, block in machine.nand.changes if kind == "erase"}, {465, 600, 656})

    def test_any_change_takes_the_record_away_first(self):
        for order, data in ((ERASE, 600), (WRITE, 600 * 64)):
            machine, phone = talking(MADE_UP.flash())
            self.assertEqual(phone.order(machine, CHECK), DONE)
            self.assertEqual(phone.ask(machine, 3)["package"], 1)
            self.assertEqual(phone.order(machine, OPEN), DONE)
            changes = machine.nand.command

            def command(code, rest):
                if code in (0x10, 0xD8):
                    self.assertEqual(machine.nor(g.PACKAGE, 32), b"\xff" * 32)
                changes(code, rest)
            machine.nand.command = command
            self.assertEqual(phone.order(machine, order, data), DONE)
            self.assertEqual(phone.ask(machine, 3)["package"], 0)

    def test_a_damaged_package_gets_no_record(self):
        chip = dict(MADE_UP.nand)
        page = holding(chip, MADE_UP.main[g.SECTOR * 2 + 2500:][:64])
        chip[page] = bytes([chip[page][0] ^ 1]) + chip[page][1:]
        for order in (CHECK, BY_UPDATER, BY_US):
            machine, phone = talking(MADE_UP.flash(package=True), nand=chip)
            self.assertEqual(phone.order(machine, order), PACKAGE)
            self.assertEqual(machine.nor(g.PACKAGE, 32), b"\xff" * 32, "and an older record is gone")

    @unittest.skipIf(UPDATER is None, WHY_OTA)
    def test_the_whole_way_with_the_phone(self):
        """The package written page by page, checked, and stock put back, once by each way."""
        machine, phone = talking(MADE_UP.flash(), nand=table_pages())
        self.assertEqual(phone.order(machine, OPEN), DONE)
        for kind, number, *data in MADE_UP.steps:
            if kind != "erase":
                for at in range(0, nand.PAGE, 500):
                    self.assertEqual(phone.order(machine, BYTES, at, data[0][at:at + 500]), DONE)
            self.assertEqual(phone.order(machine, ERASE if kind == "erase" else WRITE, number), DONE, (kind, number))
        self.assertEqual(machine.nand.pages, MADE_UP.nand)
        self.assertEqual(phone.order(machine, CHECK), DONE)
        flash = bytearray(machine.nor(0, g.NOR_SIZE))
        for order, way in ((BY_UPDATER, ["updater: restart", "stock"]), (BY_US, ["recovery A: restart", "stock"])):
            machine, phone = talking(flash)
            self.assertIsNone(phone.order(machine, order))
            self.assertEqual(phone.went, "restart")
            self.assertEqual(MADE_UP.settle(bytearray(machine.nor(0, g.NOR_SIZE)))[0], way)


# The next release: the same source, built with the log's sentences in it, so that every sector is another.
NEXT = Set(MADE_UP.files, codes=False)


def sum_of(image):
    return struct.unpack_from("<I", image, 0x20)[0]


OTHER = {"recovery-a": "recovery-b", "recovery-b": "recovery-a"}
RECORDS = {"recovery-a": g.STARTS_A, "recovery-b": g.STARTS_B}


def send(machine, phone, image, announced=None):
    """An image into the recovery's memory, as a new io-local comes. Nothing is written by it."""
    phone.send(TELEMETRY, begin(image, announced))
    begun = phone.answer(machine)
    if begun["ok"] != 1:
        return begun
    assert (begun["chunk"], begun["win"]) == (200, 8)
    for payload, answered in pieces(image):
        phone.send(TELEMETRY, payload)
        reply = phone.answer(machine) if answered else None
    assert reply == {"ok": 1, "next": len(image)}, reply
    return begun


REPLACING = {}


def one_cut_while_replacing(job):
    copy, index, how = job
    base, history, new = REPLACING[copy]
    flash = torn_at(base, history, index, how)
    other = OTHER[copy]
    place = PLACE[other]
    old = MADE_UP.image[other]
    writer = flash[PLACE[copy]:PLACE[copy] + 0x4_0000] == base[PLACE[copy]:PLACE[copy] + 0x4_0000]
    whole = g.whole(flash, place)
    # Whole only as the old one or the new one: never something in between.
    right = not whole or flash[place:place + len(new)] == new or flash[place:place + len(old)] == old
    seen, after = MADE_UP.settle(flash)
    beside = all(after[a:b] == base[a:b] for a, b in ((0, place), (place + 0x4_0000, g.STARTS_A), (g.PACKAGE, g.NOR_SIZE)))
    return index, how, seen, writer, right, whole, beside


class TheOtherCopy(unittest.TestCase):
    """One recovery copy writes the other, sent by the phone, and gives it the next start."""

    def replace(self, copy, flash):
        other = OTHER[copy]
        new = NEXT.image[other]
        machine, phone = talking(flash, copy)
        later(machine, 2)
        base = bytearray(machine.nor(0, g.NOR_SIZE))
        begun = len(machine.history)
        self.assertEqual(send(machine, phone, new)["ok"], 1)
        self.assertEqual(len(machine.history), begun, "sending writes nothing")
        self.assertEqual(phone.order(machine, REPLACE, sum_of(new)), DONE)
        status = phone.ask(machine, 3)
        self.assertEqual((status["other"], status["done"], status["of"]), (sum_of(new), 0, 0))
        return machine, phone, base, machine.history[begun:], new

    def test_the_next_release_differs_in_every_sector(self):
        for copy, old in MADE_UP.image.items():
            for at in range(0, min(len(old), len(NEXT.image[copy])), g.SECTOR):
                self.assertNotEqual(old[at:at + g.SECTOR], NEXT.image[copy][at:at + g.SECTOR])

    def test_power_cut_at_every_change(self):
        """With io-local out of tries, so that only the two copies are there to start."""
        for copy, state in (("recovery-a", dict(starts=(0, 3))), ("recovery-b", dict(starts=(8, 0)))):
            _, _, base, history, new = self.replace(copy, MADE_UP.flash(**state))
            REPLACING[copy] = base, history, new
            other = PLACE[OTHER[copy]]
            self.assertEqual((history[0][1:], history[0][0]), ((MADE_UP.image[OTHER[copy]][:g.SECTOR], b"\xff" * g.SECTOR), other))
            self.assertEqual([at for at, _, _ in history[-2:]], [other, RECORDS[OTHER[copy]]], "the header last, then its starts")
            jobs = [(copy, n, how) for n in range(len(history)) for how in ("begun", "torn", "after")]
            ends = Counter()
            for index, how, seen, writer, right, whole, beside in in_parallel(one_cut_while_replacing, jobs):
                with self.subTest(copy=copy, change=index, of=len(history), how=how, seen=seen):
                    self.assertEqual((seen[-1], len(seen)), ("whole", 2), "the first start already runs a whole recovery that advertises")
                    self.assertIn(seen[0], ("recovery A", "recovery B"))
                    self.assertTrue(writer and right and beside)
                    ends[seen[0], "the other one whole" if whole else "the other one not whole"] += 1
            self.assertEqual(ends.total(), 3 * len(history))
            print(f"\n{copy} writes the other: {len(history)} changes, {len(jobs)} cuts, ends: {dict(ends)}")

    def test_all_the_way_round(self):
        """A writes B, B is started and proves itself, B writes A, A is started."""
        flash = MADE_UP.flash(starts=(2, 5))
        for copy in ("recovery-a", "recovery-b"):
            machine, phone, _, _, _ = self.replace(copy, flash)
            self.assertEqual(machine.nor(RECORDS[OTHER[copy]], g.SECTOR), b"\xff" * g.SECTOR, "with all its starts")
            self.assertIsNone(phone.order(machine, START_OTHER))
            self.assertEqual(phone.went, "restart")
            flash = bytearray(machine.nor(0, g.NOR_SIZE))
            self.assertEqual(flash[g.TURN:g.TURN + 8], g.TURNS[PLACE[OTHER[copy]]])
            seen, after = MADE_UP.settle(bytearray(flash))
            self.assertEqual(seen, [g.NAMES[PLACE[OTHER[copy]]], "whole"])
            self.assertEqual(MADE_UP.settle(after)[0], ["recovery A", "whole"], "for one start: A, of the two, is the usual one")
            # `replace` starts it from `flash`, where its turn is still to come.
        for copy in PLACE:
            self.assertEqual(flash[PLACE[copy]:PLACE[copy] + len(NEXT.image[copy])], NEXT.image[copy])

    def test_cuts_while_the_next_start_is_given_away(self):
        for copy, used in (("recovery-a", b""), ("recovery-b", bytes(16))):
            base = MADE_UP.flash(starts=(8, 0) if copy == "recovery-b" else (0, 0))
            base[g.TURN:g.TURN + len(used)] = used
            machine, phone = talking(base, copy)
            later(machine, 2)
            base, begun = bytearray(machine.nor(0, g.NOR_SIZE)), len(machine.history)
            self.assertIsNone(phone.order(machine, START_OTHER))
            history = machine.history[begun:]
            self.assertEqual([at for at, _, _ in history], [g.TURN] * (2 if used else 1))
            for index in range(len(history)):
                for how in ("begun", "torn", "after"):
                    seen, _ = MADE_UP.settle(torn_at(base, history, index, how))
                    self.assertEqual((seen[-1], len(seen)), ("whole", 2))
                    if (index, how) == (len(history) - 1, "after"):
                        self.assertEqual(seen[0], g.NAMES[PLACE[OTHER[copy]]])

    def refused(self, answer, image=None, copy="recovery-a", number=None, files=MADE_UP, announced=None, state={}, **options):
        machine, phone = talking(files.flash(**state), copy, files, **options)
        later(machine, 2)
        before = machine.nor(0, g.NOR_SIZE)
        if image is not None:
            self.assertEqual(send(machine, phone, image, announced)["ok"], 1)
        self.assertEqual(phone.order(machine, REPLACE, sum_of(image or bytes(64)) if number is None else number), answer)
        self.assertEqual(machine.nor(0, g.NOR_SIZE), before)
        return machine, phone

    def test_what_is_refused(self):
        a, b = (NEXT.image[copy] for copy in ("recovery-a", "recovery-b"))
        damaged = b[:5000] + bytes([b[5000] ^ 1]) + b[5001:]
        self.refused(IMAGE)
        self.refused(IMAGE, a)
        self.refused(IMAGE, b, "recovery-b", state=dict(starts=(8, 0)))
        self.refused(IMAGE, damaged)
        self.refused(IMAGE, damaged, announced=b)
        self.refused(IMAGE, b, number=5)
        self.refused(IMAGE, g.seal(g.IO_LOCAL, b"io-local", 0x2000))
        self.refused(BATTERY, b, powered=False)
        self.refused(BATTERY, b, level=49)

    def test_as_built_copy_a_does_not_write_copy_b(self):
        plain = Set(MADE_UP.files, copy_b="")
        self.refused(NOT_APPROVED, plain.image["recovery-b"], files=plain)
        # The way round needs no approval: copy A lies outside the maker's area.
        machine, phone = talking(plain.flash(starts=(8, 0)), "recovery-b", plain)
        new = plain.image["recovery-a"]
        send(machine, phone, new)
        self.assertEqual(phone.order(machine, REPLACE, sum_of(new)), DONE)

    def test_a_recovery_is_not_taken_for_an_io_local(self):
        machine, phone = talking(MADE_UP.flash())
        later(machine, 2)
        before = machine.nor(0, g.NOR_SIZE)
        send(machine, phone, NEXT.image["recovery-b"])
        self.assertEqual(phone.ask(machine, 12, dict(commit=1)), {"ok": 0, "flashing": 0})
        self.assertEqual(machine.nor(0, g.NOR_SIZE), before)

    def test_while_it_writes_the_phone_can_ask_and_nothing_else_comes_in(self):
        new = NEXT.image["recovery-b"]
        machine, phone = talking(MADE_UP.flash())
        send(machine, phone, new)
        phone.send(0xF0, bytes([REPLACE]) + struct.pack("<I", sum_of(new)))
        seen = []
        while len(seen) < 400 and not any(business == 0xF0 for business, _ in phone.frames):
            seen.append(phone.ask(machine, 3))
            if seen[-1]["of"]:
                self.assertEqual(phone.ask(machine, 10, dict(size=len(new), crc32=1, sha256="00" * 32)), {"ok": 0, "err": "busy"})
                self.assertEqual(phone.ask(machine, 11, dict(o=0, a=1), bytes(200))["next"], len(new))
                self.assertEqual(phone.ask(machine, 12, dict(commit=1))["ok"], 0)
        going = [s["done"] for s in seen if s["of"]]
        self.assertGreater(len(going), 2)
        self.assertEqual(going, sorted(going))
        self.assertEqual({s["of"] for s in seen if s["of"]}, {-(-len(new) // g.SECTOR) + 1})
        self.assertEqual(struct.unpack("<I", phone.wait(machine, 0xF0))[0], DONE)
        self.assertEqual(machine.nor(g.B, len(new)), new)

    def test_a_flash_that_does_not_take_it(self):
        new = NEXT.image["recovery-b"]
        for sector in (0, 9):
            machine, phone = talking(MADE_UP.flash(), bad=g.B + sector * g.SECTOR)
            send(machine, phone, new)
            self.assertEqual(phone.order(machine, REPLACE, sum_of(new)), BROKEN)
            self.assertEqual(phone.ask(machine, 3)["other"], 0)
            self.assertEqual(phone.order(machine, START_OTHER), NO, "it is not started")
            self.assertEqual(MADE_UP.settle(bytearray(machine.nor(0, g.NOR_SIZE)))[0], ["recovery A", "whole"])

    def test_not_before_a_phone_was_there(self):
        machine = MADE_UP.machine(MADE_UP.flash())
        self.assertEqual(machine.start(), "ready")
        self.assertEqual([machine.say(what) for what in (REPLACE, START_OTHER)], [IMAGE, NO])


class Refusals(unittest.TestCase):
    def refused(self, order, answer, state={}, copy="recovery-a", files=MADE_UP, **options):
        machine, phone = talking(files.flash(**state), copy, files, **options)
        later(machine, 2)
        before = machine.nor(g.FIRST, 0xD4_0000 - g.FIRST)
        self.assertEqual(phone.order(machine, order), answer)
        self.assertEqual(machine.nor(g.FIRST, 0xD4_0000 - g.FIRST), before)
        self.assertNotEqual(machine.nor(g.PACKAGE + 16, 8), RESTORING)

    def test_as_built_it_does_not_write_stock_back(self):
        for approval in ("", "  "):
            self.refused(BY_US, NOT_APPROVED, files=Set(MADE_UP.files, approval=approval))

    def test_not_without_what_it_takes(self):
        for order in (BY_UPDATER, BY_US):
            self.refused(order, BATTERY, powered=False)
            self.refused(order, BATTERY, level=49)
            self.refused(order, NO_CORE, state=dict(core=False))
            self.refused(order, PACKAGE, nand=table_pages())
        self.refused(BY_US, NO, state=dict(a=False), copy="recovery-b")


def torn_at(base, history, index, how):
    """The flash when the power went at change number `index`: all before it done, this one as far as `how` says."""
    flash = bytearray(base)
    for at, _, new in history[:index]:
        flash[at:at + len(new)] = new
    at, old, new = history[index]
    flash[at:at + len(new)] = g.torn(random.Random(f"{index} {how}"), old, new, how)
    return flash


def record_the_job(files):
    """Message 7 and the write-back without a cut: every change of the flash, and how many belong to the message."""
    # io-local whole and with both its tries: the recovery runs because the last start hung while writing.
    base = files.flash(tries=0)
    machine, phone = talking(base, files=files, guard=g.WRITING)
    assert phone.order(machine, BY_US) is None and phone.went == "restart", phone.went
    history = machine.history
    machine = files.machine(machine.nor(0, g.NOR_SIZE))
    assert machine.start() == "ready"
    assert machine.run_until(lambda m: False, 3000) == "restart", machine.fault
    assert files.whole(machine.nor(0, g.NOR_SIZE))
    return base, [*history, *machine.history], len(history)


JOB = {}


def one_cut(job):
    name, index, how = job
    files, base, history, _ = JOB[name]
    seen, flash = files.settle(torn_at(base, history, index, how))
    outside = all(flash[a:b] == base[a:b] for a, b in ((boot2.BOOT2, 0x18_0000), (END, g.TRIES), (g.A, g.STARTS_A)))
    return index, how, seen, outside


def cuts_in_a_row(seed):
    """Up to 12 cuts at random, start after start, then left alone."""
    rng = random.Random(seed)
    files, base, history, message = JOB["made up"]
    flash, count = torn_at(base, history, message, rng.choice(("begun", "torn", "after"))), 1
    for _ in range(rng.randrange(1, 12)):
        if struct.unpack_from("<I", flash, g.FIRST)[0] != g.MAGIC:
            break
        machine = files.machine(flash, cut=(rng.choice((1, rng.randrange(1, 12), rng.randrange(1, 140))), rng.choice(("begun", "torn", "after"))), seed=rng.random())
        went = machine.start()
        if went == "ready":
            went = machine.run_until(lambda m: ADVERTISING in m.radio.commands, 2000)
        flash = bytearray(machine.nor(0, g.NOR_SIZE))
        if went != "power cut":
            break
        count += 1
    return count, files.settle(flash)[0]


def in_parallel(function, jobs):
    with multiprocessing.get_context("fork").Pool(min(100, max(1, (os.cpu_count() or 2) - 8))) as pool:
        return pool.map(function, jobs, chunksize=1)


class WritingStockBack(unittest.TestCase):
    """Recovery A does it itself. After a cut at any change the next starts end in a whole program."""

    def cut_everywhere(self, name, files, indexes=None):
        base, history, message = record_the_job(files)
        JOB[name] = files, base, history, message
        cleared = next(n for n, (at, _, new) in enumerate(history) if at == g.FIRST and new[:4] == bytes(4))
        jobs = [(name, n, how) for n in (indexes(history, cleared) if indexes else range(len(history))) for how in ("begun", "torn", "after")]
        ways = Counter()
        for index, how, seen, outside in in_parallel(one_cut, jobs):
            with self.subTest(change=index, of=len(history), how=how, seen=seen):
                self.assertTrue(outside, "nothing beside stock's place, the records and the maker's flag is touched")
                begun = index > message - 1 or index == message - 1 and how == "after"
                if begun:
                    self.assertEqual(seen[-1], "stock")
                elif seen[-1] != "stock":                       # torn, but whole enough
                    self.assertEqual((seen[-1], len(seen)), ("whole", 2))
                ways["before" if index < message else "by ourselves" if seen[0].startswith("recovery") else "by the updater" if seen[0].startswith("updater")
                     else "nothing left to do", seen[-1]] += 1
        print(f"\n{name}: {len(history)} changes, {len(jobs)} cuts, ends: {dict(ways)}")
        return history, cleared, ways

    @unittest.skipIf(UPDATER is None, WHY_OTA)
    def test_power_cut_at_every_write(self):
        history, cleared, ways = self.cut_everywhere("made up", MADE_UP)
        self.assertEqual(ways.total(), 3 * len(history), "every change was cut in three ways, and each of them ended whole")
        self.assertGreater(ways["by ourselves", "stock"], 2 * (cleared - 6))
        self.assertGreater(ways["by the updater", "stock"], 2 * (len(history) - cleared))
        self.assertEqual(history[-1][0], g.FIRST, "the maker's word is the last thing written")
        rows_of_cuts = in_parallel(cuts_in_a_row, range(200))
        self.assertGreater(max(count for count, _ in rows_of_cuts), 7)
        for seed, (count, seen) in enumerate(rows_of_cuts):
            with self.subTest(seed=seed, cuts=count, seen=seen):
                self.assertIn(seen[-1], ("stock", "whole"))
        print(f"in a row: {sum(c for c, _ in rows_of_cuts)} cuts, ends: {dict(Counter(tuple(s[-2:]) if s[-1] == 'whole' else s[-1] for _, s in rows_of_cuts))}")

    @unittest.skipIf(None in (UPDATER, STOCK, CORE), WHY_OTA or WHY_AP or WHY_CORE)
    def test_with_stock_itself(self):
        """The owner's own 1.0.8.22 main program and second core; the two small files are made up. BOOT2 starts the result."""
        files = Set({**MADE_UP.files, "nuttx_ap.bin": STOCK, "nuttx_apc1.bin": CORE})
        rng = random.Random(2)
        history, _, _ = self.cut_everywhere("stock 1.0.8.22", files, lambda h, cleared: sorted({*rng.sample(range(cleared), 60), *range(cleared - 1, len(h))}))
        flash = bytearray(JOB["stock 1.0.8.22"][1])
        for at, _, new in history:
            flash[at:at + len(new)] = new
        self.assertEqual(flash[g.FIRST + 4:END], STOCK[4:].ljust(END - g.FIRST - 4, b"\xff"))
        self.assertTrue(boot2.check(UPDATER, bytes(flash[g.FIRST:0xD5_0000]), bytes(flash[boot2.FLAG:boot2.FLAG + 0x1000])).accepted)

    def interrupted(self):
        """The flash after message 7 and two sectors."""
        base, history, message = record_the_job(MADE_UP)
        return torn_at(base, history, message + 20, "after")

    def test_off_the_charger_it_waits_and_stays_reachable(self):
        flash = self.interrupted()
        for options in (dict(powered=False), dict(level=20)):
            seen, after = MADE_UP.settle(bytearray(flash), **options)
            self.assertEqual(seen, ["recovery A", "whole"])
            self.assertEqual(after[g.PACKAGE + 16:g.PACKAGE + 24], RESTORING)
            self.assertEqual(MADE_UP.settle(after)[0], ["recovery A: restart", "stock"])

    def test_a_package_damaged_in_between_stops_it(self):
        chip = dict(MADE_UP.nand)
        page = holding(chip, MADE_UP.main[g.SECTOR * 500 + 2500:][:64])
        chip[page] = bytes(nand.PAGE)
        seen, after = MADE_UP.settle(self.interrupted(), chip=chip)
        self.assertEqual(seen, ["recovery A", "whole"])
        self.assertEqual(after[g.PACKAGE:g.PACKAGE + 32], b"\xff" * 32)

    def test_a_flash_that_does_not_take_it(self):
        flash = self.interrupted()
        seen, after = MADE_UP.settle(bytearray(flash), bad=g.FIRST + 500 * g.SECTOR)
        self.assertEqual(seen, ["recovery A", "whole"])
        self.assertEqual((after[g.PACKAGE:g.PACKAGE + 8], after[g.PACKAGE + 16:g.PACKAGE + 24]), (READY, bytes(8)), "given up, the package is still good")
        if UPDATER:
            self.assertEqual(MADE_UP.settle(bytearray(flash), bad=g.SWITCHER)[0], ["recovery A: restart", "updater: restart", "stock"])


if __name__ == "__main__":
    unittest.main()
