#!/usr/bin/env python3
"""How large each part makes the recovery program (../program). Counts bytes, runs nothing.

    sizes.py [--crates] [--plain-log]

--crates: also what each crate has in the largest one. --plain-log: the log's sentences in the image, not their codes.
The radio firmware (613,996 bytes) is not counted: it stays where it is, at 0xB5A000, for both copies and io-local.
"""
import argparse
import collections
import re
import subprocess
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True
RECOVERY = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(RECOVERY))
import build  # noqa: E402

ROOM = 0x4_0000
STEPS = [("io-local's start, faults, log, executor; our records", [""]), ("NAND writing, package check, plan check", ["nand"]),
         ("the same, and writing stock back", ["restore"]), ("charger", ["charger"]), ("radio", ["radio"]),
         ("radio and a new io-local by radio", ["radio", "update"]), ("the same, and the other recovery copy by radio", ["radio", "replace"]),
         ("all of it", ["restore", "radio", "replace"])]


def memory(elf):
    said = subprocess.run(["llvm-size", "-A", str(elf)], capture_output=True, text=True, check=True).stdout
    return sum(int(line.split()[1]) for line in said.splitlines() if line.startswith((".bss", ".data")))


def crates(elf):
    """Named code and data by crate, from the symbol table. Constants without a name are missing, so the sum is short."""
    found = collections.Counter()
    said = subprocess.run(["llvm-nm", "--print-size", "--demangle", str(elf)], capture_output=True, text=True, check=True).stdout
    for line in said.splitlines():
        fields = line.split(maxsplit=3)
        if len(fields) == 4 and fields[2] in "tTrRwWvVdD":
            crate = re.search(r"\b(io_local_\w+|recovery_\w+|embassy_\w+|heapless|core|cortex_m|compiler_builtins)\b", fields[3])
            found[crate[1] if crate else "other"] += int(fields[1], 16)
    return found


def main():
    options = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    options.add_argument("--crates", action="store_true")
    options.add_argument("--plain-log", action="store_true")
    options = options.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        for what, features in STEPS:
            built = build.program(*features, *["log-codes"] * (not options.plain_log), codes=not options.plain_log)
            (image, data), (other, _) = built["recovery-a"], built["recovery-b"]
            elf = Path(folder, "elf")
            elf.write_bytes(data)
            size = max(len(image), len(other))
            print(f"{what:54}{size:9}{size * 100 / ROOM:7.1f} %{ROOM - size:9} left   memory {memory(elf)}", flush=True)
        found = crates(elf) if options.crates else collections.Counter()
    for crate, count in found.most_common(14):
        print(f"   {crate:28}{count:8}")
    return 0 if size <= ROOM else 1


if __name__ == "__main__":
    sys.exit(main())
