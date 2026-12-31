#!/usr/bin/env python3
"""The plan checker (../plan, Rust) over real plans: what our tools want to write, and what the maker's updater wrote in
the emulator. The refusals one by one are tested in Rust (cargo test -p recovery-plan)."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import boot2_check as boot2  # noqa: E402
import nand_package as nand  # noqa: E402
import stock  # noqa: E402
from installer import Installer, blank_flash, package  # noqa: E402
from test_nand_package import READBACK, TABLE, PROGRAM, staged  # noqa: E402

UPDATER, WHY = stock.read("nuttx_ota.bin")
STOCK, WHY_STOCK = stock.read("nuttx_ap.bin")
PROGRAM_AREA = "nor 0x190000 0xa9a000 owner, a day: the maker's main program"


def lines(steps):
    """("erase"/"program", block or page) for the NAND, (.., offset, size) for the NOR; file operations are left out."""
    for kind, at, *size in (s for s in steps if s[0] in ("erase", "program")):
        size = size[0] if size else None
        yield f"{kind} nor {at:#x} {size:#x}" if isinstance(size, int) else f"{kind} nand {at}"


def ask(stage, steps, *approvals):
    with tempfile.NamedTemporaryFile("w", suffix=".txt") as plan:
        plan.write("\n".join([f"stage {stage}", *(f"approve {a}" for a in approvals), *steps]) + "\n")
        plan.flush()
        done = subprocess.run(["cargo", "run", "--offline", "--quiet", "--release", "--bin", "recovery-plan", "--manifest-path",
                               str(READBACK / "Cargo.toml"), "--", plan.name], capture_output=True, text=True)
    return done.returncode, done.stdout + done.stderr


class Plans(unittest.TestCase):
    def may(self, *what):
        code, said = ask(*what)
        self.assertEqual(code, 0, said)

    def refused(self, why, *what):
        code, said = ask(*what)
        self.assertEqual(code, 1, said)
        self.assertIn(why, said)

    def test_staging_the_package(self):
        steps = list(lines(nand.build(staged(), TABLE).steps))
        self.may(2, steps)
        for stage in (0, 1, 3, 4, 5, 6, 7):
            self.refused("NotInThisStage", stage, steps)

    def test_one_step_outside_spoils_a_plan(self):
        steps = list(lines(nand.build(staged(), TABLE).steps))
        for step, why in (("erase nand 1004", "spare blocks"), ("program nand 0", "block table"), ("erase nand 464", "stock's own files"),
                          ("erase nand 1000", "NotInThisStage"), ("erase nor 0 0x2000", "bootloader"), ("erase nor 0x40000 1", "slot A"),
                          ("program nor 0xff3ffc 4", "calibration"), ("program nor 0xffc000 4", "pairing keys")):
            for at in (0, len(steps) // 2, len(steps)):
                self.refused(why, 2, [*steps[:at], step, *steps[at:]])

    def test_an_approval_from_the_owner(self):
        step = ["erase nor 0x192000 0x2000"]
        self.refused("main program", 8, step)
        self.may(8, step, "nor 0x192000 0x1d2000 owner, a day: recovery B")
        self.refused("Approval", 8, step, "nor 0x192000 0x1d2000")
        self.refused("Approval", 3, step, "nor 0 0x1000000 owner, a day: everything")

    def test_no_approval_opens_what_cannot_be_put_right_again(self):
        for start, end in ((0, 0x4_0000), (0x4_0000, 0xE_0000), (0xE_0000, 0x18_0000), (0xFF_2000, 0xFF_4000), (0xFF_8000, 0x100_0000)):
            for stage in range(9):
                for kind in ("erase", "program"):
                    step = [f"{kind} nor {start:#x} 0x2000"]
                    self.assertNotEqual(ask(stage, step)[0], 0)
                    self.refused("Approval", stage, step, f"nor {start:#x} {end:#x} owner, a day: this very place")

    def test_a_text_that_is_no_plan(self):
        for text in (["erase nor 0x190000"], ["erase nor 0x190000 0x2000 0x2000"], ["wipe nor 0 1"], ["stage 3"], ["erase nand -1"]):
            self.assertEqual(ask(2, text)[0], 2, text)

    def test_the_switch(self):
        areas = ((0xD0_0000, 0x4_0000), (0x19_2000, 0x4_0000), (0xA9_8000, 0x2000))
        steps = [f"{kind} nor {at:#x} {size:#x}" for at, size in areas for kind in ("erase", "program")]
        last = "program nor 0x190060 0x10"
        words = "owner, a day: this place"
        approvals = [f"nor 0x192000 0x1d2000 {words}", f"nor 0xa98000 0xa9a000 {words}", f"nor 0x190060 0x190070 {words}"]
        self.may(5, [*steps, last], *approvals)
        self.refused("StartWordNotLast", 5, [last, *steps], *approvals)
        for missing in range(3):
            self.refused("the maker's main program", 5, [*steps, last], *approvals[:missing], *approvals[missing + 1:])
        # PEND for a trial of the new switcher (NEW_SWITCHER_ON_TRIAL in choice/src/lib.rs) is not on the list.
        flag = ["erase nor 0x188000 0x2000", "program nor 0x188020 0x10"]
        self.refused("NotInThisStage", 5, [*steps, *flag, last], *approvals)
        self.may(5, [*steps, *flag, last], *approvals, f"nor 0x188000 0x18a000 {words}")

    def test_writing_stock_back_ourselves(self):
        steps = [f"{kind} nor {at:#x} 0x2000" for at in range(0x19_0000, 0xA9_A000, 0x2000) for kind in ("erase", "program")]
        for stage in range(8):
            self.refused("the maker's main program" if stage != 5 else "EraseNotAllowed", stage, steps)
            self.refused("the maker's main program", stage, steps[2:])
        self.may(7, steps, PROGRAM_AREA)
        for at in (0x18_8000, 0xA9_A000, 0xA9_C000, 0xD0_0000, 0xDE_0000):
            self.refused("NotInThisStage", 7, [*steps, f"erase nor {at:#x} 0x2000"], PROGRAM_AREA)

    @unittest.skipIf(UPDATER is None, WHY)
    def test_what_the_makers_updater_writes(self):
        def ran(images):
            return list(lines(Installer(UPDATER, blank_flash(UPDATER), package(images)).run().operations))
        for stage in (3, 4):
            self.may(stage, ran({"nuttx_ap.bin": PROGRAM}), PROGRAM_AREA)
            self.refused("the maker's main program", stage, ran({"nuttx_ap.bin": PROGRAM}))
        # The reason to stage a package without it.
        self.refused("slot B", 3, ran({"nuttx_ap.bin": PROGRAM, "nuttx_ota.bin": UPDATER}), PROGRAM_AREA)

    @unittest.skipIf(STOCK is None or UPDATER is None, WHY_STOCK or WHY)
    def test_what_it_writes_for_stocks_own_program(self):
        result = Installer(UPDATER, blank_flash(UPDATER), package({"nuttx_ap.bin": STOCK})).run()
        self.assertEqual(result.outcome, "restart")
        self.may(3, list(lines(result.operations)), PROGRAM_AREA)
        ends = [o[1] + o[2] for o in result.operations if o[0] == "erase"]
        self.assertEqual(max(ends), 0xA9_A000, "just short of today's switcher and io-local")


if __name__ == "__main__":
    unittest.main()
