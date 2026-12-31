#!/usr/bin/env python3
"""The package as it would lie on the NAND: layout, read-back by two other readers, damage, and power cuts.

Readers: io-local's own (../readback, Rust) and the maker's LittleFS from the updater (maker_littlefs.py). The NAND
driver, the chip's error correction and stock's own start are not covered. Nothing here has been on hardware.
"""
import hashlib
import json
import struct
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import boot2_check as boot2  # noqa: E402
import nand_package as nand  # noqa: E402
import stock  # noqa: E402
from installer import FOLDER, Installer, blank_flash  # noqa: E402
from maker_littlefs import MakerError, Volume  # noqa: E402
from nand_package import Unusable, build, read_block_map, stage_files  # noqa: E402

UPDATER, WHY = stock.read("nuttx_ota.bin")
READBACK = Path(__file__).resolve().parent.parent / "readback"
# As on the owner's glasses: logical block 472 was replaced and lies at 1004, where we may never write.
TABLE = [465 + n for n in range(472)] + [1004] + [465 + n for n in range(473, 539)]
PROGRAM = b"\xff" * 4 + bytes(12) + struct.pack("<HH", 0x4814, 0x4700) + bytes(range(256)) * 1100


def block0(table=TABLE, sequence=2, slot=1, others=()):
    out = bytearray(b"\xff" * nand.BLOCK)
    for t, seq, s in ((table, sequence, slot), *others):
        struct.pack_into("<III", out, s * 4096, nand.MAP_MAGIC, 2, seq)
        struct.pack_into("<539H", out, s * 4096 + nand.MAP_DATA, *t)
    return bytes(out)


def package_files(**images):
    images = {name.replace("_bin", ".bin"): data for name, data in images.items()}
    rows = [{"Name": n, "Size": len(d), "Md5": hashlib.md5(d).hexdigest(), "BurnMode": 1, "BurnAddr": "0", "BurnPath": ""}
            for n, d in images.items()]
    return {**images, "OtaFileInfo.json": json.dumps(rows).encode()}


def staged(**images):
    return stage_files(package_files(**(images or {"nuttx_ap_bin": PROGRAM})))


def carry_out(steps, chip=None):
    """The steps on a modelled chip: a page is only written once after an erase."""
    chip = {} if chip is None else chip
    for step in steps:
        if step[0] == "erase":
            for page in range(step[1] * 64, step[1] * 64 + 64):
                chip.pop(page, None)
        else:
            assert step[1] not in chip, "a page written twice"
            chip[step[1]] = step[2]
    return chip


def logical_view(chip, table=TABLE):
    out = {}
    for n, block in enumerate(table):
        pages = [chip.get(block * 64 + p) for p in range(64)]
        if any(pages):
            out[n] = b"".join(p or b"\xff" * nand.PAGE for p in pages)
    return out


class Layout(unittest.TestCase):
    def test_takes_the_newest_valid_block_table(self):
        other = [465 + n for n in range(539)]
        self.assertEqual(list(read_block_map(block0(others=((other, 1, 0),)))), TABLE)
        self.assertEqual(list(read_block_map(block0(others=((other, 9, 7),)))), other)

    def test_without_a_block_table_it_stops(self):
        with self.assertRaises(Unusable):
            read_block_map(b"\xff" * nand.BLOCK)

    def test_writes_only_where_it_may(self):
        image = build({**staged(), "ota/large.bin": bytes(22_000_000)}, TABLE)
        written = {s[1] if s[0] == "erase" else s[1] // 64 for s in image.steps}
        self.assertGreater(len(written), 170)
        self.assertTrue(written <= set(range(465, nand.END)))

    def test_a_replaced_block_anywhere_is_passed_over(self):
        for replaced in (2, 3, 5, 100):
            table = [465 + n for n in range(539)]
            table[replaced] = 1004
            self.assertNotIn(replaced, build(staged(nuttx_ap_bin=PROGRAM * 60), table).logical)

    def test_a_replaced_root_block_or_a_broken_table_is_refused(self):
        for table in ([1004] + TABLE[1:472] + [472 + 465] + TABLE[473:], TABLE[:-1], [465] * 539):
            with self.assertRaises(Unusable):
                build(staged(), table)

    def test_too_much_is_refused(self):
        with self.assertRaises(Unusable):
            build({"ota/x": bytes((nand.END - 465) * nand.BLOCK)}, TABLE)

    def test_every_block_is_erased_before_it_is_written_and_the_root_is_last(self):
        steps = build(staged(), TABLE).steps
        carry_out(steps)                                                       # asserts on a page written twice
        erased = set()
        for step in steps:
            if step[0] == "erase":
                erased.add(step[1])
            else:
                self.assertIn(step[1] // 64, erased)
                self.assertEqual(len(step[2]), nand.PAGE)
        self.assertEqual(steps[:2], [("erase", 465), ("erase", 466)])
        self.assertEqual([s[1] // 64 for s in steps[-2:]], [465, 466])

    def test_the_same_files_give_the_same_image(self):
        self.assertEqual(build(staged(), TABLE).digest(), build(staged(), TABLE).digest())

    def test_a_package_that_does_not_match_its_manifest_is_not_staged(self):
        good = package_files(nuttx_ap_bin=PROGRAM)
        changed = bytearray(PROGRAM)
        changed[5000] ^= 1
        for name, files in {
            "cut short": {**good, "nuttx_ap.bin": PROGRAM[:-1]}, "one bit": {**good, "nuttx_ap.bin": bytes(changed)},
            "missing": {"OtaFileInfo.json": good["OtaFileInfo.json"]}, "no program": package_files(nuttx_ota_bin=b"x"),
            "magic already set": package_files(nuttx_ap_bin=boot2.MAGIC.to_bytes(4, "little") + PROGRAM[4:]),
        }.items():
            with self.subTest(name), self.assertRaises(Unusable):
                stage_files(files)

    def test_only_the_main_program(self):
        files = stage_files(package_files(nuttx_ap_bin=PROGRAM, nuttx_ota_bin=b"x" * 99), only_main=True)
        self.assertEqual(sorted(files), ["ota/OtaFileInfo.json", "ota/OtaRuntimeInfo.json", "ota/nuttx_ap.bin"])
        self.assertEqual([r["Name"] for r in json.loads(files["ota/OtaFileInfo.json"])], ["nuttx_ap.bin"])

    def test_the_updater_is_left_out_unless_asked_for_by_a_name_that_warns(self):
        package = package_files(nuttx_ap_bin=PROGRAM, nuttx_ota_bin=b"x" * 99, nuttx_bth_bin=b"\xff" * 40)
        names = lambda files: [row["Name"] for row in json.loads(files["ota/OtaFileInfo.json"])]
        files = stage_files(package)
        self.assertNotIn("ota/nuttx_ota.bin", files)
        self.assertEqual(names(files), ["nuttx_ap.bin", "nuttx_bth.bin"])
        self.assertEqual(sorted(files), ["ota/OtaFileInfo.json", "ota/OtaRuntimeInfo.json", "ota/nuttx_ap.bin", "ota/nuttx_bth.bin"])
        files = stage_files(package, dangerously_replace_the_updater=True)
        self.assertEqual(files["ota/nuttx_ota.bin"], b"x" * 99)
        self.assertEqual(files["ota/OtaFileInfo.json"], package["OtaFileInfo.json"], "the maker's list, unchanged")
        # One that is damaged, or not in the zip at all, does not matter when it is left out.
        self.assertNotIn("ota/nuttx_ota.bin", stage_files({**package, "nuttx_ota.bin": b"y"}))

    def test_the_same_on_the_command_line(self):
        package = package_files(nuttx_ap_bin=PROGRAM, nuttx_ota_bin=b"x" * 99)
        with tempfile.TemporaryDirectory() as folder:
            where, table = Path(folder, "p.zip"), Path(folder, "block0.bin")
            table.write_bytes(block0())
            with zipfile.ZipFile(where, "w") as archive:
                for name, data in package.items():
                    archive.writestr(name, data)
            said = {}
            for option in ("", "--only-main", "--dangerously-replace-the-updater"):
                done = subprocess.run([sys.executable, "-I", nand.__file__, str(where), str(table), *option.split()], capture_output=True, text=True)
                self.assertEqual(done.returncode, 0, done.stderr)
                said[option] = done.stdout
        self.assertIn("3 files", said[""])
        self.assertIn("3 files", said["--only-main"])
        self.assertTrue(said["--dangerously-replace-the-updater"].startswith("WARNING"))
        self.assertIn("4 files", said["--dangerously-replace-the-updater"])


SIZES = (0, 1, 1022, 1023, 2047, 2048, nand.BLOCK, nand.BLOCK + 1, 2 * nand.BLOCK - 4, 2 * nand.BLOCK - 3, 9 * nand.BLOCK)
MANY = {f"ota/{size}.bin": hashlib.shake_128(b"%d" % size).digest(size) for size in SIZES}


class OurReader(unittest.TestCase):
    def test_reads_every_size_back(self):
        files = {**MANY, "top.txt": b"in the root", "a/b/c": b"deep"}
        chip = carry_out(build(files, TABLE).steps)
        for page in range(64):
            chip[page] = block0()[page * nand.PAGE:(page + 1) * nand.PAGE]
        with tempfile.TemporaryDirectory() as folder:
            pages = Path(folder, "pages.bin")
            pages.write_bytes(b"".join(struct.pack("<I", n) + data for n, data in chip.items()))
            done = subprocess.run(["cargo", "run", "--offline", "--release", "--quiet", "--manifest-path",
                                   str(READBACK / "Cargo.toml"), "--", str(pages), folder, *files],
                                  capture_output=True, text=True)
            self.assertEqual(done.returncode, 0, done.stderr)
            for index, (path, data) in enumerate(files.items()):
                self.assertEqual(Path(folder, str(index)).read_bytes(), data, path)


@unittest.skipIf(UPDATER is None, WHY)
class MakersReader(unittest.TestCase):
    def test_reads_every_size_back(self):
        volume = Volume(UPDATER, logical_view(carry_out(build(MANY, TABLE).steps)))
        volume.mount()
        self.assertEqual(volume.said, [], "no complaint about the volume")
        for path, data in MANY.items():
            with self.subTest(path):
                self.assertEqual(volume.size(path), len(data))
                self.assertEqual(volume.mode(path), 0o100666)
                self.assertTrue(volume.read(path) == data)

    def test_its_own_writing_leaves_our_files_whole(self):
        files = staged()
        volume = Volume(UPDATER, logical_view(carry_out(build(files, TABLE).steps)))
        volume.mount()
        name = "ota/OtaRuntimeInfo.json"
        for turn in range(12):                                                 # as each run of the installer does
            volume.remove(name)
            volume.write(name, json.dumps({"OsVersion": "1.0.8.22", "turn": turn, "x": "y" * 1500 * (turn % 3)}).encode())
            volume.write(f"ota/log{turn}", bytes(150_000))
        volume.mount()
        self.assertEqual(json.loads(volume.read(name))["turn"], 11)
        self.assertTrue(volume.read("ota/nuttx_ap.bin") == PROGRAM)

    def test_what_it_reads_back_installs(self):
        files = staged()
        volume = Volume(UPDATER, logical_view(carry_out(build(files, TABLE).steps)))
        volume.mount()
        read = {f"{FOLDER}/{path.removeprefix('ota/')}": volume.read(path) for path in files}
        result = Installer(UPDATER, blank_flash(UPDATER), read).run()
        self.assertEqual(str(result), "restart")
        self.assertEqual(result.soc.nor(boot2.APP + 4, len(PROGRAM) - 4), PROGRAM[4:])

    def test_the_makers_installer_leaves_its_updater_alone_with_what_is_staged_by_default(self):
        package = package_files(nuttx_ap_bin=PROGRAM, nuttx_ota_bin=bytes(5000))
        for dangerous in (False, True):
            files = stage_files(package, dangerously_replace_the_updater=dangerous)
            result = Installer(UPDATER, blank_flash(UPDATER), {f"{FOLDER}/{p.removeprefix('ota/')}": d for p, d in files.items()}).run()
            self.assertEqual(result.soc.nor32(0x18_0004) == 0x5A5A_5A5A, dangerous)
            touched = any(0x4_0000 <= o[1] < 0x18_8000 for o in result.operations if o[0] in ("erase", "program"))
            self.assertEqual(touched, dangerous)

    def test_a_cut_while_staging_never_leaves_a_volume_with_half_a_package(self):
        files = staged(nuttx_ap_bin=PROGRAM[:140_000])
        old = carry_out(build({"ota/old": b"old" * 9000}, TABLE).steps)
        steps = build(files, TABLE).steps
        points = [*range(1, 8), *range(20, len(steps) - 8, 9), *range(len(steps) - 8, len(steps) + 1)]
        whole = 0
        for cut in points:
            for torn in (False, True):
                chip = carry_out(steps[:cut], dict(old))
                if torn:                                                       # half of the last page reached the chip
                    if steps[cut - 1][0] != "program":
                        continue
                    chip[steps[cut - 1][1]] = steps[cut - 1][2][:40].ljust(nand.PAGE, b"\xff")
                volume = Volume(UPDATER, logical_view(chip))
                with self.subTest(cut=cut, torn=torn):
                    try:
                        volume.mount()
                    except MakerError as error:
                        self.assertEqual(error.errno, 14)                      # refused as damaged
                        self.assertLess(cut, len(steps))
                        continue
                    if cut == 1:                                               # one old root left: the old volume, whole
                        self.assertEqual(volume.read("ota/old"), b"old" * 9000)
                        continue
                    self.assertTrue(all(volume.read(path) == data for path, data in files.items()))
                    whole += 1
        self.assertGreaterEqual(whole, 2)


if __name__ == "__main__":
    unittest.main()
