"""A phone behind machine.py's radio: connects, registers as the Lens app does, and sends messages, all as
Bluetooth packets that go through the program's own radio code. No radio waves, no pairing, nothing gets lost."""
import binascii
import hashlib
import json
import re
import struct
from pathlib import Path

from machine import Radio

HANDLE, ME, ORDERS = 0x40, bytes.fromhex("020000001122"), 0xF0
SOURCE = Path(__file__).resolve().parents[2] / "firmware/crates/io-local-bt/src/link_service.rs"
SALT = bytes(int(n, 16) for n in re.findall(r"0x(\w\w)", re.search(r"GUEST_SALT: \[u8; 16\] = \[(.*?)\]", SOURCE.read_text(), re.S)[1]))
CONTROL, TELEMETRY = 0x10, 0xF3


def fields(data):
    out, at = {}, 0
    while at < len(data):
        size = struct.unpack_from(">H", data, at + 1)[0]
        out[data[at]] = data[at + 3:at + 3 + size]
        at += 3 + size
    return out


def field(tag, value):
    return bytes([tag]) + struct.pack(">H", len(value)) + value


def number(value):
    out = bytearray()
    while value > 0x7F:
        out.append(value & 0x7F | 0x80)
        value >>= 7
    return bytes(out + bytes([value]))


def envelope(kind, facts, binary=b""):
    text = json.dumps(facts, separators=(",", ":")).encode()
    return b"\x08\x01\x10" + number(kind) + b"\x1a" + number(len(text)) + text + (b"\x22" + number(len(binary)) + binary if binary else b"")


def frame(sequence, business, payload):
    body = struct.pack(">HBB", sequence, 0, business) + payload
    return b"\xaa\x55" + struct.pack(">H", len(body)) + body + struct.pack(">H", binascii.crc_hqx(body, 0))


# --- what Lens sends, byte for byte (ios/Lens/OnPhone/Install/Recovery.swift; lens_vectors.py compares) ---
def order(what, number=0, data=b""):
    return bytes([what]) + struct.pack("<I", number) + data


def begin(image, announced=None):
    return envelope(10, dict(size=len(image), crc32=struct.unpack_from("<I", image, 0x20)[0], sha256=hashlib.sha256(announced or image).hexdigest()))


def pieces(image, chunk=200, window=8):
    """(payload, whether it is answered). One answer for `window` pieces, and one at the end."""
    for number, at in enumerate(range(0, len(image), chunk), 1):
        answered = number % window == 0 or at + chunk >= len(image)
        yield envelope(11, {"o": at, **({"a": 1} if answered else {})}, image[at:at + chunk]), answered


COMMIT = envelope(12, dict(commit=1))
STATUS = envelope(3, {})


class Phone(Radio):
    def __init__(self):
        super().__init__()
        self.sequence, self.stream, self.frames = 0, b"", []

    def takes(self, packet):
        if packet[0] == 2 and struct.unpack_from("<H", packet, 7)[0] == 4 and packet[9] == 0x1B:
            self.stream += packet[12:]
            while len(self.stream) >= 6 and len(self.stream) >= (size := struct.unpack_from(">H", self.stream, 2)[0] + 6):
                frame, self.stream = self.stream[:size], self.stream[size:]
                assert binascii.crc_hqx(frame[4:-2], 0) == struct.unpack(">H", frame[-2:])[0]
                self.frames.append((frame[7], frame[8:-2]))
        return super().takes(packet)

    # --- towards the glasses ---
    def connect(self):
        self.out.append(bytes([4, 0x3E, 19, 1, 0]) + struct.pack("<HBB6sHHHB", HANDLE, 1, 0, ME, 24, 0, 200, 0))
        self.write_attribute(b"\x02" + struct.pack("<H", 247))
        self.write_attribute(b"\x12\x15\x00\x01\x00")                  # notifications on

    def write_attribute(self, body):
        self.out.append(struct.pack("<BHHHH", 2, HANDLE | 0x2000, len(body) + 4, len(body), 4) + body)

    def send(self, business, payload):
        self.sequence += 1
        whole = frame(self.sequence, business, payload)
        for at in range(0, len(whole), 240):
            self.write_attribute(b"\x52\x12\x00" + whole[at:at + 240])

    # --- whole conversations, on a running machine ---
    def wait(self, machine, business, seconds=120):
        """The next frame of this kind, or None if the glasses restarted first."""
        went = machine.run_until(lambda _: any(b == business for b, _ in self.frames), seconds)
        if went != "ready":
            self.went = went
            return None
        n = next(n for n, (b, _) in enumerate(self.frames) if b == business)
        return self.frames.pop(n)[1]

    def register(self, machine):
        self.connect()
        self.send(CONTROL, field(17, field(17, ME)))
        glasses = fields(fields(self.wait(machine, CONTROL))[17])
        challenge = b"abcd"
        proof = hashlib.sha256(challenge + ME + glasses[17] + SALT).digest()
        self.send(CONTROL, field(24, field(16, challenge) + field(17, proof)))
        reply = fields(fields(self.wait(machine, CONTROL))[25])
        assert reply[17] == hashlib.sha256(reply[16] + ME + glasses[17] + SALT).digest()
        return glasses[20].decode()

    def order(self, machine, what, number=0, data=b""):
        """One of the recovery's messages. Its answer as a number, or None if the glasses restarted."""
        self.send(ORDERS, order(what, number, data))
        answer = self.wait(machine, ORDERS, 600)
        return None if answer is None else struct.unpack("<I", answer)[0]

    def ask(self, machine, kind, facts=None, binary=b""):
        self.send(TELEMETRY, envelope(kind, facts or {}, binary))
        return self.answer(machine)

    def answer(self, machine):
        reply = self.wait(machine, TELEMETRY)
        return None if reply is None else json.loads(reply[reply.index(b"{"):reply.rindex(b"}") + 1])
