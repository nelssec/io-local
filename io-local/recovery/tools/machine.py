"""The glasses as far as the recovery program can see them, for running the whole program and not only a part.

On top of glasses.py (flash with power cuts, clock): the NAND chip behind its controller, both battery gauges, the
mailbox of the radio's processor with a small controller behind it, interrupts whenever the program waits, and the
memory protection of the flash controller. A model says yes where the real part might not: this shows what our
program does, not that the parts answer like this. Not modelled: caches, time in the code itself, interrupts in the
middle of work, the analog parts, a phone.
"""
import struct
import sys
from pathlib import Path

from unicorn import UC_HOOK_MEM_WRITE, UC_PROT_ALL, UC_PROT_EXEC, UC_PROT_READ, UcError
from unicorn.arm_const import (UC_ARM_REG_APSR, UC_ARM_REG_LR, UC_ARM_REG_PC, UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3,
                               UC_ARM_REG_R12, UC_ARM_REG_SP)

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import glasses as g  # noqa: E402

NAND, NAND_END, I2C, PAGE = 0x4019_8000, 0x4019_9000, {0x4000_6000: 0, 0x4000_7000: 1, 0x4007_5000: 2}, 2048
WATCHDOG, SLOW, TICKS_HIGH, POWER_PIN, UART = 0x4008_2000, 0x4008_0050, 0x4000_028C, 0x4008_A050, 0x4000_B000
DOORBELL, HCI_TABLE, EXCHANGE, RADIO_ACK = 0x4000_0140, 0x6800_4000, 0x6D02_0000, 0x6E03_0054
SYSTICK, MPU_TYPE, MPU_CTRL, MPU_RNR, MPU_RBAR = 0xE000_E010, 0xE000_ED90, 0xE000_ED94, 0xE000_ED98, 0xE000_ED9C
HOME = 0x2308_0000                              # where an interrupt handler returns to
SAVED = (UC_ARM_REG_R0, UC_ARM_REG_R1, UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_R12, UC_ARM_REG_LR, UC_ARM_REG_APSR, UC_ARM_REG_SP)
SECOND = 6_000_000
STUBS, FAST_STUBS = 0x0FF0_0000, 0x0020_0000        # within reach of a branch from the flash and from the fast memory
NAND_BYTES = bytes.fromhex("99f80c5006f8015b0ff007c0")          # ldrb r5, [r9, #12]; strb r5, [r6], #1; le lr


def branch(at, to):
    """b.w"""
    offset = to - at - 4
    assert -(1 << 24) <= offset < 1 << 24
    s, i1, i2 = offset >> 24 & 1, offset >> 23 & 1, offset >> 22 & 1
    return struct.pack("<HH", 0xF000 | s << 10 | offset >> 12 & 0x3FF, 0x9000 | (i1 ^ s ^ 1) << 13 | (i2 ^ s ^ 1) << 11 | offset >> 1 & 0x7FF)


def stub(pc, high, low):
    """M33 code for one instruction as a list: bytes, or an address to branch to. None: not one of them.
    None of it touches the flags, and the stack is as before at the end."""
    halves = lambda *h: struct.pack(f"<{len(h)}H", *h)
    offset, then = (low >> 1 & 0x3FF) << 2 | (low >> 11 & 1) << 1, pc + 4
    move = lambda d, m: 0x4600 | (d & 8) << 4 | m << 3 | d & 7
    if high & 0xFFF0 == 0xF040 and low == 0xE001:                  # dls lr, rn
        return [halves(move(14, high & 15)), then]
    if high & 0xFFF0 == 0xF040 and low & 0xF001 == 0xC001:         # wls lr, rn, label (lr stays if it is 0)
        n = high & 15
        return [halves(0xB401, move(0, n), 0xB910, 0xBC01), then + offset, halves(0xBC01, move(14, n)), then]
    if high == 0xF00F and low & 0xF001 == 0xC001:                  # le lr, label (as compiled, lr is never 0 here)
        return [halves(0xB401, 0xF1AE, 0x0001, 0xB910, 0xBC01), then, halves(0xBC01, 0xF1AE, 0x0E01), then - offset]
    if high & 0xFFF0 == 0xEA50 and low & 0xC000 == 0x8000:         # csel, csinc, csinv, csneg
        n, d, m, condition, kind = high & 15, low >> 8 & 15, low & 15, low >> 4 & 15, low >> 12 & 3
        if 13 in (n, d, m) or condition >= 14:
            return None
        zero = halves(0xF04F, d << 8)
        yes = zero if n == 15 else halves(0xEA4F, d << 8 | n)
        no = {0: zero if m == 15 else halves(0xEA4F, d << 8 | m), 1: halves(0xF04F, d << 8 | 1) if m == 15 else halves(0xF100 | m, d << 8 | 1),
              2: halves(0xF06F, d << 8) if m == 15 else halves(0xEA6F, d << 8 | m), 3: zero if m == 15 else halves(0xF1C0 | m, d << 8)}[kind]
        return [halves(0xBF04 | condition << 4 | (~condition & 1) << 3), yes, no, then]
    return None


def code_of(elf):
    """(address, bytes) of every section with code."""
    table, size, count = struct.unpack_from("<I", elf, 32)[0], *struct.unpack_from("<HH", elf, 46)
    for n in range(count):
        _, kind, flags, address, offset, length = struct.unpack_from("<6I", elf, table + n * size)
        if kind == 1 and flags & 4 and length:
            yield address, elf[offset:offset + length]


def symbols(elf):
    """Name -> address, from an ELF's own table."""
    table, size, count = struct.unpack_from("<I", elf, 32)[0], *struct.unpack_from("<HH", elf, 46)
    sections = [struct.unpack_from("<10I", elf, table + n * size) for n in range(count)]
    out = {}
    for section in sections:
        if section[1] == 2:
            names = sections[section[6]][4]
            for at in range(section[4], section[4] + section[5], 16):
                name, value = struct.unpack_from("<II", elf, at)
                end = elf.index(b"\0", names + name)
                out[elf[names + name:end].decode()] = value
    return out


class Nand:
    """The chip: pages of 2 KiB, 1024 blocks, all locked at power-on. A page not in `pages` is blank."""

    def __init__(self, pages):
        self.pages, self.cache, self.lock, self.status, self.enabled = pages, b"\xff" * PAGE, 0x38, 0, False
        self.changes, self.registers = [], {}
        self.sent, self.answer, self.at, self.loading = bytearray(), b"", 0, None

    def read(self, offset):
        if offset == 0x0C:
            left = len(self.answer) - self.at
            return 0x3E00 | (min(left, 31) << 4 if left else 8)
        if offset == 0x10:
            self.at += 1
            return self.answer[self.at - 1] if self.at <= len(self.answer) else 0
        return self.registers.get(offset, 0)

    def write(self, offset, value):
        self.registers[offset] = value
        if offset == 0x08:
            if self.loading:
                self.load(value & 0xFF)
            else:
                self.sent.append(value & 0xFF)
        elif offset == 0x18:
            if value & 1:
                self.answer, self.at = b"", 0
            if value & 2:
                self.sent.clear()
        elif offset == 0:
            self.command(value & 0xFF, value >> 8 & 0xFFFF)

    def load(self, byte):
        column, left = self.loading
        self.cache[column] = byte
        self.loading = (column + 1, left - 1) if left > 1 else None

    def command(self, code, rest):
        count, self.at = self.registers.get(4, 0) >> 12 & 0x1FFF, 0
        if code == 0x9F:
            self.answer = b"\xc8\x81\xc8"
        elif code == 0x0F:
            self.answer = bytes([{0xA0: self.lock, 0xC0: self.status}.get(self.sent[0], 0)])
        elif code == 0x1F:
            assert self.sent[0] == 0xA0, "only the lock is ever set"
            self.lock = self.sent[1]
        elif code == 0x13:
            self.cache = bytearray(self.pages.get(rest, b"\xff" * PAGE))
        elif code == 0x0B:
            self.answer = bytes(self.cache[rest & 0xFFF:(rest & 0xFFF) + count])
        elif code in (0x02, 0x84):
            if code == 0x02:
                self.cache = bytearray(b"\xff" * PAGE)
            self.loading = (rest & 0xFFF, count)
        elif code == 0x06:
            self.enabled = True
        elif code in (0x10, 0xD8):
            assert self.enabled, "a change without a write enable"
            self.enabled, failed = False, self.lock & 0x38
            self.status = (8 if code == 0x10 else 4) if failed else 0
            self.changes.append(("program", rest) if code == 0x10 else ("erase", rest // 64))
            if failed:
                return
            if code == 0x10:
                assert rest not in self.pages, "a page written twice"
                self.pages[rest] = bytes(self.cache)
            else:
                for page in range(rest & -64, (rest & -64) + 64):
                    self.pages.pop(page, None)


class Bus:
    """A bus on which every address answers, with 16-bit registers as the battery gauges have."""

    def __init__(self, registers):
        self.registers, self.pointer, self.high, self.rx, self.target, self.written = registers, None, None, [], 0, []

    def read(self, offset):
        if offset == 0x70:
            return 6 | (8 if self.rx else 0)
        return self.rx.pop(0) if offset == 0x10 and self.rx else 0

    def write(self, offset, value):
        if offset == 0x04:
            self.target = value & 0x7F
        elif offset == 0x6C:
            self.pointer, self.high = None, None
            self.rx.clear()
        elif offset == 0x10 and value & 0x100:
            key = self.target, self.pointer or 0
            word = self.registers.get(key, 0)
            self.rx.append(word >> 8 if self.high else word & 0xFF)
            self.high = not self.high
        elif offset == 0x10 and self.pointer is None:
            self.pointer = value & 0xFF
        elif offset == 0x10:
            old = self.registers.get((self.target, self.pointer), 0)
            new = old & 0xFF | (value & 0xFF) << 8 if self.high else old & 0xFF00 | value & 0xFF
            self.registers[self.target, self.pointer] = new
            if self.high:
                self.written.append((self.target, self.pointer, new))
            self.high = not self.high


class Radio:
    """The controller on its own processor: answers every command with "done", as far as it is switched on.
    `answers`: what comes after the status, for the commands where the program looks at it."""
    ANSWERS = {0x1001: bytes(8), 0x1005: struct.pack("<HBHH", 251, 64, 8, 0), 0x2002: struct.pack("<HB", 251, 8), 0x2003: bytes(8),
               0x2018: bytes(8)}

    def __init__(self, alive=True):
        self.alive, self.commands, self.packets, self.out = alive, [], [], []

    def takes(self, packet):
        """A packet from the program. Returns whether it was taken."""
        if not self.alive:
            return False
        self.packets.append(packet)
        if packet[0] == 1:
            code = struct.unpack_from("<H", packet, 1)[0]
            self.commands.append((code, packet[4:]))
            said = b"\0" + self.ANSWERS.get(code, b"")
            self.out.append(bytes([4, 0x0E, len(said) + 3, 1]) + packet[1:3] + said)
        elif packet[0] == 2:
            handle = struct.unpack_from("<H", packet, 1)[0] & 0xFFF
            self.out.append(struct.pack("<BBBBHH", 4, 0x13, 5, 1, handle, 1))      # one more packet has gone out
        return True


class Machine(g.Chip):
    """One start of the glasses. `elf`: of the program that is expected to run, for its symbols."""

    def __init__(self, flash, elf=None, nand=None, level=80, powered=True, radio=None, bad=None, **options):
        super().__init__(flash, **{"step": 600, **options})
        for address, size in ((0x2000_0000, 0x10_0000), (0x2030_0000, 0x2D0_0000), (0x2310_0000, 0xF0_0000), (0x6000_0000, 0x1000_0000)):
            self.uc.mem_map(address, size, UC_PROT_ALL)
        self.names = symbols(elf) if elf else {}
        self.nand = Nand({} if nand is None else nand)
        gauges = {(side, 0x06): level * 0x5F00 // 100 for side in (0x36, 0x76)}
        gauges.update({(side, reg): value for side in (0x36, 0x76) for reg, value in ((0x1B, 25 << 8), (0x1A, 0xC000), (0xDB, 0xC000))})
        self.buses = {base: Bus(dict(gauges) if n == 0 else {}) for base, n in I2C.items()}
        self.registers[POWER_PIN] = 0 if powered else 1 << 20
        self.radio = radio or Radio()
        self.patched, self.stubs = {}, {}
        self.pending, self.armed, self.fed, self.limit, self.text = [], None, 0, None, bytearray()
        self.longest, self.handled, self.waits, self.kicked, self.inbound = 0, 0, 0, False, False
        self.regions, self.owed, self.bad, self.history = {}, None, bad, []
        self.poke(MPU_TYPE, 0x1000)
        for address, hook in ((SYSTICK, self.systick), (MPU_RBAR, self.region), (RADIO_ACK, self.acknowledged)):
            self.uc.hook_add(UC_HOOK_MEM_WRITE, hook, begin=address, end=address)
        self.stop_at(HOME, "home")
        if self.names:
            for address, code in code_of(elf):
                self.fix_long_shifts(address, len(code), code)
            base = self.names["_bes_header_entry"] - 0x1000_0000
            self.own_code(base, 0xB_E000 if base == g.IO_LOCAL else 0x4_0000)
            main = self.names["io_local_main"] & ~1
            start, code = next((start, code) for start, code in code_of(elf) if start <= main < start + len(code))
            self.wait = start + code.index(b"\x20\xbf", main - start)
            self.stop_at(self.wait, "waits")
            for base in (g.IO_LOCAL, g.A, g.B):
                if base != self.names["_bes_header_entry"] - 0x1000_0000:
                    self.stop_at(0x1000_0000 + base + 0x14, g.NAMES[base])

    # --- instructions of the M55 that Unicorn's M33 lacks ---
    def own_code(self, base, size):
        """The running program is executed from a copy, so that it can be patched while the flash stays as it is."""
        code = self.nor(base, size)
        self.uc.mem_unmap(0x1000_0000 + base, size)
        self.uc.mem_map(0x1000_0000 + base, size, UC_PROT_READ | UC_PROT_EXEC)
        self.uc.mem_write(0x1000_0000 + base, code)
        self.patched = {0x1000_0000 + base: (size, STUBS), 0x10_0000: (0x1_0000, FAST_STUBS)}
        for _, stubs in self.patched.values():
            self.uc.mem_map(stubs, 0x1_0000)

    def missing_instruction(self):
        """The first time, the instruction is replaced by a jump to M33 code with the same effect (flags too), at the
        place where it was met and nowhere else: these programs spend their time in such loops."""
        pc = self.uc.reg_read(UC_ARM_REG_PC) & ~1
        if self.uc.mem_read(pc - 2, 2) == b"\x10\xbf":              # yield, which is an error one instruction late
            self.uc.reg_write(UC_ARM_REG_PC, pc | 1)
            return True
        if self.uc.mem_read(pc - 8, 12) == NAND_BYTES:
            return self.rest_of_the_page(pc)
        for start, (size, stubs) in self.patched.items():
            if start <= pc < start + size and (code := stub(pc, *struct.unpack("<HH", self.uc.mem_read(pc, 4)))):
                at = self.stubs.setdefault(stubs, stubs)
                here = at
                for part in code:
                    self.uc.mem_write(here, part if isinstance(part, bytes) else branch(here, part))
                    here += len(part) if isinstance(part, bytes) else 4
                self.stubs[stubs] = here + 3 & ~3
                self.uc.mem_write(pc, branch(pc, at))
                self.uc.ctl_remove_cache(pc, pc + 4)
                self.uc.reg_write(UC_ARM_REG_PC, at | 1)
                return True
        return super().missing_instruction()

    def rest_of_the_page(self, pc):
        """At the end of the loop that takes bytes from the NAND controller, after the first byte: all the others at once.
        r2: to, r12: how many before this loop, r3: how many in all, r1: how many after this loop."""
        r2, r3, done = (self.uc.reg_read(r) for r in (UC_ARM_REG_R2, UC_ARM_REG_R3, UC_ARM_REG_R12))
        rest = self.nand.answer[self.nand.at:self.nand.at + r3 - done - 1]
        assert len(rest) == r3 - done - 1, "the controller has fewer bytes than were asked for"
        self.uc.mem_write(r2 + done + 1, rest)
        self.nand.at += len(rest)
        self.uc.reg_write(UC_ARM_REG_R1, r3)
        self.uc.reg_write(UC_ARM_REG_PC, pc + 4 | 1)
        return True

    # --- memory and registers ---
    def poke(self, address, *words):
        self.uc.mem_write(address, struct.pack(f"<{len(words)}I", *words))

    def peek(self, address):
        return struct.unpack("<I", self.uc.mem_read(address, 4))[0]

    def _write(self, uc, offset, _size, value, base):
        self.mmio_write(base + offset, value)

    def change(self, kind, at, old, new):
        """`bad`: a sector that loses a bit of everything written to it."""
        if self.bad is not None and kind == "program" and at & -g.SECTOR == self.bad:
            new = bytes([new[0] ^ 1]) + new[1:]
        self.history.append((at, old, new))
        super().change(kind, at, old, new)

    def command(self, code, rest):
        # A page is sent while the command runs already: it counts once all of it has come.
        if code == 0x02 and len(self.tx) < self.registers[g.NOR + 4] >> 12 & 0x1FFF:
            self.owed = rest
        else:
            super().command(code, rest)

    def tick(self):
        self.now += self.step
        if self.limit is not None and self.now - self.fed > self.limit and not self.stopped:
            self.stopped = "watchdog"
            self.uc.emu_stop()

    def mmio_read(self, address):
        if NAND <= address < NAND_END:
            return self.nand.read(address - NAND)
        if address == TICKS_HIGH:
            return self.now >> 32
        if address in (g.TICKS, SLOW):
            self.tick()
            return (self.now if address == g.TICKS else self.now * 16384 // SECOND) & 0xFFFF_FFFF
        if address == g.NOR + 0x0C:
            return 0x3E00 | super().mmio_read(address)
        if address & ~0xFFF in self.buses:
            return self.buses[address & ~0xFFF].read(address & 0xFFF)
        if address == DOORBELL:
            return 1 << 24 if self.inbound else 0
        if address == UART + 0x18:
            return 0
        return super().mmio_read(address)

    def mmio_write(self, address, value):
        if NAND <= address < NAND_END:
            return self.nand.write(address - NAND, value)
        if address & ~0xFFF in self.buses:
            return self.buses[address & ~0xFFF].write(address & 0xFFF, value)
        if address & ~0xFFF == g.NOR and self.peek(MPU_CTRL) & 1:
            assert self.regions.get(12, 0) >> 1 & 3 == 0, "the flash controller is locked"
        if address == g.NOR + 0x08 and self.owed is not None and len(self.tx) == (self.registers[g.NOR + 4] >> 12 & 0x1FFF) - 1:
            super().mmio_write(address, value)
            rest, self.owed = self.owed, None
            return super().command(0x02, rest)
        if address == UART:
            self.text.append(value & 0xFF)
        elif address in (WATCHDOG, WATCHDOG + 0x0C):
            # Either starts it from the top; the second end of its time restarts the chip.
            self.longest, self.fed = max(self.longest, self.now - self.fed), self.now
            if address == WATCHDOG:
                self.limit = 2 * value * SECOND // 16384
        elif address == DOORBELL and value & 0x10:
            self.kicked = True
        return super().mmio_write(address, value)

    def systick(self, _uc, _access, _address, _size, value, _):
        self.armed = self.now + self.peek(SYSTICK + 4) * SECOND // 16000 if value & 1 else None

    def region(self, _uc, _access, _address, _size, value, _):
        self.regions[self.peek(MPU_RNR)] = value

    def acknowledged(self, *_):
        self.inbound = False

    # --- interrupts, all of them while the program waits ---
    def call(self, name, *arguments):
        """Run one function of the program to its end, as an interrupt would."""
        saved = [self.uc.reg_read(r) for r in SAVED]
        for register, value in zip(SAVED, arguments):
            self.uc.reg_write(register, value)
        self.uc.reg_write(UC_ARM_REG_LR, HOME | 1)
        self.uc.reg_write(UC_ARM_REG_SP, saved[-1] - 0x40 & ~7)
        went = self.go(self.names[name])
        for register, value in zip(SAVED, saved):
            self.uc.reg_write(register, value)
        return went == "home"

    def go(self, address):
        self.stopped = None
        try:
            self.uc.emu_start(address | 1, 0)
        except UcError as error:
            self.stopped, self.fault = "lost", f"{error} at pc={self.uc.reg_read(UC_ARM_REG_PC):#x} ({self.fault or 'no detail'})"
        return self.stopped

    def mailbox(self):
        """The radio's side of the mailbox. True if there was something to do."""
        if self.kicked:
            self.kicked = False
            head = self.peek(0x23C0_B248)
            if head:
                _, _, length, data = struct.unpack("<4I", self.uc.mem_read(head, 16))
                if self.radio.takes(bytes(self.uc.mem_read(data, length))):
                    self.call("io_local_irq_bt_tx_done")
                    return True
        if self.radio.out and not self.inbound:
            packet = self.radio.out.pop(0)
            self.uc.mem_write(EXCHANGE + 0x20, packet)
            self.poke(EXCHANGE, 0, 0, len(packet), EXCHANGE + 0x20)
            self.poke(HCI_TABLE, EXCHANGE)
            self.inbound = True
            self.call("io_local_irq_bt_rx_ready")
            return True
        return False

    def step_on(self):
        """From one wait to the next. Returns why it stopped, or None if it waits again."""
        self.waits += 1
        if not self.mailbox() and not self.stopped_for_good():
            if self.armed is None:
                self.fault = "waits for ever"
                return "lost"
            self.now, self.armed = max(self.now, self.armed), None
            self.tick()
            if not self.stopped_for_good():
                self.call("io_local_irq_systick")
        if self.stopped_for_good():
            return self.stopped
        went = self.go(self.wait + 2)
        return None if went == "waits" else went or "lost"

    def stopped_for_good(self):
        return self.stopped not in (None, "waits", "home")

    def run_until(self, done, seconds=60):
        """Go on until `done(self)` is true while the program waits: "ready". Or say what happened instead."""
        end = self.now + seconds * SECOND
        while not done(self):
            if self.now > end:
                return "too long"
            went = self.step_on()
            if went:
                return went
        return "ready"

    def start(self, guard=0x1234_5678):
        """From the first sector, through the switcher, to the program's first wait: "ready", or where else it went."""
        self.uc.mem_write(g.GUARD, struct.pack("<I", guard))
        went = self.run(0x1000_0000 + g.FIRST + 0x10, limit=0)
        return "ready" if went == "waits" else went or "lost"

    def say(self, what, number=0, data=b""):
        """A message as the radio hands it to the jobs. Returns the answer, or what happened instead."""
        message = bytes([what]) + struct.pack("<I", number) + data
        self.uc.mem_write(HOME + 0x100, message)
        said = self.names["RECOVERY_SAID"]
        self.poke(said, 0xFFFF_FFFF)
        self.call("recovery_message", HOME + 0x100, len(message))
        went = self.run_until(lambda m: m.peek(said) != 0xFFFF_FFFF, seconds=600)
        return self.peek(said) if went == "ready" else went

    def reached(self):
        self.call("recovery_reached")
