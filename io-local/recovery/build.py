#!/usr/bin/env python3
"""Builds the switcher and both copies of the recovery program, and says how large they are.

    build.py [folder]        writes switcher.bin, recovery-a.bin, recovery-b.bin (default: target/images)

`skeleton()` builds the small stand-in for the recovery (image/) that the switcher's tests use.
The owner's approval for writing stock back goes in with RECOVERY_RESTORE_APPROVAL, the one for copy A writing
copy B with RECOVERY_COPY_B_APPROVAL; without them those parts refuse.

Uses only what is installed (cargo --offline). Writes nothing to any device.
"""
import os
import struct
import subprocess
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
TARGET = "thumbv8m.main-none-eabihf"
FLAGS = "-Clinker=rust-lld -Clinker-flavor=ld.lld -Ctarget-cpu=cortex-m55 -Clink-arg=--gc-sections --remap-path-prefix={}=recovery"
MAGIC = 0x5956_4352             # "RCVY"
IMAGES = {"switcher": ("recovery-switcher", 0x10A9_8000, 0x2000), "recovery-a": ("recovery-a", 0x10D0_0000, 0x4_0000),
          "recovery-b": ("recovery-b", 0x1019_2000, 0x4_0000)}


def flatten(elf, base, limit):
    """The bytes an ELF puts on the flash, from `base`."""
    data = elf.read_bytes()
    table, size, count = struct.unpack_from("<I", data, 28)[0], *struct.unpack_from("<HH", data, 42)
    out = bytearray()
    for n in range(count):
        kind, offset, _, address, stored = struct.unpack_from("<5I", data, table + n * size)
        if kind != 1 or not stored:
            continue
        at = address - base
        assert 0 <= at and at + stored <= limit, f"{elf.name}: {address:#x} is outside its area"
        out.extend(b"\xff" * (at + stored - len(out)))
        out[at:at + stored] = data[offset:offset + stored]
    return bytes(out) + b"\xff" * (-len(out) % 4)


def seal(image):
    """Length and checksum in a program's header."""
    image = bytearray(image)
    struct.pack_into("<I", image, 8, len(image))
    struct.pack_into("<I", image, 0x20, zlib.crc32(image[0x24:], zlib.crc32(image[:0x20])))
    return bytes(image)


def environment(**more):
    return {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(FLAGS.format(HERE).split()), **more}


def cargo(folder, *what, **more):
    """Builds for the glasses and returns the folder with the results."""
    subprocess.run(["cargo", "build", "--offline", "--release", "--quiet", "--target", TARGET, *what], cwd=folder, env=environment(**more),
                   check=True)
    return Path(os.environ.get("CARGO_TARGET_DIR", folder / "target")) / TARGET / "release"


def flat(folder, name):
    binary, base, limit = IMAGES[name]
    return flatten(folder / binary, base, limit)


def skeleton():
    folder = cargo(HERE, "-p", "recovery-switcher", "-p", "recovery-image")
    small = {name: seal(flatten(folder / name.replace("recovery", "skeleton"), *IMAGES[name][1:])) for name in ("recovery-a", "recovery-b")}
    return {"switcher": flat(folder, "switcher"), **small}


def program(*features, approval="", copy_b="", codes=True):
    """Both copies of the real program: {"recovery-a": (image, ELF), ...}. No features: all of them."""
    what = ["--no-default-features", "--features", ",".join(features)] if features else []
    more = {"IO_LOCAL_BT_RADIO_EXTERNAL": "1", "RECOVERY_RESTORE_APPROVAL": approval, "RECOVERY_COPY_B_APPROVAL": copy_b,
            **({"IO_LOCAL_LOG_ID": "RECOVR"} if codes else {})}
    folder = cargo(HERE / "program", *what, *(["--features", "log-codes"] if codes and not features else []), **more)
    out = {}
    for name in ("recovery-a", "recovery-b"):
        image = bytearray(flat(folder, name))
        struct.pack_into("<I", image, 0, MAGIC)         # io-local's start-up code leaves this word blank
        out[name] = seal(image), (folder / name).read_bytes()
    return out


def io_local(*features):
    """io-local's program alone, as `build-candidate.sh` builds it and with these features: (image, ELF). In a folder of its own."""
    where = HERE / "target" / "io-local"
    more = {"IO_LOCAL_BT_RADIO_EXTERNAL": "1", "IO_LOCAL_LOG_ID": "RECOVR", "IO_LOCAL_OS_VERSION": "io-local 000000.0000",
            "IO_LOCAL_LINKER_SCRIPT": "link-mux-10822.ld", "CARGO_TARGET_DIR": str(where)}
    subprocess.run(["cargo", "build", "--offline", "--locked", "--release", "--quiet", "--target", TARGET, "-p", "io-local-firmware",
                    "--features", ",".join(["log-codes", *features])], cwd=HERE.parent / "firmware", env={**os.environ, **more}, check=True)
    elf = where / TARGET / "release" / "io-local-firmware"
    image = bytearray(flatten(elf, 0x10A9_C000, 0xB_E000))
    struct.pack_into("<I", image, 0, 0x4F52_4E47)
    return seal(image), elf.read_bytes()


def build():
    approval, copy_b = (os.environ.get(name, "") for name in ("RECOVERY_RESTORE_APPROVAL", "RECOVERY_COPY_B_APPROVAL"))
    return {"switcher": skeleton()["switcher"], **{name: image for name, (image, _) in program(approval=approval, copy_b=copy_b).items()}}


def main():
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE / "target" / "images"
    folder.mkdir(parents=True, exist_ok=True)
    for name, image in build().items():
        (folder / f"{name}.bin").write_bytes(image)
        print(f"{name:12}{len(image):8} bytes of {IMAGES[name][2]}")


if __name__ == "__main__":
    main()
