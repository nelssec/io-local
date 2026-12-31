#!/usr/bin/env python3
"""Build the stock package as it would lie on the NAND: a LittleFS 2.1 volume in the data partition.

    build(files, block_map) -> Image        files: {"ota/nuttx_ap.bin": bytes, ...}
    nand_package.py package.zip block0.bin [--only-main]       says what would be written, writes nothing

The maker's updater (`nuttx_ota.bin`) is always left out, unless --dangerously-replace-the-updater is given: the
installer copies any file of that name into the other updater slot and chooses it without a look (test_installer.py).

`block_map` is the 539 physical block numbers of the data partition, read from the chip's own table in block 0
(`read_block_map`). Nothing is written by this file: `Image.steps` is the list of erases and page programs, in the
order they have to happen, for a program on the glasses to carry out. The two root blocks are erased first and
written last, so a cut in between leaves a volume that does not mount, never one that mounts with half a package.
The volume is brand new: everything else in the partition (our sound recordings) is lost as soon as stock writes.
"""
import argparse
import hashlib
import json
import struct
import sys
import zipfile
import zlib
from pathlib import Path

PAGE, PAGES, BLOCK = 2048, 64, 2048 * 64
FIRST, LAST, BLOCKS = 465, 1003, 539          # physical limits of the data partition; one entry per logical block
END = 657                                     # PACKAGE_END_BLOCK in choice/src/lib.rs: io-local keeps its sound and settings above
MAP_MAGIC, MAP_VERSION, MAP_SLOTS, MAP_SLOT, MAP_DATA = 0x4E41_4E44, 2, 32, 4096, 0x4C8
NAME_MAX, FILE_MAX, ATTR_MAX, INLINE_MAX = 128, 0x7FFF_FFFF, 1022, 1022   # the updater takes 128, stock 256
MARK = 0xFFFF_FFFF


class Unusable(ValueError):
    pass


def read_block_map(block0):
    """The data partition's table from the newest valid record in block 0. Never a guess: no record, no map."""
    best = None
    for slot in range(min(MAP_SLOTS, len(block0) // MAP_SLOT)):
        record = block0[slot * MAP_SLOT:(slot + 1) * MAP_SLOT]
        magic, version, sequence = struct.unpack_from("<III", record)
        if magic == MAP_MAGIC and version == MAP_VERSION and sequence != MARK and (not best or sequence > best[0]):
            best = sequence, struct.unpack_from(f"<{BLOCKS}H", record, MAP_DATA)
    if not best:
        raise Unusable("block 0 holds no valid block table")
    return best[1]


def crc(data, value=MARK):
    return zlib.crc32(data, value ^ MARK) ^ MARK                 # LittleFS: the usual CRC-32, not inverted at the end


def attribute(mode):
    return struct.pack("<IIII3Q", 0, mode, 0, 0, 0, 0, 0)        # NuttX: mode, owner, group, three times (unset)


def metadata(revision, entries):
    """One block of a metadata pair: a revision and one commit. entries: (type, id, data)."""
    out, previous = bytearray(struct.pack("<I", revision)), MARK
    for kind, number, data in entries:
        tag = kind << 20 | number << 10 | len(data)
        out += struct.pack(">I", tag ^ previous) + data
        previous = tag
    tag = 0x500 << 20 | 0x3FF << 10 | 4
    out += struct.pack(">I", tag ^ previous)
    out += struct.pack("<I", crc(out))
    if len(out) > BLOCK // 2:
        raise Unusable("too many files for one folder block")
    return bytes(out)


CREATE, FILE, FOLDER, SUPERBLOCK = 0x401, 0x001, 0x002, 0x0FF
FOLDER_AT, INLINE, BLOCK_LIST, TAIL, ATTRIBUTE = 0x200, 0x201, 0x202, 0x600, 0x300


def chain(data, take):
    """A file's blocks. Block n starts with pointers to blocks n-1, n-2, n-4, ... Returns [(block, bytes)]."""
    blocks, at = [], 0
    while at < len(data):
        n = len(blocks)
        pointers = [blocks[n - (1 << i)][0] for i in range((n & -n).bit_length())] if n else []
        head = struct.pack(f"<{len(pointers)}I", *pointers)
        part = data[at:at + BLOCK - len(head)]
        blocks.append((take(), head + part))
        at += len(part)
    return blocks


class Image:
    """logical: {logical block: bytes}; steps: ("erase", physical block) and ("program", physical page, 2048 bytes)."""

    def __init__(self, block_map, logical):
        self.block_map, self.logical = tuple(block_map), logical
        rest = [n for n in logical if n > 1]
        self.steps = [("erase", self.physical(n)) for n in (0, 1)]
        for n in [*rest, 0, 1]:
            block = self.physical(n)
            if n > 1:
                self.steps.append(("erase", block))
            data = logical[n]
            for page in range(-(-len(data) // PAGE)):
                part = data[page * PAGE:(page + 1) * PAGE].ljust(PAGE, b"\xff")
                self.steps.append(("program", block * PAGES + page, part))

    def physical(self, logical):
        block = self.block_map[logical]
        if not FIRST <= block <= LAST:
            raise Unusable(f"logical block {logical} is at {block}, outside {FIRST}-{LAST}")
        return block

    def digest(self):
        """What a read-back of the programmed pages, in the order of `steps`, has to hash to."""
        digest = hashlib.sha256()
        for step in self.steps:
            if step[0] == "program":
                digest.update(struct.pack("<I", step[1]) + step[2])
        return digest.hexdigest()


def build(files, block_map):
    block_map = tuple(block_map)
    if len(block_map) != BLOCKS or len(set(block_map)) != BLOCKS:
        raise Unusable("the block table is not 539 different blocks")
    allowed = lambda n: FIRST <= block_map[n] < END
    if not (allowed(0) and allowed(1)):
        raise Unusable("a root block of the volume was replaced; it lies where we never write")
    free = iter([n for n in range(2, BLOCKS) if allowed(n)])

    def take():
        try:
            return next(free)
        except StopIteration:
            raise Unusable("the files do not fit in the blocks set aside for them") from None

    folders = {"": {}}
    for path, data in files.items():
        *parents, name = path.split("/")
        if not all(parents + [name]) or any(len(p.encode()) > NAME_MAX for p in parents + [name]):
            raise Unusable(f"bad name {path!r}")
        for depth in range(len(parents)):
            here = "/".join(parents[:depth + 1])
            folders["/".join(parents[:depth])].setdefault(parents[depth], None)
            folders.setdefault(here, {})
        folders["/".join(parents)][name] = bytes(data)
    pairs = {"": (0, 1), **{path: (take(), take()) for path in folders if path}}

    logical = {}
    order = list(folders)                                       # every folder is also on one list, the root first
    contents = {}
    for index, path in enumerate(order):
        entries = []
        if not path:
            limits = struct.pack("<6I", 0x0002_0001, BLOCK, BLOCKS, NAME_MAX, FILE_MAX, ATTR_MAX)
            entries += [(CREATE, 0, b""), (SUPERBLOCK, 0, b"littlefs"), (INLINE, 0, limits)]
        first = 0 if path else 1                                # in the root, number 0 is the superblock
        for number, name in enumerate(sorted(folders[path], key=str.encode), first):
            data = folders[path][name]
            entries.append((CREATE, number, b""))
            if data is None:
                pair = pairs[f"{path}/{name}".lstrip("/")]
                entries += [(FOLDER, number, name.encode()), (FOLDER_AT, number, struct.pack("<II", *pair)),
                            (ATTRIBUTE, number, attribute(0o777))]
                continue
            entries.append((FILE, number, name.encode()))
            if len(data) <= INLINE_MAX:
                entries.append((INLINE, number, data))
            else:
                blocks = chain(data, take)
                logical.update(blocks)
                entries.append((BLOCK_LIST, number, struct.pack("<II", blocks[-1][0], len(data))))
            entries.append((ATTRIBUTE, number, attribute(0o666)))
        if index + 1 < len(order):
            entries.append((TAIL, 0x3FF, struct.pack("<II", *pairs[order[index + 1]])))
        contents[path] = entries
    for path in reversed(order):                                # deepest first, the root last
        for revision, block in enumerate(pairs[path], 1):
            logical[block] = metadata(revision, contents[path])
    return Image(block_map, logical)


MAIN, UPDATER = "nuttx_ap.bin", "nuttx_ota.bin"


def stage(package, only_main=False, version="1.0.8.22", dangerously_replace_the_updater=False):
    """The files of a stock package zip, checked against its manifest, as they lie in the partition's `ota` folder.

    The maker's installer does not check the main program (test_installer.py), so this must.
    """
    with zipfile.ZipFile(package) as archive:
        files = {Path(name).name: archive.read(name) for name in archive.namelist() if not name.endswith("/")}
    return stage_files(files, only_main, version, dangerously_replace_the_updater)


def stage_files(files, only_main=False, version="1.0.8.22", dangerously_replace_the_updater=False):
    manifest = json.loads(files["OtaFileInfo.json"])
    entries = manifest
    if MAIN not in [entry["Name"] for entry in entries]:
        raise Unusable("the package holds no main program")
    if only_main:
        entries = [entry for entry in entries if entry["Name"] == MAIN]
    elif not dangerously_replace_the_updater:
        entries = [entry for entry in entries if entry["Name"].lower() != UPDATER]
    staged = {}
    for entry in entries:
        name, data = entry["Name"], files.get(entry["Name"])
        if data is None:
            raise Unusable(f"{name} is in the manifest and not in the package")
        if len(data) != int(entry["Size"]):
            raise Unusable(f"{name} is {len(data)} bytes, the manifest says {entry['Size']}")
        if hashlib.md5(data).hexdigest() != entry["Md5"].lower():
            raise Unusable(f"{name} does not have the MD5 in the manifest")
        if name == MAIN and data[:4] != b"\xff" * 4:
            raise Unusable(f"{name} does not start with a blank word; the installer would stop after erasing the old one")
        staged[f"ota/{name}"] = data
    # The maker's own list as it is, unless something was left out.
    staged["ota/OtaFileInfo.json"] = files["OtaFileInfo.json"] if entries == manifest else json.dumps(entries).encode()
    # Not in a package: the phone's app leaves it there. Without it, or with a version below 1.0.8, the installer stops
    # when the main program's word is already gone (test_installer.py).
    staged["ota/OtaRuntimeInfo.json"] = json.dumps({"OsVersion": version}).encode()
    return staged


def main():
    options = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    options.add_argument("package", type=Path)
    options.add_argument("block0", type=Path, help="the 128 KiB of NAND block 0, read from the glasses")
    options.add_argument("--only-main", action="store_true")
    options.add_argument("--dangerously-replace-the-updater", action="store_true",
                         help="stage nuttx_ota.bin too: a fault in it takes the last way back to stock")
    options.add_argument("--version", default="1.0.8.22")
    options = options.parse_args()
    if options.only_main and options.dangerously_replace_the_updater:
        raise SystemExit("--only-main and --dangerously-replace-the-updater do not go together")
    files = stage(options.package, options.only_main, options.version, options.dangerously_replace_the_updater)
    if f"ota/{UPDATER}" in files:
        print("WARNING: this package replaces the maker's updater")
    image = build(files, read_block_map(options.block0.read_bytes()))
    erased = [step[1] for step in image.steps if step[0] == "erase"]
    print(f"{len(files)} files, {sum(map(len, files.values()))} bytes; {len(erased)} blocks "
          f"({min(erased)}-{max(erased)}), {len(image.steps) - len(erased)} pages; sha256 {image.digest()}")


if __name__ == "__main__":
    sys.exit(main())
