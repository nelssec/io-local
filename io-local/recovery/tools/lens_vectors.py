#!/usr/bin/env python3
"""The bytes Lens has to send to the recovery program, and answers for it to read, for the Swift tests.

    lens_vectors.py            compares ios/InstallHarness/RecoveryVectors.swift with what phone.py says; 1 if it is old
    lens_vectors.py --write    writes that file

phone.py is the phone the real recovery program is tested with (test_program.py), so Lens and the program are held to
the same bytes without a Mac here or a program there. The images are made up: a header and a pattern.
"""
import hashlib
import json
import struct
import sys
import zlib
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE)]
import phone  # noqa: E402

SWIFT = HERE.parents[2] / "ios/InstallHarness/RecoveryVectors.swift"
SIZE = 5000
PLACES = {"io-local": (0x4F52_4E47, 0xA9_C000), "recovery-a": (0x5956_4352, 0xD0_0000), "recovery-b": (0x5956_4352, 0x19_2000)}


def image(magic, base):
    out = bytearray((n * 7 + (n >> 8) & 0xFF for n in range(SIZE)))
    for at, word in ((0, magic), (8, SIZE), (0x64, 0x1000_0000 + base + 0x15)):
        struct.pack_into("<I", out, at, word)
    struct.pack_into("<I", out, 0x20, zlib.crc32(out[0x24:], zlib.crc32(out[:0x20])))
    return bytes(out)


def sum_of(data):
    return struct.unpack_from("<I", data, 0x20)[0]


IMAGES = {name: image(*place) for name, place in PLACES.items()}
STATUS_JSON = json.dumps({"os": "recovery", "copy": 0, "package": 0, "restoring": 0, "bat": 80, "crc": sum_of(IMAGES["recovery-a"]),
                          "other": sum_of(IMAGES["recovery-b"]), "done": 0, "of": 0}, separators=(",", ":"))


def conversation(image, *last):
    """Every frame of sending an image and what comes after it, as one row of bytes."""
    payloads = [(phone.TELEMETRY, phone.begin(image)), *((phone.TELEMETRY, p) for p, _ in phone.pieces(image)), *last]
    return b"".join(phone.frame(n, business, payload) for n, (business, payload) in enumerate(payloads, 1))


def text():
    orders = [phone.frame(1, phone.ORDERS, phone.order(what, what * 0x0102_0304 & 0xFFFF_FFFF, b"page" if what == 3 else b"")) for what in range(1, 11)]
    answers = [phone.frame(1, phone.ORDERS, struct.pack("<I", n)) for n in range(9)]
    small = {"status": phone.frame(1, phone.TELEMETRY, phone.STATUS), "begin": phone.frame(1, phone.TELEMETRY, phone.begin(IMAGES["recovery-b"])),
             "commit": phone.frame(1, phone.TELEMETRY, phone.COMMIT), "statusAnswer": phone.frame(1, phone.TELEMETRY, phone.envelope(3, json.loads(STATUS_JSON)))}
    whole = {"updating": conversation(IMAGES["io-local"], (phone.TELEMETRY, phone.COMMIT)),
             "replacing": conversation(IMAGES["recovery-b"], (phone.ORDERS, phone.order(9, sum_of(IMAGES["recovery-b"]))))}
    lines = ["// Made by io-local/recovery/tools/lens_vectors.py --write. Not edited by hand.", "import Foundation", "",
             "/// What the recovery program is tested with (io-local/recovery/tools/phone.py), as whole frames in hex.", "enum RecoveryVectors {",
             f"    static let imageSize = {SIZE}"]
    lines += ["    /// Orders 1 to 10, each with another number; order 3 carries \"page\".", "    static let orders = [",
              *(f'        "{data.hex()}",' for data in orders), "    ]", "    /// The answers 0 to 8.", "    static let answers = [",
              *(f'        "{data.hex()}",' for data in answers), "    ]"]
    lines += [f'    static let {name} = "{data.hex()}"' for name, data in small.items()]
    lines += ["    /// SHA-256 of every frame in a row, numbered from 1: the image sent, and then the order.",
              *(f'    static let {name} = "{hashlib.sha256(data).hexdigest()}"' for name, data in whole.items()),
              "    /// SHA-256 of the made-up images, so that both sides mean the same ones.", "    static let images = [",
              *(f'        "{name}": "{hashlib.sha256(data).hexdigest()}",' for name, data in IMAGES.items()), "    ]", "}", ""]
    return "\n".join(lines)


if __name__ == "__main__":
    if "--write" in sys.argv:
        SWIFT.write_text(text())
    elif not SWIFT.is_file() or SWIFT.read_text() != text():
        sys.exit(f"{SWIFT} is not what phone.py says: run lens_vectors.py --write")
    else:
        print("Lens is tested with the bytes phone.py sends")
